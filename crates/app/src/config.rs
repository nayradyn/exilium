//! App configuration persisted as JSON (`config.json`).
//!
//! Location: `$X2_CONFIG_DIR` if set, else the platform convention
//! (`%APPDATA%/exiled-exchange-rs` on Windows, `$XDG_CONFIG_HOME` or
//! `~/.config/exiled-exchange-rs` elsewhere).

use std::fs;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use x2_ui::settings::SettingsModel;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    /// UI settings (hotkeys, league, price currency, theme, simulator defaults).
    pub ui: SettingsModel,
    /// Show the Crafting tab for Magic/Rare items (only effective when the
    /// binary is built with the `crafting` feature).
    pub crafting_enabled: bool,
    /// Optional: open the crafting tab automatically after a price check.
    pub craft_auto_open: bool,
    /// Path to a memory-reader offset table (F2); empty = clipboard fallback.
    pub offset_table: String,
    /// How many trade listings to fetch per search (cheapest first).
    pub trade_top_listings: usize,
    /// Optional chaos-equivalent rates for price conversion (None = unknown).
    pub chaos_per_exalted: Option<f64>,
    pub chaos_per_divine: Option<f64>,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            ui: SettingsModel::default(),
            crafting_enabled: true,
            craft_auto_open: false,
            offset_table: String::new(),
            trade_top_listings: 20,
            chaos_per_exalted: None,
            chaos_per_divine: None,
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("config io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("config json error: {0}")]
    Json(#[from] serde_json::Error),
}

impl AppConfig {
    /// Directory holding `config.json`.
    pub fn config_dir() -> PathBuf {
        if let Ok(dir) = std::env::var("X2_CONFIG_DIR") {
            if !dir.is_empty() {
                return PathBuf::from(dir);
            }
        }
        #[cfg(windows)]
        {
            if let Ok(appdata) = std::env::var("APPDATA") {
                return PathBuf::from(appdata).join("exiled-exchange-rs");
            }
        }
        if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("exiled-exchange-rs");
            }
        }
        let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_owned());
        PathBuf::from(home)
            .join(".config")
            .join("exiled-exchange-rs")
    }

    pub fn config_path() -> PathBuf {
        Self::config_dir().join("config.json")
    }

    /// Load from the default location; a missing file yields defaults, an
    /// unreadable/invalid file is an error the caller may choose to ignore.
    pub fn load() -> Result<Self, ConfigError> {
        Self::load_from(&Self::config_path())
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        match fs::read_to_string(path) {
            Ok(text) => Ok(serde_json::from_str(&text)?),
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(err) => Err(err.into()),
        }
    }

    pub fn save(&self) -> Result<(), ConfigError> {
        self.save_to(&Self::config_path())
    }

    pub fn save_to(&self, path: &Path) -> Result<(), ConfigError> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let json = serde_json::to_string_pretty(self)?;
        fs::write(path, json)?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_defaults() {
        let dir = std::env::temp_dir().join(format!("x2-config-test-{}", std::process::id()));
        let path = dir.join("config.json");
        let mut cfg = AppConfig::default();
        cfg.ui.league = "Affliction".into();
        cfg.crafting_enabled = false;
        cfg.save_to(&path).unwrap();

        let back = AppConfig::load_from(&path).unwrap();
        assert_eq!(back.ui.league, "Affliction");
        assert!(!back.crafting_enabled);
        assert_eq!(back.ui.simulate_trials, 1_000);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn missing_file_is_default() {
        let cfg = AppConfig::load_from(Path::new("/nonexistent/x2/config.json")).unwrap();
        assert!(cfg.crafting_enabled);
    }

    #[test]
    fn partial_json_uses_defaults() {
        let cfg: AppConfig = serde_json::from_str(r#"{"crafting_enabled": false}"#).unwrap();
        assert!(!cfg.crafting_enabled);
        assert_eq!(cfg.ui.league, "Standard");
    }
}
