# Memory reader design (F2 — EE2 parity)

PoE2 tooltips are rendered from structures inside the client process. EE2 itself
reads them through a native library (`libgame`); Awakened PoE Trade does the same
with C++ hooks. In Rust we isolate this behind the `reader::GameReader` trait so
the rest of the app never touches platform APIs.

## Current status

- **This headless crate ships the seam, not the implementation.**
  `src/reader/memory.rs` is compiled only on `cfg(windows)` and returns
  `GameError::Unsupported("... documented stub ...")`. The offset table and chain
  arithmetic (`src/reader/offsets.rs`) are platform-independent and fully tested.
  Until the Windows reader lands, the app falls back to `ClipboardReader`
  (player presses `Ctrl+C` on the hovered item) or trade URLs.

## Planned implementation (Windows)

1. **Dependencies** (kept out of the headless build; add under
   `[target.'cfg(windows)'.dependencies]`):
   - `windows` crate — `OpenProcess`, module enumeration
     (`EnumProcessModulesEx` / `GetModuleFileNameExW`).
   - `read-process-memory` — safe-ish wrapper around `ReadProcessMemory`.
2. **Process discovery**: find the PoE2 client process
   (`PathOfExile.exe` / `PathOfExile2.exe` depending on patch), record its PID and
   main-module base address.
3. **Data-driven offsets**: pointer chains live in a JSON file shipped next to the
   binary (or updated over the network like community offset packs):

   ```json
   {
     "game_version": "0.4.0",
     "entries": {
       "hovered_item_tooltip": {
         "module": "PathOfExile2.exe",
         "base_offset": 0x1234560,
         "offsets": [0x8, 0x1C, 0xE0],
         "final_offset": 0x30,
         "note": "client.ui.tooltip_struct -> char buffer"
       }
     }
   }
   ```

   Chain evaluation (implemented and unit-tested in `offsets.rs`):

   ```text
   addr = module_base + base_offset
   for off in offsets: addr = read_pointer(addr) + off
   addr += final_offset
   ```

   A game patch breaks an offset → edit the JSON, not the code (this is exactly how
   EE2/AwakenedPoETrade ship offset tables per version).
4. **Tooltip decode**: `ReadProcessMemory` the tooltip structure, walk to the
   UTF-16 text buffer, decode to `String`, then feed it to
   `parser::parse_tooltip_with_locale` (same parser as the clipboard path).
   Fallback path when decoding fails: copy the whole structure region and let the
   parser classify what it can.
5. **Window presence** (`game_window_present`): `IsWindow` + foreground-window
   check for the recorded PID, refreshed on each hotkey press.

## Safety notes

- Read-only memory access, no injection/writing (ToS note in PROJECT.md §4).
- All `unsafe` stays inside `src/reader/memory.rs`; the trait surface is safe.
- Offsets are *data*, pointers are checked (null / unmapped ranges reported as
  `GameError::Unsupported`, never panics).
- If reverse-engineering a given patch proves fragile, F2 degrades to F3
  (clipboard/tooltip parsing) without losing functionality.
