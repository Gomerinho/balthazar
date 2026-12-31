//! Provider-specific HTTP transport for AI chat and model listing over reqwest.

use std::time::Duration;

use serde::{Deserialize, Deserializer};
use serde_json::{Value, json};

use crate::ai::error::AiError;
use crate::ai::settings::{AiConfig, AiProtocol, AiProvider};
use crate::market::answer::{self, AnswerError, Field, Row, nullable, rows};
use crate::market::yahoo::transport_message;

/// Caps thinking + answer for Anthropic Messages API (which requires max_tokens).
/// Matches Java's AiChatModelFactory.ANTHROPIC_MAX_TOKENS.
pub(crate) const ANTHROPIC_MAX_TOKENS: u32 = 4096;
pub(crate) const ANTHROPIC_VERSION: &str = "2023-06-01";
pub(crate) const DEFAULT_TIMEOUT: Duration = Duration::from_secs(60);
pub(crate) const MODELS_TIMEOUT: Duration = Duration::from_secs(15);
/// Hard cap on upstream AI provider chat JSON response bodies (1 MiB) before parsing.
pub(crate) const MAX_RESPONSE_BYTES: usize = 1024 * 1024;
/// Higher cap for model-catalog responses (OpenRouter's catalog is already ~0.9 MiB).
pub(crate) const MAX_MODELS_RESPONSE_BYTES: usize = 8 * 1024 * 1024;
/// Bounded retries for transient upstream rate-limit / overload responses (HTTP 429 & 529).
const MAX_RATE_LIMIT_RETRIES: usize = 2;
const MAX_RETRY_AFTER_SECS: u64 = 10;

/// Builds a dedicated HTTP client for AI provider calls that never follows redirects so
/// `x-api-key` and `Authorization` headers cannot be forwarded to another host.
pub(crate) fn build_http_client() -> reqwest::Client {
    crate::http::http_client_builder(None)
        .user_agent(crate::http::APP_USER_AGENT)
        .connect_timeout(crate::http::CONNECT_TIMEOUT)
        .build()
        .expect("AI provider HTTP client builds")
}

pub(crate) fn unreachable(error: &reqwest::Error) -> AiError {
    AnswerError::Network(transport_message(error)).into()
}

