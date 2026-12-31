//! Response text cleaning and structured JSON parsing for AI categorization answers,
//! matching Spring AI's BeanOutputConverter (ThinkingTagCleaner + MarkdownCodeBlockCleaner)
//! and SpringAiCategorizer.toSuggestion.

use std::str::FromStr;
use std::sync::LazyLock;

use regex::Regex;
use rust_decimal::Decimal;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer};
use serde_json::Value;

use crate::ai::error::AiError;
use crate::budget::ai_job::CategorySuggestion;
use crate::market::answer::{self, AnswerError, nullable};

/// Patterns from Spring AI's ThinkingTagCleaner.DEFAULT_PATTERNS.
static THINKING_PATTERNS: LazyLock<Vec<Regex>> = LazyLock::new(|| {
    [
        r"(?is)<thinking>.*?</thinking>\s*",
        r"(?is)<think>.*?</think>\s*",
        r"(?is)<reasoning>.*?</reasoning>\s*",
        r"(?is)```thinking.*?```\s*",
        r"(?is)<!--\s*thinking:.*?-->\s*",
    ]
    .into_iter()
    .map(|p| Regex::new(p).expect("valid thinking-tag regex"))
    .collect()
});

/// Strips thinking tags, outer markdown code fences, and surrounding whitespace.
pub(crate) fn clean_response_text(raw: &str) -> String {
    let mut text = raw.trim().to_owned();
    if text.contains('<') || text.contains('`') {
        for pattern in THINKING_PATTERNS.iter() {
            let cleaned = pattern.replace_all(&text, "");
            if cleaned != text {
                text = cleaned.into_owned();
            }
        }
    }
    text = strip_markdown_code_block(&text);
    text.trim().to_owned()
}

fn strip_markdown_code_block(input: &str) -> String {
    let trimmed = input.trim();
    if trimmed.len() >= 6 && trimmed.starts_with("```") && trimmed.ends_with("```") {
        let mut inner = match trimmed.split_once('\n') {
            Some((first, rest)) if first.trim().len() > 3 => rest,
            Some(_) => trimmed.strip_prefix("```").unwrap_or(trimmed),
            None => "",
        };
        if let Some(stripped) = inner.strip_suffix("```") {
            inner = stripped;
        }
        return inner.trim().to_owned();
    }
    trimmed.to_owned()
}

/// The answer the prompt asks for.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Answer {
    #[serde(deserialize_with = "nullable")]
    category_slug: Option<String>,
    confidence: Option<Confidence>,
}

/// A number, which some models write as text.
struct Confidence(Decimal);

impl<'de> Deserialize<'de> for Confidence {
    fn deserialize<D: Deserializer<'de>>(from: D) -> Result<Self, D::Error> {
        let text = match Value::deserialize(from)? {
            Value::Number(number) => number.to_string(),
            Value::String(text) => text.trim().to_owned(),
            _ => return Err(D::Error::custom("not a number")),
        };
        Decimal::from_str(&text)
            .or_else(|_| Decimal::from_scientific(&text))
            .map(Self)
            .map_err(|_| D::Error::custom("not a number"))
    }
}

/// Parses the model's text answer into an optional category suggestion.
///
/// Returns `Ok(None)` when the model abstains (`categorySlug` is empty, null, or `"unknown"`),
/// `Ok(Some(...))` with normalized slug and confidence clamped to `[0, 1]`, or `Err` on malformed
/// JSON, a missing `categorySlug` or a wrong field type.
pub(crate) fn parse_answer(
    provider: &'static str,
    raw: &str,
) -> Result<Option<CategorySuggestion>, AiError> {
    let cleaned = clean_response_text(raw);
    let answer: Answer =
        answer::decode(provider, cleaned.as_bytes()).map_err(|error| match error {
            AnswerError::Shape(place) => AiError::Reply(place),
            other => AiError::Reply(other.to_string()),
        })?;

    let slug = answer.category_slug.unwrap_or_default();
    let slug = slug.trim().to_lowercase();
    if slug.is_empty() || slug == "unknown" {
        return Ok(None);
    }

    Ok(Some(CategorySuggestion {
        category_slug: slug,
        confidence: answer
            .confidence
            .map_or(Decimal::ZERO, |c| c.0.clamp(Decimal::ZERO, Decimal::ONE)),
    }))
}
