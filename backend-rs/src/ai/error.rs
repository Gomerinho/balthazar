//! Why a call to the AI provider gave no answer, in the words the admin reads.

use crate::market::answer::AnswerError;

#[derive(Debug, Clone, thiserror::Error)]
pub(crate) enum AiError {
    #[error("Failed to read AI configuration")]
    Settings,
    #[error("Failed to decrypt stored AI API key")]
    Key,
    #[error("{}", in_words(.0))]
    Provider(#[from] AnswerError),
    /// The model's text is not the JSON it was asked for. Already logged.
    #[error("Failed to parse model answer, at {0}")]
    Reply(String),
}

fn in_words(error: &AnswerError) -> String {
    match error {
        AnswerError::Network(what) => format!("Connection failed: {what}"),
        AnswerError::RateLimited { status, .. } | AnswerError::Http(status) => {
            format!("The provider answered HTTP {status}")
        }
        AnswerError::Refused(code) => format!("The provider refused the request: {code}"),
        AnswerError::Shape(_) => "The provider returned an unreadable answer".to_owned(),
    }
}
