//! Global hotkey registry (F1/F8).
//!
//! [`HotkeyRegistry`] maps canonical key combos to callback/action ids. It is
//! pure data + logic, so dedupe, rebinding and JSON config round-trips are fully
//! unit-testable without any OS hook. The listening backend is pluggable:
//! [`StubBackend`] (default, always fails with `Unsupported`) or the `rdev`
//! backend behind the `rdev-hotkeys` cargo feature.
//!
//! Config JSON (`config.json` fragment):
//! ```json
//! {
//!   "version": 1,
//!   "bindings": [
//!     { "combo": "ctrl+d", "action": "price_check" },
//!     { "combo": "ctrl+alt+d", "action": "sticky_price_check" }
//!   ]
//! }
//! ```

use std::collections::BTreeMap;
use std::fmt;
use std::path::Path;
use std::str::FromStr;
use std::sync::mpsc::Sender;

use serde::{Deserialize, Serialize};

use crate::error::{GameError, Result};

/// Callback / action identifier, e.g. `"price_check"`.
pub type ActionId = String;

pub const ACTION_PRICE_CHECK: &str = "price_check";
pub const ACTION_STICKY_PRICE_CHECK: &str = "sticky_price_check";
pub const ACTION_WIKI_LOOKUP: &str = "wiki_lookup";
pub const ACTION_WIDGET_OVERLAY: &str = "widget_overlay";
pub const ACTION_HIDEOUT: &str = "hideout";
pub const ACTION_CHAT_ITEM_LINK: &str = "chat_item_link";

/// EE2 parity defaults (PROJECT.md F1/F8): Ctrl+D price check, Ctrl+Alt+D sticky
/// overlay, Alt+W wiki lookup, Shift+Space widget overlay, F5 hideout.
pub const DEFAULT_BINDINGS: &[(&str, &str)] = &[
    ("Ctrl+D", ACTION_PRICE_CHECK),
    ("Ctrl+Alt+D", ACTION_STICKY_PRICE_CHECK),
    ("Alt+W", ACTION_WIKI_LOOKUP),
    ("Shift+Space", ACTION_WIDGET_OVERLAY),
    ("F5", ACTION_HIDEOUT),
];

#[derive(Debug, thiserror::Error)]
pub enum HotkeyError {
    #[error("invalid hotkey combo `{0}`")]
    InvalidCombo(String),
    #[error("hotkey {combo} is already bound to `{action}`")]
    DuplicateBinding { combo: KeyCombo, action: ActionId },
    #[error("hotkey {0} is not bound")]
    UnknownBinding(KeyCombo),
    #[error("hotkey config error: {0}")]
    Config(String),
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),
    #[error("json error: {0}")]
    Json(#[from] serde_json::Error),
}

/// A non-modifier key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Key {
    /// Lowercase ASCII letter or digit.
    Char(char),
    /// Function key F1–F12.
    Function(u8),
    Space,
    Enter,
    Tab,
    Escape,
    Backspace,
    Delete,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    CapsLock,
}

impl Key {
    /// Parse a single key token (already lowercased) e.g. `"d"`, `"f5"`, `"space"`.
    pub fn parse(token: &str) -> Option<Key> {
        let t = token.trim().to_ascii_lowercase();
        if t.is_empty() {
            return None;
        }
        let chars: Vec<char> = t.chars().collect();
        if chars.len() == 1 {
            let c = chars[0];
            if c.is_ascii_alphanumeric() {
                return Some(Key::Char(c));
            }
        }
        if let Some(num) = t.strip_prefix('f') {
            if let Ok(n) = num.parse::<u8>() {
                if (1..=12).contains(&n) {
                    return Some(Key::Function(n));
                }
            }
        }
        Some(match t.as_str() {
            "space" | "spacebar" => Key::Space,
            "enter" | "return" => Key::Enter,
            "tab" => Key::Tab,
            "escape" | "esc" => Key::Escape,
            "backspace" => Key::Backspace,
            "delete" | "del" => Key::Delete,
            "up" | "uparrow" => Key::Up,
            "down" | "downarrow" => Key::Down,
            "left" | "leftarrow" => Key::Left,
            "right" | "rightarrow" => Key::Right,
            "home" => Key::Home,
            "end" => Key::End,
            "pageup" | "pgup" => Key::PageUp,
            "pagedown" | "pgdn" => Key::PageDown,
            "insert" | "ins" => Key::Insert,
            "capslock" | "caps" => Key::CapsLock,
            _ => return None,
        })
    }

