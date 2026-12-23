//! Adapter: `exilium-game` (clipboard reader, parsers, global hotkeys) behind the
//! `exilium-ui` [`GameBackend`] facade.
//!
//! - `hovered_item` reads through the configured [`GameReader`]. Without a
//!   memory reader this is the clipboard reader: it parses whatever item text
//!   is on the system clipboard (copy an item in game with Ctrl+C).
//! - `on_hotkey` stores callbacks; [`PlatformGame::start_hotkey_listener`]
//!   starts the `exilium-game` hotkey backend (rdev when built with
//!   `rdev-hotkeys`, otherwise a stub that reports "unsupported") and forwards
//!   action ids to the registered callbacks on a worker thread.
//! - `travel_to_hideout` is an honest stub: it needs the in-game client
//!   integration that does not exist yet.

use std::process::Command;
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};

use exilium_data::Item;
use exilium_game::hotkey::{default_backend, ActionId, HotkeyRegistry};
use exilium_game::reader::GameReader;
use exilium_ui::facade::{GameBackend, HotkeyCallback, UiError};
use exilium_ui::hotkeys::HotkeyAction;

type CallbackList = Arc<Mutex<Vec<HotkeyCallback>>>;

pub struct PlatformGame {
    reader: Arc<dyn GameReader>,
    callbacks: CallbackList,
}

impl PlatformGame {
    pub fn new(reader: Arc<dyn GameReader>) -> Self {
        Self {
            reader,
            callbacks: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// Clipboard-backed reader (the default on machines without a memory
    /// reader): `hovered_item()` parses the current clipboard contents.
    pub fn clipboard() -> Self {
        let reader = exilium_game::reader::ClipboardReader::new(read_clipboard_text);
        Self::new(Arc::new(reader))
    }

    /// Start the global hotkey listener. Returns `Err` when no hook backend
    /// is available in this build (in-window shortcuts still work).
    pub fn start_hotkey_listener(&self, registry: HotkeyRegistry) -> Result<(), String> {
        let (tx, rx) = channel::<ActionId>();
        let mut backend = default_backend();
        backend
            .start(registry, tx)
            .map_err(|e| format!("global hotkey backend unavailable: {e}"))?;
        let callbacks = Arc::clone(&self.callbacks);
        std::thread::spawn(move || {
            while let Ok(action_id) = rx.recv() {
                let Some(action) = map_action_id(&action_id) else {
                    continue;
                };
                // Dispatch while holding the lock: callbacks are non-blocking by
                // contract (they forward into a channel).
                if let Ok(guard) = callbacks.lock() {
                    for cb in guard.iter() {
                        cb(action);
                    }
                }
            }
        });
        Ok(())
    }
}

impl GameBackend for PlatformGame {
    fn on_hotkey(&self, cb: HotkeyCallback) {
        if let Ok(mut guard) = self.callbacks.lock() {
            guard.push(cb);
        }
    }

    fn hovered_item(&self) -> Option<Item> {
        self.reader.hovered_item().ok().flatten()
    }

    fn clipboard_item(&self) -> Option<Item> {
        // The clipboard reader's `hovered_item` already parses the clipboard;
        // for a memory reader this offers a secondary source if it implements
        // clipboard parsing itself.
        self.reader.hovered_item().ok().flatten()
    }

    fn travel_to_hideout(&self) -> Result<(), UiError> {
        Err(UiError::unavailable(
            "hideout travel needs the in-game client integration (not implemented on this platform)",
        ))
    }
}

fn map_action_id(action_id: &str) -> Option<HotkeyAction> {
    match action_id {
        exilium_game::hotkey::ACTION_PRICE_CHECK => Some(HotkeyAction::PriceCheck),
        exilium_game::hotkey::ACTION_STICKY_PRICE_CHECK => Some(HotkeyAction::StickyPriceCheck),
        exilium_game::hotkey::ACTION_WIKI_LOOKUP => Some(HotkeyAction::WikiLookup),
        exilium_game::hotkey::ACTION_WIDGET_OVERLAY => Some(HotkeyAction::ToggleWidgets),
        exilium_game::hotkey::ACTION_HIDEOUT => Some(HotkeyAction::Hideout),
        _ => None,
    }
}

/// Read text from the system clipboard using the first available CLI tool.
pub fn read_clipboard_text() -> Option<String> {
    #[cfg(target_os = "windows")]
    let candidates: &[(&str, &[&str])] = &[("powershell", &["-NoProfile", "-Command", "Get-Clipboard -Raw"])];
    #[cfg(target_os = "macos")]
    let candidates: &[(&str, &[&str])] = &[("pbpaste", &[])];
    #[cfg(all(unix, not(target_os = "macos")))]
    let candidates: &[(&str, &[&str])] = &[
        ("wl-paste", &["-n"]),
        ("xclip", &["-selection", "clipboard", "-o"]),
        ("xsel", &["-ob"]),
    ];

    for (program, args) in candidates {
        if let Ok(output) = Command::new(program).args(*args).output() {
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout).to_string();
                if !text.trim().is_empty() {
                    return Some(text);
                }
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn action_ids_map_both_ways() {
        assert_eq!(map_action_id(exilium_game::hotkey::ACTION_PRICE_CHECK), Some(HotkeyAction::PriceCheck));
        assert_eq!(map_action_id(exilium_game::hotkey::ACTION_STICKY_PRICE_CHECK), Some(HotkeyAction::StickyPriceCheck));
        assert_eq!(map_action_id("unknown"), None);
    }

    #[test]
    fn clipboard_reader_feeds_hovered_item() {
        let text = include_str!("../../game/tests/fixtures/rare_belt_ctrlc.txt");
        let reader = exilium_game::reader::ClipboardReader::from_text(text);
        let game = PlatformGame::new(Arc::new(reader));
        let item = game.hovered_item().expect("fixture parses");
        assert_eq!(item.rarity, exilium_data::Rarity::Rare);
    }

    #[test]
    fn callbacks_are_stored_and_hideout_is_unavailable() {
        let game = PlatformGame::new(Arc::new(exilium_game::reader::NullReader));
        assert!(game.hovered_item().is_none());
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        game.on_hotkey(Box::new(move |_action| {
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        assert_eq!(game.callbacks.lock().unwrap().len(), 1);
        assert!(matches!(game.travel_to_hideout(), Err(UiError::Unavailable(_))));
        assert_eq!(hits.load(Ordering::SeqCst), 0);
    }
}
