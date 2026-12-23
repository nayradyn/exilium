//! Data-driven pointer-offset tables for the memory reader.
//!
//! Offsets live in a JSON file so a game patch can be supported by editing data
//! (or shipping a new file) rather than rebuilding. This module is platform
//! independent: it loads the table and computes pointer-chain addresses through
//! an injected `read_pointer` hook, so the chain arithmetic is unit-tested on
//! Linux even though the Windows reader itself is a stub.
//!
//! See `docs/memory.md` for the full design.

use std::collections::BTreeMap;
use std::path::Path;

use serde::{Deserialize, Serialize};

use crate::error::{GameError, Result};
use crate::reader::memory_source::MemorySource;

/// Conventional name of the entry describing the hovered-item text buffer.
pub const HOVERED_ITEM_ENTRY: &str = "hovered_item_tooltip";

/// Alias kept for call sites that prefer the "reader offsets" name.
pub type ReaderOffsets = OffsetTable;

/// One pointer chain entry. Chain evaluation:
///
/// ```text
/// addr = module_base + base_offset
/// for offset in offsets: addr = read_pointer(addr) + offset
/// addr += final_offset
/// ```
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PointerPath {
    /// Module whose base address anchors the chain (e.g. `"PathOfExile2.exe"`).
    pub module: String,
    /// Static offset from the module base.
    pub base_offset: u64,
    /// Dereference-and-add steps, applied in order.
    #[serde(default)]
    pub offsets: Vec<u64>,
    /// Final byte offset of the field being read (e.g. the tooltip struct).
    #[serde(default)]
    pub final_offset: u64,
    /// Free-form patch notes / provenance for this chain.
    #[serde(default)]
    pub note: String,
    /// How to interpret the bytes at the resolved address. `None` means the
    /// table describes a raw address only; reading item text through it is an
    /// explicit [`GameError::Unsupported`] (see [`OffsetTable::resolve_item_text`]).
    #[serde(default)]
    pub layout: Option<TextLayout>,
}

/// Byte-level encoding of a text buffer pointed to by a [`PointerPath`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum TextEncoding {
    /// Plain UTF-8 (e.g. a `char*` buffer).
    Utf8,
    /// UTF-16 little-endian (Windows-native `wchar_t` buffers).
    Utf16Le,
}

/// Description of a text buffer at the end of a pointer chain.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct TextLayout {
    pub encoding: TextEncoding,
    /// Hard cap on bytes read from the target process (defensive: a broken
    /// offset must not make us copy megabytes).
    #[serde(default = "default_max_bytes")]
    pub max_bytes: usize,
    /// Stop at the first NUL terminator instead of consuming `max_bytes`.
    #[serde(default = "default_true")]
    pub nul_terminated: bool,
}

fn default_max_bytes() -> usize {
    64 * 1024
}

fn default_true() -> bool {
    true
}

