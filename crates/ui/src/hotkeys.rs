//! Hotkey model: actions, key combos and parsing/labelling/rebinding helpers.
//!
//! These are pure data types so they can be unit-tested headlessly and shared
//! between the settings table, the in-window fallback key handler and the
//! `exilium-game` global hotkey registry (which maps its OS-level hotkeys onto
//! [`HotkeyAction`]).

use std::fmt;

use serde::{Deserialize, Serialize};

/// Logical overlay actions. `exilium-game` fires these from its global hotkey hooks;
/// the UI also matches them against focused-window key presses as a fallback.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyAction {
    /// Ctrl+D — price-check the hovered item.
    PriceCheck,
    /// Ctrl+Alt+D — price-check and pin the overlay (sticky mode).
    StickyPriceCheck,
    /// Open the settings window.
    OpenSettings,
    /// Show/hide the quick-action widget bar.
    ToggleWidgets,
    /// Open the wiki page for the hovered item / selected listing.
    WikiLookup,
    /// Travel to hideout (delegated to the game backend; may be unavailable).
    Hideout,
}

impl HotkeyAction {
    /// All actions, in the order the settings table shows them.
    pub const ALL: [HotkeyAction; 6] = [
        HotkeyAction::PriceCheck,
        HotkeyAction::StickyPriceCheck,
        HotkeyAction::OpenSettings,
        HotkeyAction::ToggleWidgets,
        HotkeyAction::WikiLookup,
        HotkeyAction::Hideout,
    ];

    pub fn label(self) -> &'static str {
        match self {
            HotkeyAction::PriceCheck => "Price check",
            HotkeyAction::StickyPriceCheck => "Sticky price check (pin)",
            HotkeyAction::OpenSettings => "Open settings",
            HotkeyAction::ToggleWidgets => "Toggle widget bar",
            HotkeyAction::WikiLookup => "Wiki lookup",
            HotkeyAction::Hideout => "Travel to hideout",
        }
    }
}

/// Normalize a key name so `"d"`, `"D"`, `"space"`, `"SPACE"` compare equal.
pub fn normalize_key(raw: &str) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    match trimmed.to_ascii_lowercase().as_str() {
        "space" | "spacebar" => "Space".to_owned(),
        "comma" => "Comma".to_owned(),
        "period" | "dot" => "Period".to_owned(),
        "minus" => "Minus".to_owned(),
        "equals" | "equal" => "Equals".to_owned(),
        "slash" => "Slash".to_owned(),
        "escape" | "esc" => "Escape".to_owned(),
        "tab" => "Tab".to_owned(),
        "enter" | "return" => "Enter".to_owned(),
        other => {
            let mut chars = other.chars();
            match chars.next() {
                Some(first) => {
                    let rest: String = chars.collect();
                    format!("{}{rest}", first.to_ascii_uppercase())
                }
                None => String::new(),
            }
        }
    }
}

/// A key combination such as `Ctrl+Alt+D`. Modifiers are matched exactly:
/// `Ctrl+Alt+D` does not match a plain `Ctrl+D` press.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct HotkeyCombo {
    #[serde(default)]
    pub ctrl: bool,
    #[serde(default)]
    pub alt: bool,
    #[serde(default)]
    pub shift: bool,
    pub key: String,
}

impl HotkeyCombo {
    /// Plain key without modifiers, e.g. `HotkeyCombo::new("F5")`.
    pub fn new(key: impl Into<String>) -> Self {
        Self {
            ctrl: false,
            alt: false,
            shift: false,
            key: normalize_key(&key.into()),
        }
    }

    pub fn with_ctrl(mut self) -> Self {
        self.ctrl = true;
        self
    }

    pub fn with_alt(mut self) -> Self {
        self.alt = true;
        self
    }

    pub fn with_shift(mut self) -> Self {
        self.shift = true;
        self
    }

