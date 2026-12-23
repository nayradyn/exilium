//! Item capture: the [`GameReader`] trait and its implementations.
//!
//! - [`NullReader`] — always reports "no hovered item" (safe default / tests).
//! - [`ClipboardReader`] — pure-logic fallback: asks a caller-supplied clipboard
//!   source for text and parses it (F3). Clipboard access itself is injected
//!   (`Fn() -> Option<String>`) so the crate stays dependency-light and testable
//!   on headless machines; the app wires the real clipboard getter here.
//! - [`memory_source::MemoryItemReader`] — real memory capture: resolves the
//!   data-driven pointer chain (`offsets` module, JSON file) through a
//!   [`memory_source::MemorySource`], decodes the text buffer and parses it.
//!   Platform-independent (tested with [`memory_source::MockMemorySource`]); on
//!   Windows `memory::WinProcessMemory` supplies the actual process reads.

pub mod memory_source;
pub mod offsets;
#[cfg(windows)]
pub mod memory;

use std::sync::Arc;

use exilium_data::Item;

use crate::error::Result;
use crate::parser::{parse_clipboard, LocaleMap};

/// Platform-abstraction for "what item is the player hovering right now?".
///
/// Implementations must be cheap to call on the hotkey thread; they may return
/// `Ok(None)` when the game is not focused or no item tooltip is shown.
pub trait GameReader: Send + Sync {
    /// Read (or parse from clipboard) the currently hovered item.
    fn hovered_item(&self) -> Result<Option<Item>>;
    /// Whether the PoE2 client window is currently focused/present.
    fn game_window_present(&self) -> bool;
}

/// Fallback reader that never returns an item.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullReader;

impl GameReader for NullReader {
    fn hovered_item(&self) -> Result<Option<Item>> {
        Ok(None)
    }

    fn game_window_present(&self) -> bool {
        false
    }
}

type ClipboardSource = dyn Fn() -> Option<String> + Send + Sync;

/// Clipboard-based reader: parses PoE2 item text (structured `Ctrl+C` text or a
/// human tooltip) obtained from an injected clipboard source.
pub struct ClipboardReader {
    source: Box<ClipboardSource>,
    locale: Arc<LocaleMap>,
}

impl std::fmt::Debug for ClipboardReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClipboardReader")
            .field("locale_entries", &self.locale.len())
            .finish()
    }
}

impl ClipboardReader {
    /// Build a reader from any clipboard getter, e.g. a closure around the UI
    /// crate's clipboard handle.
    pub fn new<F>(source: F) -> Self
    where
        F: Fn() -> Option<String> + Send + Sync + 'static,
    {
        Self {
            source: Box::new(source),
            locale: Arc::new(LocaleMap::new()),
        }
    }

    /// Reader over fixed text (tests, CLI `exilium inspect <clip>`).
    pub fn from_text(text: impl Into<String>) -> Self {
        let text = text.into();
        Self::new(move || Some(text.clone()))
    }

    /// Attach a locale stat-name → `StatId` table.
    pub fn with_locale_map(mut self, locale: LocaleMap) -> Self {
        self.locale = Arc::new(locale);
        self
    }

    pub fn set_locale(&mut self, locale: LocaleMap) {
        self.locale = Arc::new(locale);
    }

    pub fn locale(&self) -> &LocaleMap {
        &self.locale
    }
}

impl GameReader for ClipboardReader {
    fn hovered_item(&self) -> Result<Option<Item>> {
        match (self.source)() {
            None => Ok(None),
            Some(text) if text.trim().is_empty() => Ok(None),
            Some(text) => parse_clipboard(&text, &self.locale).map(Some),
        }
    }

    /// Clipboard mode cannot tell whether the game window is present; the UI
    /// layer supplies window focus tracking. Always `false` here.
    fn game_window_present(&self) -> bool {
        false
    }
}
