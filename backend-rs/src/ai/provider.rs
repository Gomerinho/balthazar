//! Provider-specific HTTP transport for AI chat and model listing over reqwest.

use std::time::Duration;

use serde_json::{Value, json};

use crate::admin::settings::{AiConfig, AiProtocol, AiProvider};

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
    reqwest::Client::builder()
        .user_agent(concat!("picsou/", env!("CARGO_PKG_VERSION")))
        .connect_timeout(Duration::from_secs(10))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .expect("AI provider HTTP client builds")
}

fn is_retryable_status(status: reqwest::StatusCode) -> bool {
    status == reqwest::StatusCode::TOO_MANY_REQUESTS || status.as_u16() == 529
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

async fn read_json_with_cap(
    mut response: reqwest::Response,
    max_bytes: usize,
) -> Result<Value, String> {
    let unreadable = || "The provider returned an unreadable answer".to_owned();
    if response
        .content_length()
        .is_some_and(|len| len > max_bytes as u64)
    {
        return Err(unreadable());
    }
    let mut buf = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|_| unreadable())? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(unreadable());
        }
        buf.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&buf).map_err(|_| unreadable())
}

/// Reads an upstream AI HTTP response body up to `MAX_RESPONSE_BYTES` and parses it as JSON.
pub(crate) async fn read_json_capped(response: reqwest::Response) -> Result<Value, String> {
    read_json_with_cap(response, MAX_RESPONSE_BYTES).await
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
) -> Result<ProviderResponse, String> {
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
            .map_err(|e| format!("Connection failed: {}", e.without_url()))?;

        let status = response.status();
        if !status.is_success() {
            if is_retryable_status(status) && attempt < MAX_RATE_LIMIT_RETRIES {
                let retry_after = response
                    .headers()
                    .get(reqwest::header::RETRY_AFTER)
                    .and_then(|v| v.to_str().ok());
                let delay = retry_delay(attempt, retry_after);
                tokio::time::sleep(delay).await;
                continue;
            }
            return Err(format!("The provider answered HTTP {}", status.as_u16()));
        }

        let body = read_json_capped(response).await?;
        return Ok(extract_response(cfg.provider, &body));
    }

    Err("The provider answered HTTP 429".to_owned())
}

/// Fetches and normalizes the list of model identifiers offered by the configured provider.
/// Upstream error bodies, URLs, and credentials are never returned in error messages.
pub(crate) async fn list_models(
    http: &reqwest::Client,
    cfg: &AiConfig,
    timeout: Duration,
) -> Result<Vec<String>, String> {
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
        .map_err(|e| format!("Connection failed: {}", e.without_url()))?;

    let status = response.status();
    if !status.is_success() {
        return Err(format!("The provider answered HTTP {}", status.as_u16()));
    }

    let body = read_json_with_cap(response, MAX_MODELS_RESPONSE_BYTES).await?;
    extract_models(cfg.provider.protocol(), &body)
}

pub(crate) fn extract_models(protocol: AiProtocol, body: &Value) -> Result<Vec<String>, String> {
    let unreadable = || "The provider returned an unreadable answer".to_owned();
    let (list_key, id_key) = match protocol {
        AiProtocol::OpenAiChat | AiProtocol::AnthropicMessages => ("data", "id"),
        AiProtocol::Ollama => ("models", "name"),
    };
    let items = body
        .get(list_key)
        .and_then(Value::as_array)
        .ok_or_else(unreadable)?;
    let mut models: Vec<String> = items
        .iter()
        .filter_map(|item| {
            item.get(id_key)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .collect();
    // Exact sort + dedup first, then stable case-insensitive sort preserves exact tie-breaking
    // without allocating per comparison.
    models.sort();
    models.dedup();
    models.sort_by_cached_key(|m| m.to_ascii_lowercase());
    Ok(models)
}

pub(crate) fn extract_response(provider: AiProvider, body: &Value) -> ProviderResponse {
    match provider.protocol() {
        AiProtocol::OpenAiChat => {
            let text = body
                .get("choices")
                .and_then(Value::as_array)
                .and_then(|choices| {
                    choices.iter().find_map(|c| {
                        c.pointer("/message/content")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                    })
                })
                .map(str::to_owned);
            let pt = body.pointer("/usage/prompt_tokens").and_then(json_as_i32);
            let ct = body
                .pointer("/usage/completion_tokens")
                .and_then(json_as_i32);
            let tt = resolve_total(
                body.pointer("/usage/total_tokens").and_then(json_as_i32),
                pt,
                ct,
            );
            ProviderResponse {
                text,
                prompt_tokens: pt,
                completion_tokens: ct,
                total_tokens: tt,
            }
        }
        AiProtocol::AnthropicMessages => {
            // Skip thinking / redacted_thinking blocks: take the first text block with non-blank text.
            let text = body
                .get("content")
                .and_then(Value::as_array)
                .and_then(|blocks| {
                    blocks.iter().find_map(|b| {
                        if b.get("type").and_then(Value::as_str) != Some("text") {
                            return None;
                        }
                        b.get("text")
                            .and_then(Value::as_str)
                            .filter(|s| !s.trim().is_empty())
                    })
                })
                .map(str::to_owned);
            let pt = body.pointer("/usage/input_tokens").and_then(json_as_i32);
            let ct = body.pointer("/usage/output_tokens").and_then(json_as_i32);
            let tt = resolve_total(
                body.pointer("/usage/total_tokens").and_then(json_as_i32),
                pt,
                ct,
            );
            ProviderResponse {
                text,
                prompt_tokens: pt,
                completion_tokens: ct,
                total_tokens: tt,
            }
        }
        AiProtocol::Ollama => {
            let text = body
                .pointer("/message/content")
                .and_then(Value::as_str)
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned);
            let pt = body.get("prompt_eval_count").and_then(json_as_i32);
            let ct = body.get("eval_count").and_then(json_as_i32);
            let tt = resolve_total(None, pt, ct);
            ProviderResponse {
                text,
                prompt_tokens: pt,
                completion_tokens: ct,
                total_tokens: tt,
            }
        }
    }
}

fn json_as_i32(v: &Value) -> Option<i32> {
    v.as_i64()
        .and_then(|n| i32::try_from(n).ok())
        .or_else(|| v.as_u64().and_then(|n| i32::try_from(n).ok()))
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
