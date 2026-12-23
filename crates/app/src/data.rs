//! Locating and loading the bundled game-data seeds.
//!
//! Order of resolution:
//! 1. `$EXILIUM_SEEDS_DIR` (explicit override);
//! 2. `<exe dir>/seeds` (deployed layout: seeds next to the binary);
//! 3. `crates/data/seeds` relative to the crate at compile time (dev layout).

use std::path::PathBuf;
use std::sync::Arc;

use exilium_data::GameData;

pub fn seeds_dir() -> Result<PathBuf, String> {
    if let Ok(dir) = std::env::var("EXILIUM_SEEDS_DIR") {
        if !dir.is_empty() {
            return Ok(PathBuf::from(dir));
        }
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let candidate = dir.join("seeds");
            if candidate.join("bases.json").is_file() {
                return Ok(candidate);
            }
        }
    }
    let dev = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("data")
        .join("seeds");
    if dev.join("bases.json").is_file() {
        return Ok(dev);
    }
    Err("game-data seeds not found: set EXILIUM_SEEDS_DIR or place a `seeds/` folder next to the binary".into())
}

/// Load and validate the bundled `GameData`.
pub fn load() -> Result<Arc<GameData>, String> {
    let dir = seeds_dir()?;
    let data = GameData::load_from_seeds_dir(&dir).map_err(|e| format!("failed to load seeds from {}: {e}", dir.display()))?;
    data.validate().map_err(|e| format!("seed validation failed: {e}"))?;
    Ok(Arc::new(data))
}