fn retry_delay(attempt: usize, retry_after_header: Option<&str>) -> Duration {
    if let Some(secs) = retry_after_header.and_then(|v| v.trim().parse::<u64>().ok()) {
        return Duration::from_secs(secs.clamp(1, MAX_RETRY_AFTER_SECS));
    }
    match attempt {
        0 => Duration::from_millis(1500),
        _ => Duration::from_millis(3500),
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ProviderResponse {
    pub text: Option<String>,
    pub prompt_tokens: Option<i32>,
    pub completion_tokens: Option<i32>,
    pub total_tokens: Option<i32>,
}

/// Sends a chat completion request to the configured provider and extracts text + token usage.
/// Upstream error bodies and credentials are never returned in error messages.
pub(crate) async fn call_provider(
    http: &reqwest::Client,
    cfg: &AiConfig,
    system: &str,
    user_prompt: &str,
    timeout: Duration,
) -> Result<ProviderResponse, AiError> {
    let root = cfg.api_root();
    let model = cfg.effective_model();
    let key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());

    for attempt in 0..=MAX_RATE_LIMIT_RETRIES {
        let request = match cfg.provider.protocol() {
            AiProtocol::OpenAiChat => {
                let req = http.post(format!("{root}/chat/completions"));
                let req = match key {
                    Some(k) => req.bearer_auth(k),
                    None => req,
                };
                req.json(&json!({
                    "model": model,
                    "messages": [
                        {"role": "system", "content": system},
                        {"role": "user", "content": user_prompt},
                    ],
                }))
            }
            AiProtocol::AnthropicMessages => http
                .post(format!("{root}/messages"))
                .header("x-api-key", key.unwrap_or(""))
                .header("anthropic-version", ANTHROPIC_VERSION)
                .json(&json!({
                    "model": model,
                    "max_tokens": ANTHROPIC_MAX_TOKENS,
                    "system": system,
                    "messages": [
                        {"role": "user", "content": user_prompt},
                    ],
                })),
            AiProtocol::Ollama => http.post(format!("{root}/chat")).json(&json!({
                "model": model,
                "messages": [
                    {"role": "system", "content": system},
                    {"role": "user", "content": user_prompt},
                ],
                "stream": false,
            })),
        };

        let response = request
            .timeout(timeout)
            .send()
            .await
            .map_err(|e| unreachable(&e))?;

        match answer::check(response) {
            Ok(response) => return read_answer(cfg.provider, response).await,
            Err(AnswerError::RateLimited { retry_after, .. })
                if attempt < MAX_RATE_LIMIT_RETRIES =>
            {
                tokio::time::sleep(retry_delay(attempt, retry_after.as_deref())).await;
            }
            Err(e) => return Err(e.into()),
        }
    }

    Err(AnswerError::RateLimited {
        status: 429,
        retry_after: None,
    }
    .into())
}

/// Fetches and normalizes the list of model identifiers offered by the configured provider.
/// Upstream error bodies, URLs, and credentials are never returned in error messages.
pub(crate) async fn list_models(
    http: &reqwest::Client,
    cfg: &AiConfig,
    timeout: Duration,
) -> Result<Vec<String>, AiError> {
    let root = cfg.api_root();
    let key = cfg
        .api_key
        .as_deref()
        .map(str::trim)
        .filter(|k| !k.is_empty());

    let request = match cfg.provider.protocol() {
        AiProtocol::OpenAiChat => {
            let req = http.get(format!("{root}/models"));
            match key {
                Some(k) => req.bearer_auth(k),
                None => req,
            }
        }
        AiProtocol::AnthropicMessages => http
            .get(format!("{root}/models?limit=1000"))
            .header("x-api-key", key.unwrap_or(""))
            .header("anthropic-version", ANTHROPIC_VERSION),
        AiProtocol::Ollama => http.get(format!("{root}/tags")),
    };

    let response = request
        .timeout(timeout)
        .send()
        .await
        .map_err(|e| unreachable(&e))?;

    let provider = cfg.provider.name();
    let max = MAX_MODELS_RESPONSE_BYTES;
    let names: Vec<String> = match cfg.provider.protocol() {
        AiProtocol::OpenAiChat | AiProtocol::AnthropicMessages => {
            let list: ModelList = answer::read(provider, response, max).await?;
            rows(provider, "data", list.data)?
                .into_iter()
                .map(|model| model.id)
                .collect()
        }
        AiProtocol::Ollama => {
            let list: OllamaModelList = answer::read(provider, response, max).await?;
            rows(provider, "models", list.models)?
                .into_iter()
                .map(|model| model.name)
                .collect()
        }
    };
    let mut models: Vec<String> = names
        .iter()
        .map(|name| name.trim())
        .filter(|name| !name.is_empty())
        .map(str::to_owned)
        .collect();
    // Exact sort + dedup first, then stable case-insensitive sort preserves exact tie-breaking
    // without allocating per comparison.
    models.sort();
    models.dedup();
    models.sort_by_cached_key(|m| m.to_ascii_lowercase());
    Ok(models)
}

#[derive(Deserialize)]
struct ModelList {
    data: Vec<Row<Model>>,
}

#[derive(Deserialize)]
struct Model {
    id: String,
}

#[derive(Deserialize)]
struct OllamaModelList {
    models: Vec<Row<OllamaModel>>,
}

#[derive(Deserialize)]
struct OllamaModel {
    name: String,
}

#[derive(Deserialize)]
struct ChatAnswer {
    choices: Vec<Row<Choice>>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Choice {
    message: Option<ChoiceMessage>,
    finish_reason: Option<String>,
    /// OpenRouter: the model behind it failed.
    error: Option<Value>,
}

#[derive(Deserialize)]
struct ChoiceMessage {
    #[serde(default)]
    content: Field<String>,
}

#[derive(Deserialize)]
struct MessagesAnswer {
    content: Vec<Row<Block>>,
    usage: Option<Usage>,
}

/// A block of the answer: `text`, or `thinking` and others without a `text` field.
#[derive(Deserialize)]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
}

#[derive(Deserialize)]
struct OllamaAnswer {
    message: OllamaMessage,
    #[serde(default, deserialize_with = "tokens")]
    prompt_eval_count: Option<i32>,
    #[serde(default, deserialize_with = "tokens")]
    eval_count: Option<i32>,
}

#[derive(Deserialize)]
struct OllamaMessage {
    #[serde(deserialize_with = "nullable")]
    content: Option<String>,
}

/// The first two names are OpenAI's, the next two Anthropic's: some gateways send both.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Usage {
    #[serde(deserialize_with = "tokens")]
    prompt_tokens: Option<i32>,
    #[serde(deserialize_with = "tokens")]
    completion_tokens: Option<i32>,
    #[serde(deserialize_with = "tokens")]
    input_tokens: Option<i32>,
    #[serde(deserialize_with = "tokens")]
    output_tokens: Option<i32>,
    #[serde(deserialize_with = "tokens")]
    total_tokens: Option<i32>,
}