    /// Canonical token used in config strings.
    pub fn canonical(&self) -> String {
        match self {
            Key::Char(c) => c.to_string(),
            Key::Function(n) => format!("f{n}"),
            Key::Space => "space".into(),
            Key::Enter => "enter".into(),
            Key::Tab => "tab".into(),
            Key::Escape => "escape".into(),
            Key::Backspace => "backspace".into(),
            Key::Delete => "delete".into(),
            Key::Up => "up".into(),
            Key::Down => "down".into(),
            Key::Left => "left".into(),
            Key::Right => "right".into(),
            Key::Home => "home".into(),
            Key::End => "end".into(),
            Key::PageUp => "pageup".into(),
            Key::PageDown => "pagedown".into(),
            Key::Insert => "insert".into(),
            Key::CapsLock => "capslock".into(),
        }
    }
}

/// A key combination: zero or more modifiers plus one key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct KeyCombo {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: Key,
}

impl KeyCombo {
    pub fn new(ctrl: bool, alt: bool, shift: bool, meta: bool, key: Key) -> Self {
        Self {
            ctrl,
            alt,
            shift,
            meta,
            key,
        }
    }
}

impl FromStr for KeyCombo {
    type Err = HotkeyError;

    /// Accepts `Ctrl+D`, `Ctrl+Alt+D`, `Alt+W`, `Shift+Space`, `F5`, and synonyms
    /// (`Control`, `Option`, `Super`, `Win`, `Cmd`); order/case insensitive.
    fn from_str(s: &str) -> std::result::Result<Self, Self::Err> {
        let parts: Vec<&str> = s
            .split('+')
            .map(|p| p.trim())
            .filter(|p| !p.is_empty())
            .collect();
        if parts.is_empty() {
            return Err(HotkeyError::InvalidCombo(s.to_string()));
        }
        let mut ctrl = false;
        let mut alt = false;
        let mut shift = false;
        let mut meta = false;
        let mut key: Option<Key> = None;
        for (i, part) in parts.iter().enumerate() {
            let lower = part.to_ascii_lowercase();
            if i == parts.len() - 1 {
                key = Key::parse(&lower);
                if key.is_none() {
                    return Err(HotkeyError::InvalidCombo(s.to_string()));
                }
            } else {
                match lower.as_str() {
                    "ctrl" | "control" => ctrl = true,
                    "alt" | "option" | "opt" => alt = true,
                    "shift" => shift = true,
                    "meta" | "super" | "win" | "cmd" => meta = true,
                    _ => return Err(HotkeyError::InvalidCombo(s.to_string())),
                }
            }
        }
        let key = key.ok_or_else(|| HotkeyError::InvalidCombo(s.to_string()))?;
        Ok(Self {
            ctrl,
            alt,
            shift,
            meta,
            key,
        })
    }
}

impl fmt::Display for KeyCombo {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut parts: Vec<&str> = Vec::new();
        if self.ctrl {
            parts.push("ctrl");
        }
        if self.alt {
            parts.push("alt");
        }
        if self.shift {
            parts.push("shift");
        }
        if self.meta {
            parts.push("meta");
        }
        let key = self.key.canonical();
        parts.push(&key);
        write!(f, "{}", parts.join("+"))
    }
}

impl Serialize for KeyCombo {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for KeyCombo {
    fn deserialize<D: serde::Deserializer<'de>>(
        deserializer: D,
    ) -> std::result::Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        KeyCombo::from_str(&s).map_err(serde::de::Error::custom)
    }
}

/// Key combo → action id mapping with dedupe and rebinding.
#[derive(Debug, Clone, Default)]
pub struct HotkeyRegistry {
    bindings: BTreeMap<KeyCombo, ActionId>,
}

