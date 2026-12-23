//! Seed-data loader for [`GameData`].
//!
//! The static dataset shipped with the binary lives in `seeds/*.json` next to
//! `Cargo.toml`.  `GameData::load_from_dir` reads that directory and validates
//! the result; the same checks are used by the unit tests in this module.
//!
//! Layout produced by `data-pipeline/convert.py`:
//!
//! ```text
//! seeds/
//!   bases.json       Vec<BaseDef>       (+ provenance columns ignored by serde)
//!   mods.json        Vec<ModDef>        (tiers strongest -> weakest)
//!   currencies.json  Vec<CurrencyDef>
//!   locales.json     Vec<(StatId, Vec<(lang, name)>)>
//! ```
//!
//! Unknown (`_`-prefixed) columns are ignored by serde, so the seeds can carry
//! provenance (drop level, implicit ids, source dump patch) without changing
//! the public models in `lib.rs`.

use std::fmt;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;

use crate::GameData;

/// Errors produced while loading or validating the seed data.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// A seed file could not be read from disk.
    #[error("cannot read seed file {path}: {source}")]
    Io { path: PathBuf, source: std::io::Error },

    /// A seed file exists but is not valid JSON / does not match the schema.
    #[error("invalid seed file {path}: {source}")]
    Json { path: PathBuf, source: serde_json::Error },

    /// The data parsed, but violates an invariant the crate relies on.
    #[error("seed data failed validation: {problems:?}")]
    Validation { problems: Vec<String> },
}

impl LoadError {
    /// True when validation (not I/O or parsing) rejected the dataset.
    pub fn is_validation(&self) -> bool {
        matches!(self, LoadError::Validation { .. })
    }
}

/// Where the seed directory is expected to live, relative to a project root.
pub const SEEDS_SUBDIR: &str = "seeds";

/// File names inside the seeds directory.
pub const BASES_FILE: &str = "bases.json";
pub const MODS_FILE: &str = "mods.json";
pub const CURRENCIES_FILE: &str = "currencies.json";
pub const LOCALES_FILE: &str = "locales.json";

impl GameData {
    /// Load and validate the seed data from `dir/seeds/*.json`.
    ///
    /// Pass the crate root (or any directory containing a `seeds/` folder).
    /// Use [`load_from_seeds_dir`] if you already have the `seeds` path.
    pub fn load_from_dir<P: AsRef<Path>>(dir: P) -> Result<Self, LoadError> {
        Self::load_from_seeds_dir(dir.as_ref().join(SEEDS_SUBDIR))
    }

    /// Load and validate from an explicit `seeds` directory.
    pub fn load_from_seeds_dir<P: AsRef<Path>>(seeds: P) -> Result<Self, LoadError> {
        let dir = seeds.as_ref();
        let data = GameData {
            bases: read_json(&dir.join(BASES_FILE))?,
            mods: read_json(&dir.join(MODS_FILE))?,
            currencies: read_json(&dir.join(CURRENCIES_FILE))?,
            locales: read_json(&dir.join(LOCALES_FILE)).unwrap_or_default(),
        };
        data.validate()?;
        Ok(data)
    }

