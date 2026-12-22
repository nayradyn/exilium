//! x2-game — platform integration for Exiled Exchange RS.
//!
//! Responsibilities (see `PROJECT.md` F1/F2/F3/F8/F9):
//! - **F1**: global hotkey registry (`hotkey`) with data-driven JSON rebinding and a
//!   pluggable backend (real `rdev` backend behind the `rdev-hotkeys` feature, stub
//!   otherwise).
//! - **F2**: [`reader::GameReader`] trait for reading the hovered item; the Windows
//!   memory reader is a documented stub (see `docs/memory.md`), with graceful
//!   fallback to the clipboard reader.
//! - **F3**: pure, unit-tested parsers for PoE2 item text — both the structured
//!   `Ctrl+C` clipboard format (`Item Class:` / `Rarity:` / `--------`) and the
//!   human-readable hover tooltip — plus trade-URL / chat-link classification
//!   (see `docs/links.md`).
//! - **F8/F9**: default hotkey actions for wiki/hideout/widget, and a
//!   locale-aware stat-name → `StatId` mapping hook.
//!
//! No `unsafe` outside `reader::memory` (Windows-only, currently a stub).

pub mod error;
pub mod hotkey;
pub mod parser;
pub mod reader;

pub use error::{GameError, Result};
pub use hotkey::{
    default_backend, ActionId, HotkeyBackend, HotkeyConfig, HotkeyError, HotkeyRegistry, Key,
    KeyCombo, StubBackend, ACTION_HIDEOUT, ACTION_PRICE_CHECK, ACTION_STICKY_PRICE_CHECK,
    ACTION_WIDGET_OVERLAY, ACTION_WIKI_LOOKUP, DEFAULT_BINDINGS,
};
pub use parser::{
    parse_clipboard, parse_item_link, parse_tooltip, parse_tooltip_with_locale, ClipboardContent,
    LocaleMap, TradeLink,
};
pub use reader::{ClipboardReader, GameReader, NullReader};