impl HotkeyRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// Registry pre-filled with the EE2 default hotkeys (F1/F8).
    pub fn with_defaults() -> Self {
        Self {
            bindings: DEFAULT_BINDINGS
                .iter()
                .map(|(combo, action)| {
                    let parsed = KeyCombo::from_str(combo)
                        .expect("DEFAULT_BINDINGS combos are valid by construction");
                    (parsed, action.to_string())
                })
                .collect(),
        }
    }

    /// Build a registry from `(combo string, action id)` pairs, rejecting
    /// invalid combos and duplicate combos.
    pub fn from_bindings(pairs: &[(&str, &str)]) -> std::result::Result<Self, HotkeyError> {
        let mut reg = Self::new();
        for (combo, action) in pairs {
            let parsed = KeyCombo::from_str(combo)?;
            reg.bind(parsed, *action)?;
        }
        Ok(reg)
    }

    /// Bind `combo` → `action`. Fails if the combo is already bound (use
    /// [`HotkeyRegistry::rebind`] to move an existing binding).
    pub fn bind(
        &mut self,
        combo: KeyCombo,
        action: impl Into<ActionId>,
    ) -> std::result::Result<(), HotkeyError> {
        let action = action.into();
        if let Some(existing) = self.bindings.get(&combo) {
            return Err(HotkeyError::DuplicateBinding {
                combo,
                action: existing.clone(),
            });
        }
        self.bindings.insert(combo, action);
        Ok(())
    }

    /// Bind or overwrite (used by settings UI).
    pub fn bind_or_replace(&mut self, combo: KeyCombo, action: impl Into<ActionId>) {
        self.bindings.insert(combo, action.into());
    }

    /// Move the binding on `old` to `new`, returning the moved action id.
    /// Fails (atomically, leaving the registry untouched) if `old` is unbound
    /// or `new` is already taken by a different combo.
    pub fn rebind(
        &mut self,
        old: &KeyCombo,
        new: KeyCombo,
    ) -> std::result::Result<ActionId, HotkeyError> {
        if old == &new {
            return self
                .bindings
                .get(old)
                .cloned()
                .ok_or_else(|| HotkeyError::UnknownBinding(*old));
        }
        let action = self
            .bindings
            .get(old)
            .cloned()
            .ok_or_else(|| HotkeyError::UnknownBinding(*old))?;
        if let Some(existing) = self.bindings.get(&new) {
            return Err(HotkeyError::DuplicateBinding {
                combo: new,
                action: existing.clone(),
            });
        }
        self.bindings.remove(old);
        self.bindings.insert(new, action.clone());
        Ok(action)
    }

    pub fn unbind(&mut self, combo: &KeyCombo) -> Option<ActionId> {
        self.bindings.remove(combo)
    }

    pub fn action_for(&self, combo: &KeyCombo) -> Option<&str> {
        self.bindings.get(combo).map(String::as_str)
    }

    /// Look up the action for an incoming key press (what the backend calls).
    pub fn dispatch(&self, combo: &KeyCombo) -> Option<ActionId> {
        self.action_for(combo).map(ToOwned::to_owned)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&KeyCombo, &ActionId)> {
        self.bindings.iter()
    }

    pub fn len(&self) -> usize {
        self.bindings.len()
    }

    pub fn is_empty(&self) -> bool {
        self.bindings.is_empty()
    }

    pub fn to_config(&self) -> HotkeyConfig {
        HotkeyConfig {
            version: HotkeyConfig::CURRENT_VERSION,
            bindings: self
                .bindings
                .iter()
                .map(|(combo, action)| HotkeyConfigEntry {
                    combo: *combo,
                    action: action.clone(),
                })
                .collect(),
        }
    }

    pub fn from_config(config: HotkeyConfig) -> std::result::Result<Self, HotkeyError> {
        if config.version != HotkeyConfig::CURRENT_VERSION {
            return Err(HotkeyError::Config(format!(
                "unsupported hotkey config version {} (expected {})",
                config.version,
                HotkeyConfig::CURRENT_VERSION
            )));
        }
        let mut reg = Self::new();
        for entry in config.bindings {
            reg.bind(entry.combo, entry.action)?;
        }
        Ok(reg)
    }

    /// Persist the registry as JSON (parent dirs must exist).
    pub fn save(&self, path: impl AsRef<Path>) -> std::result::Result<(), HotkeyError> {
        let json = serde_json::to_string_pretty(&self.to_config())?;
        std::fs::write(path, json)?;
        Ok(())
    }

    /// Load a registry from a JSON config file.
    pub fn load(path: impl AsRef<Path>) -> std::result::Result<Self, HotkeyError> {
        let text = std::fs::read_to_string(path)?;
        let config: HotkeyConfig = serde_json::from_str(&text)?;
        Self::from_config(config)
    }
}

/// Serializable JSON shape of a registry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfig {
    pub version: u32,
    #[serde(default)]
    pub bindings: Vec<HotkeyConfigEntry>,
}