/// A token count, None when it is not one: the answer is worth more than what it cost.
fn tokens<'de, D: Deserializer<'de>>(from: D) -> Result<Option<i32>, D::Error> {
    let count = Value::deserialize(from)?;
    Ok(count.as_i64().and_then(|n| i32::try_from(n).ok()))
}

/// The text and the token usage of a chat answer; no text when the model gave none.
pub(crate) async fn read_answer(
    provider: AiProvider,
    response: reqwest::Response,
) -> Result<ProviderResponse, AiError> {
    let name = provider.name();
    let (text, usage) = match provider.protocol() {
        AiProtocol::OpenAiChat => {
            let ChatAnswer { choices, usage } =
                answer::read(name, response, MAX_RESPONSE_BYTES).await?;
            (chat_text(name, rows(name, "choices", choices)?)?, usage)
        }
        AiProtocol::AnthropicMessages => {
            let MessagesAnswer { content, usage } =
                answer::read(name, response, MAX_RESPONSE_BYTES).await?;
            (blocks_text(name, rows(name, "content", content)?)?, usage)
        }
        AiProtocol::Ollama => {
            let answer: OllamaAnswer = answer::read(name, response, MAX_RESPONSE_BYTES).await?;
            let usage = Usage {
                prompt_tokens: answer.prompt_eval_count,
                completion_tokens: answer.eval_count,
                ..Usage::default()
            };
            (written(answer.message.content), Some(usage))
        }
    };
    let usage = usage.unwrap_or_default();
    let prompt_tokens = usage.prompt_tokens.or(usage.input_tokens);
    let completion_tokens = usage.completion_tokens.or(usage.output_tokens);
    Ok(ProviderResponse {
        text,
        prompt_tokens,
        completion_tokens,
        total_tokens: resolve_total(usage.total_tokens, prompt_tokens, completion_tokens),
    })
}

fn written(text: Option<String>) -> Option<String> {
    text.filter(|text| !text.trim().is_empty())
}

/// The first choice with a text. A model that stopped by itself has a `content`; one that was cut
/// short, refused or failed may have none.
fn chat_text(provider: &'static str, choices: Vec<Choice>) -> Result<Option<String>, AnswerError> {
    for choice in choices {
        if let Some(Field::Given(content)) = choice.message.map(|m| m.content) {
            if let Some(text) = written(content) {
                return Ok(Some(text));
            }
        } else if choice.error.is_none()
            && choice.finish_reason.is_none_or(|reason| reason == "stop")
        {
            return Err(answer::unexpected(
                provider,
                "choices[]: missing field `message.content`",
            ));
        }
        if let Some(error) = choice.error {
            return Err(answer::refused(&error));
        }
    }
    Ok(None)
}

/// The first text block, thinking blocks skipped.
fn blocks_text(provider: &'static str, blocks: Vec<Block>) -> Result<Option<String>, AnswerError> {
    for block in blocks.into_iter().filter(|block| block.kind == "text") {
        let Some(text) = block.text else {
            return Err(answer::unexpected(
                provider,
                "content[]: missing field `text`",
            ));
        };
        if let Some(text) = written(Some(text)) {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

fn resolve_total(explicit: Option<i32>, pt: Option<i32>, ct: Option<i32>) -> Option<i32> {
    explicit.or_else(|| {
        if pt.is_some() || ct.is_some() {
            Some(pt.unwrap_or(0).saturating_add(ct.unwrap_or(0)))
        } else {
            None
        }
    })
}