    /// Parse `"Ctrl+Alt+D"`, `"Shift+Space"`, `"F5"`, … Returns `None` for a
    /// missing key or more than one non-modifier token.
    pub fn parse(text: &str) -> Option<Self> {
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut key: Option<String> = None;
        for part in text.split('+').map(str::trim).filter(|p| !p.is_empty()) {
            match part.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => ctrl = true,
                "alt" | "option" => alt = true,
                "shift" => shift = true,
                _ => {
                    if key.is_some() {
                        return None;
                    }
                    key = Some(normalize_key(part));
                }
            }
        }
        let key = key?;
        if key.is_empty() {
            return None;
        }
        Some(Self {
            ctrl,
            alt,
            shift,
            key,
        })
    }

    pub fn is_valid(&self) -> bool {
        !self.key.trim().is_empty()
    }

    /// Human-readable label, e.g. `"Ctrl+Alt+D"`.
    pub fn label(&self) -> String {
        let mut parts: Vec<&str> = Vec::with_capacity(4);
        if self.ctrl {
            parts.push("Ctrl");
        }
        if self.alt {
            parts.push("Alt");
        }
        if self.shift {
            parts.push("Shift");
        }
        if !self.key.is_empty() {
            parts.push(&self.key);
        }
        if parts.is_empty() {
            "Unbound".to_owned()
        } else {
            parts.join("+")
        }
    }

    /// Exact modifier + key comparison against a keyboard event.
    pub fn matches(&self, key: &str, ctrl: bool, alt: bool, shift: bool) -> bool {
        self.ctrl == ctrl
            && self.alt == alt
            && self.shift == shift
            && !self.key.is_empty()
            && self.key.eq_ignore_ascii_case(&normalize_key(key))
    }

    /// Build a combo from an egui key event (used for rebinding and for the
    /// focused-window fallback hotkey handler).
    pub fn from_egui(key_name: &str, modifiers: &egui::Modifiers) -> Self {
        Self {
            ctrl: modifiers.ctrl || modifiers.command,
            alt: modifiers.alt,
            shift: modifiers.shift,
            key: normalize_key(key_name),
        }
    }
}

impl fmt::Display for HotkeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.label())
    }
}

/// One row of the hotkey rebinding table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyBinding {
    pub action: HotkeyAction,
    pub combo: HotkeyCombo,
}

impl HotkeyBinding {
    pub fn new(action: HotkeyAction, combo: HotkeyCombo) -> Self {
        Self { action, combo }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_and_label_roundtrip() {
        let combo = HotkeyCombo::parse("Ctrl+Alt+D").unwrap();
        assert!(combo.ctrl && combo.alt && !combo.shift);
        assert_eq!(combo.key, "D");
        assert_eq!(combo.label(), "Ctrl+Alt+D");

        let back = HotkeyCombo::parse(&combo.label()).unwrap();
        assert_eq!(back, combo);
    }

    #[test]
    fn parse_rejects_missing_or_extra_keys() {
        assert!(HotkeyCombo::parse("").is_none());
        assert!(HotkeyCombo::parse("Ctrl+").is_none());
        assert!(HotkeyCombo::parse("Ctrl+").is_none());
        assert!(HotkeyCombo::parse("Ctrl+A+B").is_none());
        assert_eq!(HotkeyCombo::parse("  shift + space ").unwrap(), HotkeyCombo::new("Space").with_shift());
    }

    #[test]
    fn normalize_handles_case_and_named_keys() {
        assert_eq!(normalize_key("d"), "D");
        assert_eq!(normalize_key("SPACE"), "Space");
        assert_eq!(normalize_key("f5"), "F5");
        assert_eq!(normalize_key("  "), "");
        assert_eq!(normalize_key("escape"), "Escape");
    }

    #[test]
    fn matches_requires_exact_modifiers() {
        let combo = HotkeyCombo::parse("Ctrl+D").unwrap();
        assert!(combo.matches("d", true, false, false));
        assert!(!combo.matches("d", true, true, false));
        assert!(!combo.matches("d", false, false, false));
        assert!(!combo.matches("e", true, false, false));

        let sticky = HotkeyCombo::parse("Ctrl+Alt+D").unwrap();
        assert!(sticky.matches("D", true, true, false));
        assert!(!sticky.matches("D", true, false, false));
    }

    #[test]
    fn from_egui_maps_modifiers() {
        let mods = egui::Modifiers::CTRL | egui::Modifiers::ALT;
        let combo = HotkeyCombo::from_egui("D", &mods);
        assert_eq!(combo, HotkeyCombo::parse("Ctrl+Alt+D").unwrap());
        let shift_space = HotkeyCombo::from_egui("Space", &egui::Modifiers::SHIFT);
        assert_eq!(shift_space, HotkeyCombo::new("Space").with_shift());
    }

    #[test]
    fn default_actions_have_distinct_labels() {
        let mut labels: Vec<&str> = HotkeyAction::ALL.iter().map(|a| a.label()).collect();
        labels.sort_unstable();
        labels.dedup();
        assert_eq!(labels.len(), HotkeyAction::ALL.len());
    }
}