impl HotkeyConfig {
    pub const CURRENT_VERSION: u32 = 1;
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HotkeyConfigEntry {
    pub combo: KeyCombo,
    pub action: ActionId,
}

// ---------------------------------------------------------------------------
// Listening backends
// ---------------------------------------------------------------------------

/// Pluggable global-hotkey listening backend.
///
/// `start` moves a snapshot of the registry into the backend and delivers
/// triggered [`ActionId`]s on `sink`. `stop` is best-effort (the `rdev` listener
/// thread cannot be joined reliably; it observes a stop flag instead).
pub trait HotkeyBackend: Send {
    fn start(&mut self, registry: HotkeyRegistry, sink: Sender<ActionId>) -> Result<()>;
    fn stop(&mut self);
    fn is_supported(&self) -> bool {
        true
    }
}

/// Placeholder backend used when no OS hook backend is compiled in.
#[derive(Debug, Default)]
pub struct StubBackend;

impl HotkeyBackend for StubBackend {
    fn start(&mut self, _registry: HotkeyRegistry, _sink: Sender<ActionId>) -> Result<()> {
        Err(GameError::Unsupported(
            "global hotkeys backend unavailable: rebuild with `--features rdev-hotkeys` \
             (requires the optional `rdev` crate) or use in-app shortcuts"
                .into(),
        ))
    }

    fn stop(&mut self) {}

    fn is_supported(&self) -> bool {
        false
    }
}

/// Backend for the current build: `rdev` when the feature is enabled on a
/// supported OS, otherwise [`StubBackend`].
pub fn default_backend() -> Box<dyn HotkeyBackend> {
    #[cfg(all(
        feature = "rdev-hotkeys",
        any(target_os = "linux", target_os = "windows", target_os = "macos")
    ))]
    {
        Box::new(rdev_backend::RdevBackend::default())
    }
    #[cfg(not(all(
        feature = "rdev-hotkeys",
        any(target_os = "linux", target_os = "windows", target_os = "macos")
    )))]
    {
        Box::new(StubBackend)
    }
}

#[cfg(all(
    feature = "rdev-hotkeys",
    any(target_os = "linux", target_os = "windows", target_os = "macos")
))]
mod rdev_backend {
    use super::*;

    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::thread;

    use rdev::{Event, EventType, Key as RKey};

    #[derive(Debug, Default)]
    struct ModState {
        ctrl: bool,
        alt: bool,
        shift: bool,
        meta: bool,
    }

    /// Global listener built on `rdev::listen`. One worker thread holds the
    /// hook; events are matched against the registry snapshot and dispatched as
    /// action ids through `sink`.
    #[derive(Default)]
    pub struct RdevBackend {
        stop: Arc<AtomicBool>,
        started: bool,
    }

    /// Start the global hotkey listener on a background thread.
    ///
    /// NOTE: `rdev::listen` blocks forever and cannot be cancelled, so `stop`
    /// only flips a flag that suppresses future dispatches (thread exits when
    /// the process exits). Good enough for a single long-lived app listener.
    impl HotkeyBackend for RdevBackend {
        fn start(&mut self, registry: HotkeyRegistry, sink: Sender<ActionId>) -> Result<()> {
            if self.started {
                return Ok(());
            }
            self.started = true;
            let stop = self.stop.clone();
            let mods = Arc::new(Mutex::new(ModState::default()));
            // Keys currently held down, used to drop auto-repeat keypresses.
            let down: Arc<Mutex<Vec<RKey>>> = Arc::new(Mutex::new(Vec::new()));

            thread::Builder::new()
                .name("exilium-hotkeys".into())
                .spawn(move || {
                    let _ = rdev::listen(move |event: Event| {
                        if stop.load(Ordering::Relaxed) {
                            return;
                        }
                        handle_event(event, &registry, &sink, &mods, &down);
                    });
                })
                .map_err(GameError::Io)?;
            Ok(())
        }