    /// Seed directory relative to this crate's manifest (works in `cargo test`).
    pub fn seeds_dir_crate_relative() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join(SEEDS_SUBDIR)
    }

    /// Load the seeds shipped in this crate (convenience for other crates).
    pub fn load_crate_seeds() -> Result<Self, LoadError> {
        Self::load_from_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
    }

    /// Check the invariants other crates rely on; returns every problem found.
    pub fn validate(&self) -> Result<(), LoadError> {
        let problems = self.validation_problems();
        if problems.is_empty() {
            Ok(())
        } else {
            Err(LoadError::Validation { problems })
        }
    }

    /// All validation problems (empty when valid).  Never panics.
    pub fn validation_problems(&self) -> Vec<String> {
        let mut problems = Vec::new();

        // --- bases -------------------------------------------------------
        if self.bases.is_empty() {
            problems.push("no bases in seed data".into());
        }
        let mut seen_base = std::collections::HashSet::new();
        for b in &self.bases {
            if b.id.trim().is_empty() {
                problems.push("base with empty id".into());
            }
            if !seen_base.insert(b.id.as_str()) {
                problems.push(format!("duplicate base id '{}'", b.id));
            }
            if let Some((lo, hi)) = b.ilvl_range {
                if lo > hi {
                    problems.push(format!(
                        "base '{}' has inverted ilvl_range {}..{}",
                        b.id, lo, hi
                    ));
                }
            }
        }

        // --- mods --------------------------------------------------------
        if self.mods.is_empty() {
            problems.push("no mods in seed data".into());
        }
        let mut seen_stat = std::collections::HashSet::new();
        for m in &self.mods {
            if m.stat.trim().is_empty() {
                problems.push("mod with empty stat id".into());
            }
            if !seen_stat.insert(m.stat.as_str()) {
                problems.push(format!("duplicate mod stat id '{}'", m.stat));
            }
            if m.tiers.is_empty() {
                problems.push(format!("mod '{}' has no tiers", m.stat));
                continue;
            }
            let mut last_tier = 0u8;
            for t in &m.tiers {
                if t.min > t.max {
                    problems.push(format!(
                        "mod '{}' tier {} has min {} > max {}",
                        m.stat, t.tier, t.min, t.max
                    ));
                }
                if t.weight < 0.0 || !t.weight.is_finite() {
                    problems.push(format!(
                        "mod '{}' tier {} has invalid weight {}",
                        m.stat, t.tier, t.weight
                    ));
                }
                if !(t.min.is_finite() && t.max.is_finite()) {
                    problems.push(format!(
                        "mod '{}' tier {} has non-finite range",
                        m.stat, t.tier
                    ));
                }
                // Tier numbers strictly decrease down the list (tier 1 = strongest).
                if t.tier <= last_tier && last_tier != 0 {
                    problems.push(format!(
                        "mod '{}' tier numbers not strictly increasing: {}",
                        m.stat, t.tier
                    ));
                }
                last_tier = t.tier;
            }
            if m.tiers.first().map(|t| t.tier) != Some(1) {
                problems.push(format!("mod '{}' tiers do not start at 1", m.stat));
            }
        }

        // --- currencies --------------------------------------------------
        if self.currencies.is_empty() {
            problems.push("no currencies in seed data".into());
        }
        let mut seen_currency = std::collections::HashSet::new();
        for c in &self.currencies {
            if c.id.trim().is_empty() {
                problems.push("currency with empty id".into());
            }
            if !seen_currency.insert(c.id.as_str()) {
                problems.push(format!("duplicate currency id '{}'", c.id));
            }
            if let Some(v) = c.chaos_equivalent {
                if !(v.is_finite() && v >= 0.0) {
                    problems.push(format!(
                        "currency '{}' has invalid chaos_equivalent {}",
                        c.id, v
                    ));
                }
            }
        }

        // --- locales (optional) ------------------------------------------
        let mut seen_stat = std::collections::HashSet::new();
        for (stat, names) in &self.locales {
            if !seen_stat.insert(stat.as_str()) {
                problems.push(format!("duplicate locale entry for stat '{}'", stat));
            }
            if names.is_empty() {
                problems.push(format!("locale entry '{}' has no languages", stat));
            }
        }

        problems
    }

    /// Human-readable one-line summary (used by tests / a future `exilium inspect`).
    pub fn summary(&self) -> String {
        format!(
            "{} bases, {} mods ({} tiers), {} currencies, {} locale entries",
            self.bases.len(),
            self.mods.len(),
            self.mods.iter().map(|m| m.tiers.len()).sum::<usize>(),
            self.currencies.len(),
            self.locales.len()
        )
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Result<T, LoadError> {
    let text = std::fs::read_to_string(path).map_err(|e| LoadError::Io {
        path: path.to_path_buf(),
        source: e,
    })?;
    serde_json::from_str(&text).map_err(|e| LoadError::Json {
        path: path.to_path_buf(),
        source: e,
    })
}

impl fmt::Display for GameData {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "GameData({})", self.summary())
    }
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ModDomain;

    fn seeds() -> GameData {
        GameData::load_from_dir(Path::new(env!("CARGO_MANIFEST_DIR")))
            .expect("shipped seeds must load")
    }

    #[test]
    fn loader_parses_shipped_seeds() {
        let data = seeds();
        // Floors from the P1 acceptance criteria; the shipped set is larger.
        assert!(data.bases.len() >= 15, "base count {}", data.bases.len());
        assert!(data.mods.len() >= 25, "mod count {}", data.mods.len());
        assert!(data.currencies.len() >= 15, "currency count {}", data.currencies.len());
        assert!(!data.locales.is_empty());
        // Every base has a name/category, every mod at least two tiers.
        assert!(data.bases.iter().all(|b| !b.name.is_empty() && !b.category.is_empty()));
        assert!(data.mods.iter().all(|m| m.tiers.len() >= 2));
        data.validate().expect("shipped seeds must validate");
    }

    #[test]
    fn seeds_dir_constant_matches_layout() {
        let dir = GameData::seeds_dir_crate_relative();
        assert!(dir.ends_with("seeds"), "unexpected seeds dir {:?}", dir);
        for f in [BASES_FILE, MODS_FILE, CURRENCIES_FILE] {
            assert!(dir.join(f).is_file(), "missing seed file {}", f);
        }
    }

    #[test]
    fn every_mod_tier_min_lte_max() {
        let data = seeds();
        let mut checked = 0usize;
        for m in &data.mods {
            for t in &m.tiers {
                assert!(t.min <= t.max, "{} tier {} range {}..{}", m.stat, t.tier, t.min, t.max);
                checked += 1;
            }
        }
        assert!(checked > 200, "expected a meaningful number of tiers, got {checked}");
    }

    #[test]
    fn mod_tiers_are_numbered_strongest_first() {
        for m in seeds().mods {
            let nums: Vec<u8> = m.tiers.iter().map(|t| t.tier).collect();
            assert_eq!(nums.first(), Some(&1), "{} must start at tier 1", m.stat);
            let sorted = nums.windows(2).all(|w| w[0] < w[1]);
            assert!(sorted, "{} tiers not strictly increasing: {nums:?}", m.stat);
        }
    }

    #[test]
    fn every_base_id_is_unique() {
        let data = seeds();
        let mut seen = std::collections::HashSet::new();
        for b in &data.bases {
            assert!(seen.insert(b.id.clone()), "duplicate base id {}", b.id);
            assert!(seen.insert(b.name.clone()), "duplicate base name {}", b.name);
        }
    }

    #[test]
    fn real_poe2_bases_are_present() {
        let data = seeds();
        for name in ["Ornate Belt", "Siege Crossbow", "Warlord Cuirass", "Sekhema Sandals"] {
            assert!(
                data.bases.iter().any(|b| b.name == name),
                "expected real PoE2 base {name}"
            );
        }
    }

    #[test]
    fn real_poe2_currencies_are_present() {
        let data = seeds();
        for id in [
            "orb_of_transmutation",
            "orb_of_alchemy",
            "exalted_orb",
            "chaos_orb",
            "divine_orb",
            "regal_orb",
            "armourers_scrap",
            "blacksmiths_whetstone",
            "arcanists_etcher",
            "artificers_orb",
            "mirror_of_kalandra",
        ] {
            assert!(
                data.currencies.iter().any(|c| c.id == id),
                "expected real PoE2 currency {id}"
            );
        }
    }

    #[test]
    fn core_mods_have_plausible_ranges() {
        let data = seeds();
        let life = data.find_mod("base_maximum_life").expect("life mod");
        assert_eq!(life.domain, ModDomain::Prefix);
        assert_eq!(life.tiers.len(), 10);
        assert_eq!(life.tiers.first().unwrap().min, 160.0);
        assert_eq!(life.tiers.last().unwrap().max, 19.0);

        let res = data.find_mod("base_resist_all_elements_%").expect("all-res mod");
        assert_eq!(res.tiers.first().unwrap().min, 17.0);
    }

    #[test]
    fn validation_catches_bad_tier_and_duplicate_ids() {
        let mut data = seeds();
        data.mods[0].tiers[0].min = 9999.0;
        data.mods[0].tiers[0].max = 1.0;
        data.bases.push(data.bases[0].clone());
        let problems = data.validation_problems();
        assert!(problems.iter().any(|p| p.contains("min")), "min>max detected: {problems:?}");
        assert!(
            problems.iter().any(|p| p.contains("duplicate base id")),
            "duplicate detected: {problems:?}"
        );
        assert!(data.validate().unwrap_err().is_validation());
    }

    #[test]
    fn missing_file_is_an_io_error() {
        let err = GameData::load_from_dir("/definitely/not/a/real/dir").unwrap_err();
        assert!(matches!(err, LoadError::Io { .. }), "got {err:?}");
    }

    #[test]
    fn summary_is_human_readable() {
        let data = seeds();
        let s = data.summary();
        assert!(s.contains("bases") && s.contains("currencies"), "{s}");
    }
}
