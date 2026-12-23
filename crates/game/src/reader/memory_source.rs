//! Platform-independent memory-access seam for the F2 memory reader.
//!
//! [`MemorySource`] is the only thing the reader stack needs from the OS:
//! "where is this module loaded?" and "give me these bytes". The Windows
//! implementation ([`crate::reader::memory::WinProcessMemory`], `cfg(windows)`)
//! uses `OpenProcess` + `Toolhelp32` + `ReadProcessMemory`; tests (and the
//! headless Linux build) use [`MockMemorySource`], a fake address space.
//!
//! [`MemoryItemReader`] composes a [`MemorySource`] with an
//! [`OffsetTable`](crate::reader::offsets::OffsetTable) and implements
//! [`GameReader`], so the whole capture path is exercised on Linux without a
//! game client.

use std::collections::BTreeMap;
use std::sync::Arc;

use exilium_data::Item;

use crate::error::{GameError, Result};
use crate::parser::{parse_clipboard, LocaleMap};
use crate::reader::offsets::{OffsetTable, HOVERED_ITEM_ENTRY};
use crate::reader::GameReader;

/// Minimal read-only view of a target process' address space.
///
/// Addresses are absolute virtual addresses in the target process (x86-64).
/// Implementations must be `Send + Sync` because the hotkey/UI threads share
/// one reader.
pub trait MemorySource: Send + Sync {
    /// Base address of a loaded module (e.g. `"PathOfExile2.exe"`).
    fn module_base(&self, module: &str) -> Result<usize>;

    /// Read exactly `len` bytes at `addr`, or fail.
    ///
    /// Errors must not panic: unmapped/bad addresses become
    /// [`GameError::Unsupported`] so the app can fall back to the clipboard.
    fn read(&self, addr: usize, len: usize) -> Result<Vec<u8>>;
}

/// A [`MemorySource`] over an in-memory fake address space.
///
/// Regions are registered with [`MockMemorySource::write`] and must not
/// overlap; reads must fall entirely inside one region, mirroring
/// `ReadProcessMemory`'s all-or-nothing behaviour.
#[derive(Debug, Default, Clone)]
pub struct MockMemorySource {
    modules: BTreeMap<String, usize>,
    regions: BTreeMap<usize, Vec<u8>>,
}

impl MockMemorySource {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register a module base address (`module_base("name")` returns it).
    pub fn with_module(mut self, module: &str, base: usize) -> Self {
        self.modules.insert(module.to_string(), base);
        self
    }

    /// Map (or extend) a region of bytes starting at `addr`.
    pub fn write(mut self, addr: usize, bytes: &[u8]) -> Self {
        self.regions
            .entry(addr)
            .and_modify(|buf| buf.extend_from_slice(bytes))
            .or_insert_with(|| bytes.to_vec());
        self
    }

    /// Store a native pointer-sized value (little-endian) at `addr`.
    pub fn write_ptr(self, addr: usize, value: usize) -> Self {
        self.write(addr, &value.to_le_bytes())
    }
}

impl MemorySource for MockMemorySource {
    fn module_base(&self, module: &str) -> Result<usize> {
        self.modules.get(module).copied().ok_or_else(|| {
            GameError::Unsupported(format!("mock source: module `{module}` is not loaded"))
        })
    }

    fn read(&self, addr: usize, len: usize) -> Result<Vec<u8>> {
        for (start, bytes) in &self.regions {
            let end = start + bytes.len();
            if addr >= *start && addr + len <= end {
                let offset = addr - start;
                return Ok(bytes[offset..offset + len].to_vec());
            }
        }
        Err(GameError::Unsupported(format!(
            "mock source: {len} bytes at {addr:#x} are not mapped"
        )))
    }
}

/// [`GameReader`] backed by a [`MemorySource`] and a data-driven offset table.
///
/// This is the real capture path: resolve the configured entry's pointer chain,
/// read + decode its text buffer, and parse it with the same
/// [`parse_clipboard`] parser the clipboard fallback uses. It never invents
/// item data — if the table lacks a text layout the call fails with
/// `GameError::Unsupported("offset table does not describe an item-text layout")`.
pub struct MemoryItemReader {
    source: Arc<dyn MemorySource>,
    offsets: OffsetTable,
    entry: String,
    locale: Arc<LocaleMap>,
}

impl std::fmt::Debug for MemoryItemReader {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MemoryItemReader")
            .field("entry", &self.entry)
            .field("game_version", &self.offsets.game_version)
            .finish()
    }
}

impl MemoryItemReader {
    /// Reader for the conventional `hovered_item_tooltip` entry.
    pub fn new(source: Arc<dyn MemorySource>, offsets: OffsetTable) -> Self {
        Self::with_entry(source, offsets, HOVERED_ITEM_ENTRY)
    }

    /// Reader for a specific offset-table entry name.
    pub fn with_entry(
        source: Arc<dyn MemorySource>,
        offsets: OffsetTable,
        entry: impl Into<String>,
    ) -> Self {
        Self {
            source,
            offsets,
            entry: entry.into(),
            locale: Arc::new(LocaleMap::new()),
        }
    }

    /// Attach a locale stat-name table (F9).
    pub fn with_locale_map(mut self, locale: LocaleMap) -> Self {
        self.locale = Arc::new(locale);
        self
    }

    /// The offset entry this reader resolves.
    pub fn entry(&self) -> &str {
        &self.entry
    }

    /// Raw decoded tooltip/item text, or `None` when the buffer is empty.
    pub fn hovered_item_text(&self) -> Result<Option<String>> {
        let text = self.offsets.resolve_item_text(&self.entry, self.source.as_ref())?;
        let trimmed = text.trim();
        if trimmed.is_empty() {
            Ok(None)
        } else {
            Ok(Some(text))
        }
    }
}

impl GameReader for MemoryItemReader {
    fn hovered_item(&self) -> Result<Option<Item>> {
        match self.hovered_item_text()? {
            None => Ok(None),
            Some(text) => parse_clipboard(&text, &self.locale).map(Some),
        }
    }

    /// Memory capture has no window-focus signal of its own; the UI layer
    /// pairs it with the platform window check before invoking a hotkey.
    fn game_window_present(&self) -> bool {
        false
    }
}
