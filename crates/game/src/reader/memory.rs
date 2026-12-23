//! Windows memory reader — **stub**.
//!
//! F2 (EE2 parity) reads the hovered item tooltip straight out of the PoE2 client
//! process. That requires platform APIs (`ReadProcessMemory`, module enumeration,
//! `OpenProcess`) and per-patch offsets; this headless crate ships the trait seam,
//! the data-driven offset table ([`crate::reader::offsets`]) and the design notes
//! in `docs/memory.md`, but the actual memory read is not implemented yet.
//!
//! Wiring plan (see `docs/memory.md`):
//! 1. Add `windows` + `read-process-memory` under
//!    `[target.'cfg(windows)'.dependencies]` in `Cargo.toml`.
//! 2. Find the `PathOfExile2.exe` process and its module base.
//! 3. `OffsetTable::from_path(offsets_json)` → `resolve("hovered_item_tooltip", ...)`.
//! 4. Read the UTF-16 tooltip buffer and hand it to
//!    [`crate::parser::parse_tooltip_with_locale`].

use std::path::Path;

use exilium_data::Item;

use crate::error::{GameError, Result};
use crate::reader::offsets::OffsetTable;
use crate::reader::GameReader;

/// Windows-only memory reader stub holding a loaded offset table.
#[derive(Debug)]
pub struct MemoryGameReader {
    /// Target process id of the PoE2 client.
    pub pid: u32,
    /// Offset table loaded from the JSON described in `docs/memory.md`.
    pub offsets: OffsetTable,
}

impl MemoryGameReader {
    /// Load a reader configuration from a data-driven offsets JSON file.
    pub fn load(pid: u32, offsets_path: impl AsRef<Path>) -> Result<Self> {
        let offsets = OffsetTable::from_path(offsets_path)?;
        Ok(Self { pid, offsets })
    }
}

impl GameReader for MemoryGameReader {
    fn hovered_item(&self) -> Result<Option<Item>> {
        // TODO(F2): open the process, resolve `hovered_item_tooltip` through
        // `self.offsets.resolve(...)` using ReadProcessMemory, decode the
        // UTF-16 tooltip string and parse it. Until then the app must fall back
        // to `ClipboardReader`.
        Err(GameError::Unsupported(format!(
            "Windows memory reader is a documented stub (pid {}, game_version {}); \
             use ClipboardReader fallback — see docs/memory.md",
            self.pid, self.offsets.game_version
        )))
    }

    fn game_window_present(&self) -> bool {
        // TODO(F2): check that `pid` is alive and its main window is foreground.
        false
    }
}
