//! Error types for `exilium-trade`.

use thiserror::Error;

#[derive(Debug, Error)]
pub enum TradeError {
    /// Transport / HTTP failure (network error or non-2xx without an API error body).
    #[error("http error: {0}")]
    Http(String),
    /// JSON (de)serialization failure.
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
    /// Structured error returned by the official trade API:
    /// `{"error": {"code": 2, "message": "..."}}`.
    #[error("trade api error {code}: {message}")]
    Api { code: i64, message: String },
    /// HTTP 429 (or exhausted retries on rate limiting).
    #[error("rate limited (retry after {retry_after_secs:?}s)")]
    RateLimited { retry_after_secs: Option<u64> },
    /// A `StatId` could not be mapped to a trade-site stat id.
    #[error("unknown stat id: {0}")]
    UnknownStat(String),
    /// The caller-supplied query cannot be serialized to a valid API query.
    #[error("invalid query: {0}")]
    InvalidQuery(String),
    /// Injected transport failure (used by tests / alternative transports).
    #[error("transport error: {0}")]
    Transport(String),
}

impl TradeError {
    /// True when the error is a rate-limit signal and a retry may succeed later.
    pub fn is_rate_limited(&self) -> bool {
        matches!(self, TradeError::RateLimited { .. })
    }
}