        fn stop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
            self.started = false;
        }
    }

    fn handle_event(
        event: Event,
        registry: &HotkeyRegistry,
        sink: &Sender<ActionId>,
        mods: &Arc<Mutex<ModState>>,
        down: &Arc<Mutex<Vec<RKey>>>,
    ) {
        match event.event_type {
            EventType::KeyPress(k) => {
                match k {
                    RKey::ControlLeft | RKey::ControlRight => {
                        mods.lock().unwrap().ctrl = true;
                        return;
                    }
                    RKey::Alt | RKey::AltGr => {
                        mods.lock().unwrap().alt = true;
                        return;
                    }
                    RKey::ShiftLeft | RKey::ShiftRight => {
                        mods.lock().unwrap().shift = true;
                        return;
                    }
                    RKey::MetaLeft | RKey::MetaRight => {
                        mods.lock().unwrap().meta = true;
                        return;
                    }
                    _ => {}
                }
                {
                    let mut held = down.lock().unwrap();
                    if held.iter().any(|held_key| *held_key == k) {
                        return; // auto-repeat
                    }
                    held.push(k);
                }
                if let Some(key) = map_key(k) {
                    let state = mods.lock().unwrap();
                    let combo = KeyCombo {
                        ctrl: state.ctrl,
                        alt: state.alt,
                        shift: state.shift,
                        meta: state.meta,
                        key,
                    };
                    drop(state);
                    if let Some(action) = registry.dispatch(&combo) {
                        let _ = sink.send(action);
                    }
                }
            }
            EventType::KeyRelease(k) => {
                match k {
                    RKey::ControlLeft | RKey::ControlRight => mods.lock().unwrap().ctrl = false,
                    RKey::Alt | RKey::AltGr => mods.lock().unwrap().alt = false,
                    RKey::ShiftLeft | RKey::ShiftRight => mods.lock().unwrap().shift = false,
                    RKey::MetaLeft | RKey::MetaRight => mods.lock().unwrap().meta = false,
                    _ => {}
                }
                let mut held = down.lock().unwrap();
                if let Some(pos) = held.iter().position(|held_key| *held_key == k) {
                    held.remove(pos);
                }
            }
            _ => {}
        }
    }

    fn map_key(k: RKey) -> Option<Key> {
        use rdev::Key as K;
        Some(match k {
            K::KeyA => Key::Char('a'),
            K::KeyB => Key::Char('b'),
            K::KeyC => Key::Char('c'),
            K::KeyD => Key::Char('d'),
            K::KeyE => Key::Char('e'),
            K::KeyF => Key::Char('f'),
            K::KeyG => Key::Char('g'),
            K::KeyH => Key::Char('h'),
            K::KeyI => Key::Char('i'),
            K::KeyJ => Key::Char('j'),
            K::KeyK => Key::Char('k'),
            K::KeyL => Key::Char('l'),
            K::KeyM => Key::Char('m'),
            K::KeyN => Key::Char('n'),
            K::KeyO => Key::Char('o'),
            K::KeyP => Key::Char('p'),
            K::KeyQ => Key::Char('q'),
            K::KeyR => Key::Char('r'),
            K::KeyS => Key::Char('s'),
            K::KeyT => Key::Char('t'),
            K::KeyU => Key::Char('u'),
            K::KeyV => Key::Char('v'),
            K::KeyW => Key::Char('w'),
            K::KeyX => Key::Char('x'),
            K::KeyY => Key::Char('y'),
            K::KeyZ => Key::Char('z'),
            K::Num0 => Key::Char('0'),
            K::Num1 => Key::Char('1'),
            K::Num2 => Key::Char('2'),
            K::Num3 => Key::Char('3'),
            K::Num4 => Key::Char('4'),
            K::Num5 => Key::Char('5'),
            K::Num6 => Key::Char('6'),
            K::Num7 => Key::Char('7'),
            K::Num8 => Key::Char('8'),
            K::Num9 => Key::Char('9'),
            K::F1 => Key::Function(1),
            K::F2 => Key::Function(2),
            K::F3 => Key::Function(3),
            K::F4 => Key::Function(4),
            K::F5 => Key::Function(5),
            K::F6 => Key::Function(6),
            K::F7 => Key::Function(7),
            K::F8 => Key::Function(8),
            K::F9 => Key::Function(9),
            K::F10 => Key::Function(10),
            K::F11 => Key::Function(11),
            K::F12 => Key::Function(12),
            K::Space => Key::Space,
            K::Return => Key::Enter,
            K::Tab => Key::Tab,
            K::Escape => Key::Escape,
            K::Backspace => Key::Backspace,
            K::Delete => Key::Delete,
            K::UpArrow => Key::Up,
            K::DownArrow => Key::Down,
            K::LeftArrow => Key::Left,
            K::RightArrow => Key::Right,
            K::Home => Key::Home,
            K::End => Key::End,
            K::PageUp => Key::PageUp,
            K::PageDown => Key::PageDown,
            K::CapsLock => Key::CapsLock,
            _ => return None,
        })
    }
}
