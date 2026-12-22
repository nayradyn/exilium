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
}