impl Default for TextLayout {
    fn default() -> Self {
        Self {
            encoding: TextEncoding::Utf16Le,
            max_bytes: default_max_bytes(),
            nul_terminated: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OffsetTable {
    pub game_version: String,
    pub entries: BTreeMap<String, PointerPath>,
}

impl OffsetTable {
    pub fn from_json_str(json: &str) -> Result<Self> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn from_path(path: impl AsRef<Path>) -> Result<Self> {
        let text = std::fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    pub fn pointer_path(&self, name: &str) -> Option<&PointerPath> {
        self.entries.get(name)
    }

    /// Resolve a named pointer chain to a concrete address using `read_pointer`
    /// to dereference intermediate addresses.
    ///
    /// `read_pointer(addr)` should return the pointer-sized value stored at
    /// `addr` (on Windows: `ReadProcessMemory`). Errors are surfaced with the
    /// failing address for debugging.
    pub fn resolve(
        &self,
        name: &str,
        module_base: u64,
        read_pointer: &mut dyn FnMut(u64) -> std::result::Result<u64, String>,
    ) -> Result<u64> {
        let path = self
            .pointer_path(name)
            .ok_or_else(|| GameError::Unsupported(format!("offset entry `{name}` not in table")))?;
        let mut addr = module_base.wrapping_add(path.base_offset);
        for offset in &path.offsets {
            let ptr = read_pointer(addr).map_err(|e| {
                GameError::Unsupported(format!(
                    "pointer read failed at {addr:#x} for `{name}`: {e}"
                ))
            })?;
            addr = ptr.wrapping_add(*offset);
        }
        Ok(addr.wrapping_add(path.final_offset))
    }

    /// Resolve a named pointer chain against a live [`MemorySource`].
    ///
    /// This is the platform-independent core: the module base comes from
    /// [`MemorySource::module_base`] and each dereference step is a
    /// pointer-sized [`MemorySource::read`] decoded little-endian (x86-64).
    pub fn resolve_with(&self, name: &str, source: &dyn MemorySource) -> Result<usize> {
        let path = self
            .pointer_path(name)
            .ok_or_else(|| GameError::Unsupported(format!("offset entry `{name}` not in table")))?;
        let base = source.module_base(&path.module)?;
        let mut addr = base.wrapping_add(usize::try_from(path.base_offset).map_err(|_| {
            GameError::Unsupported(format!("base_offset {:#x} does not fit usize", path.base_offset))
        })?);
        let ptr_size = std::mem::size_of::<usize>();
        for offset in &path.offsets {
            let raw = source.read(addr, ptr_size)?;
            let ptr = usize::from_le_bytes(raw.as_slice().try_into().map_err(|_| {
                GameError::Unsupported(format!(
                    "short pointer read at {addr:#x} for `{name}`: got {} bytes",
                    raw.len()
                ))
            })?);
            let add = usize::try_from(*offset).map_err(|_| {
                GameError::Unsupported(format!("offset {offset:#x} does not fit usize"))
            })?;
            addr = ptr.wrapping_add(add);
        }
        let final_offset = usize::try_from(path.final_offset).map_err(|_| {
            GameError::Unsupported(format!(
                "final_offset {:#x} does not fit usize",
                path.final_offset
            ))
        })?;
        Ok(addr.wrapping_add(final_offset))
    }

    /// Resolve `name` and decode the text buffer at its end.
    ///
    /// Returns [`GameError::Unsupported`] when the table entry does not declare
    /// a [`TextLayout`] — we refuse to guess how bytes map to an item string.
    pub fn resolve_item_text(&self, name: &str, source: &dyn MemorySource) -> Result<String> {
        let path = self
            .pointer_path(name)
            .ok_or_else(|| GameError::Unsupported(format!("offset entry `{name}` not in table")))?;
        let layout = path.layout.as_ref().ok_or_else(|| {
            GameError::Unsupported("offset table does not describe an item-text layout".into())
        })?;
        let addr = self.resolve_with(name, source)?;
        let raw = read_text_window(source, addr, layout)?;
        decode_text(&raw, layout)
    }
}

/// Read up to `layout.max_bytes` from `addr`, growing the read window until a
/// NUL terminator (for `nul_terminated` layouts) or the cap is reached.
///
/// Real text buffers sit at the front of small heap blocks; reading a fixed
/// 64 KiB could run past the allocation and fail, so we start small and grow.
/// A failed *later* read keeps the bytes already obtained (partial text is
/// still useful to the parser); a failed first read is an error.
fn read_text_window(source: &dyn MemorySource, addr: usize, layout: &TextLayout) -> Result<Vec<u8>> {
    let cap = layout.max_bytes.max(2);
    let mut window = 256.min(cap);
    let mut out: Vec<u8> = Vec::new();
    loop {
        match source.read(addr + out.len(), window) {
            Ok(bytes) => {
                let found_nul = layout.nul_terminated && contains_nul(&bytes, layout.encoding);
                out.extend_from_slice(&bytes);
                if found_nul || out.len() >= cap {
                    out.truncate(cap);
                    return Ok(out);
                }
                window = (window * 2).min(cap - out.len());
            }
            Err(e) => {
                if out.is_empty() {
                    return Err(e);
                }
                return Ok(out);
            }
        }
    }
}

fn contains_nul(bytes: &[u8], encoding: TextEncoding) -> bool {
    match encoding {
        TextEncoding::Utf8 => bytes.contains(&0),
        TextEncoding::Utf16Le => bytes.chunks_exact(2).any(|pair| pair == [0, 0]),
    }
}

/// Decode a raw buffer according to a [`TextLayout`].
pub fn decode_text(raw: &[u8], layout: &TextLayout) -> Result<String> {
    let bytes = if layout.nul_terminated {
        match layout.encoding {
            TextEncoding::Utf8 => raw.iter().position(|b| *b == 0).map_or(raw, |i| &raw[..i]),
            TextEncoding::Utf16Le => raw
                .chunks_exact(2)
                .position(|pair| pair == [0, 0])
                .map_or_else(
                    || &raw[..raw.len() - raw.len() % 2],
                    |units| &raw[..units * 2],
                ),
        }
    } else {
        &raw[..raw.len() - raw.len() % 2]
    };
    match layout.encoding {
        TextEncoding::Utf8 => Ok(String::from_utf8_lossy(bytes).into_owned()),
        TextEncoding::Utf16Le => {
            let units: Vec<u16> = bytes
                .chunks_exact(2)
                .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
                .collect();
            Ok(String::from_utf16_lossy(&units))
        }
    }
}
