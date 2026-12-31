//! Reads what another server answers, with a size cap: one that never stops must not fill the memory.

use serde::de::DeserializeOwned;

/// More than any page, price history or account list a provider sends.
pub const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// Failure while reading a size-bounded upstream HTTP response body.
#[derive(Debug)]
pub enum ReadBodyError {
    Transport(reqwest::Error),
    TooLarge { limit: usize },
}

/// Streams a `reqwest::Response` chunk-by-chunk, failing immediately once total bytes exceed
/// `max_bytes` so a hostile or runaway upstream response can never cause unbounded memory growth.
pub async fn read_capped_bytes(
    mut resp: reqwest::Response,
    max_bytes: usize,
) -> Result<Vec<u8>, ReadBodyError> {
    if let Some(len) = resp.content_length()
        && len > max_bytes as u64
    {
        return Err(ReadBodyError::TooLarge { limit: max_bytes });
    }
    let mut buf = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(ReadBodyError::Transport)? {
        if buf.len().saturating_add(chunk.len()) > max_bytes {
            return Err(ReadBodyError::TooLarge { limit: max_bytes });
        }
        buf.extend_from_slice(&chunk);
    }
    Ok(buf)
}

/// Streams a size-bounded upstream HTTP response body and decodes it as UTF-8 (lossy fallback,
/// matching `reqwest::Response::text`).
pub async fn read_capped_text(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Result<String, ReadBodyError> {
    let bytes = read_capped_bytes(resp, max_bytes).await?;
    Ok(String::from_utf8_lossy(&bytes).into_owned())
}

/// The JSON body, `None` when it is cut short, too large or not the expected JSON.
pub async fn read_capped_json<T: DeserializeOwned>(
    resp: reqwest::Response,
    max_bytes: usize,
) -> Option<T> {
    let bytes = read_capped_bytes(resp, max_bytes).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}
