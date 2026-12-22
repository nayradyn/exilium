//! Error types shared by the game-integration modules.

use crate::hotkey::HotkeyError;

#[derive(Debug, thiserror::Error)]
pub enum GameError {
    /// Item text did not contain a recognisable item header / metadata.
    #[error("failed to parse item text: {0}")]
    Parse(String),
    /// Feature is unavailable on this platform / build configuration, or the input
    /// is a format we deliberately do not handle yet (see the message).
    #[error("unsupported: {0}")]
    Unsupported(String),
    /// Hotkey registry / config failure.
    #[error(transparent)]
    Hotkey(#[from] HotkeyError),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

pub type Result<T> = std::result::Result<T, GameError>;
