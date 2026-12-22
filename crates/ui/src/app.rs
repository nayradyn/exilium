//! Application shell: window state machine, hotkey dispatch and the
//! `eframe::App` implementation that ties the windows to the facade backends.
//!
//! Everything here is plain logic except [`eframe::App::update`], so the state
//! machine is unit-testable headlessly with the `Null*Backend`s.

use std::sync::mpsc::{self, Receiver, Sender};

use crate::actions::UiAction;
#[cfg(feature = "crafting")]
use crate::crafting::CraftingTab;
use crate::facade::{CraftBackend, GameBackend, TradeBackend};
use crate::hotkeys::{HotkeyAction, HotkeyCombo};
use crate::overlay::{native_options, OverlayWindowFlags};
use crate::price_check::PriceCheckWindow;
use crate::settings::{SettingsModel, SettingsWindow, ThemePref};
use crate::widgets::WidgetsOverlay;

/// Which overlay panel is currently shown. `Hidden` parks the whole overlay
/// (the viewport is made invisible; the hotkey channel keeps listening).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WindowState {
    Hidden,
    PriceCheck,
    /// Price check pinned above the game (Ctrl+Alt+D semantics).
    Sticky,
    Settings,
    /// Crafting tab for the highlighted item (only with feature `crafting`).
    Crafting,
}

impl WindowState {
    pub fn is_visible(self) -> bool {
        self != WindowState::Hidden
    }
}

/// The overlay application.
pub struct ExchangeApp {
    pub state: WindowState,
    /// Where to return to when leaving Settings.
    pub back_to: WindowState,
    pub settings: SettingsModel,
    pub settings_window: SettingsWindow,
    pub price: PriceCheckWindow,
    pub widgets: WidgetsOverlay,
    #[cfg(feature = "crafting")]
    pub crafting: Option<CraftingTab>,
    pub trade: Box<dyn TradeBackend>,
    pub craft: Box<dyn CraftBackend>,
    pub game: Box<dyn GameBackend>,
    /// Last error surfaced by a hotkey action (e.g. hideout travel unavailable).
    pub last_error: Option<String>,
    hotkey_tx: Sender<HotkeyAction>,
    hotkey_rx: Receiver<HotkeyAction>,
    applied_flags: OverlayWindowFlags,
    viewport_visible: bool,
    theme_applied: Option<ThemePref>,
}

impl ExchangeApp {
    /// Wire the app to its backends. Registers the hotkey callback on the
    /// game backend; hotkeys are queued and drained on the next `update` /
    /// [`ExchangeApp::drain_hotkeys`] call.
    pub fn new(
        trade: Box<dyn TradeBackend>,
        craft: Box<dyn CraftBackend>,
        game: Box<dyn GameBackend>,
        settings: SettingsModel,
    ) -> Self {
        let (tx, rx) = mpsc::channel();
        // `Sender` is `Send` but not `Sync`; the Mutex makes the callback
        // required `Send + Sync` without changing the queue semantics.
        let cb_tx = std::sync::Mutex::new(tx.clone());
        game.on_hotkey(Box::new(move |action| {
            // Never block in a global hook callback; unbounded queue only.
            if let Ok(tx) = cb_tx.lock() {
                let _ = tx.send(action);
            }
        }));
        let flags = OverlayWindowFlags::for_state(WindowState::Hidden);
        Self {
            state: WindowState::Hidden,
            back_to: WindowState::Hidden,
            settings,
            settings_window: SettingsWindow::new(),
            price: PriceCheckWindow::new(),
            widgets: WidgetsOverlay::new(),
            #[cfg(feature = "crafting")]
            crafting: None,
            trade,
            craft,
            game,
            last_error: None,
            hotkey_tx: tx,
            hotkey_rx: rx,
            applied_flags: flags,
            viewport_visible: true,
            theme_applied: None,
        }
    }

    /// A sender other library code can clone to inject hotkeys without going
    /// through the game hook.
    pub fn hotkey_sender(&self) -> Sender<HotkeyAction> {
        self.hotkey_tx.clone()
    }

    /// Apply every queued hotkey action.
    pub fn drain_hotkeys(&mut self) {
        while let Ok(action) = self.hotkey_rx.try_recv() {
            self.handle_hotkey(action);
        }
    }

    /// Handle one hotkey action.
    pub fn handle_hotkey(&mut self, action: HotkeyAction) {
        self.last_error = None;
        match action {
            HotkeyAction::PriceCheck => self.open_price_check(false),
            HotkeyAction::StickyPriceCheck => self.open_price_check(true),
            HotkeyAction::OpenSettings => self.toggle_settings(),
            HotkeyAction::ToggleWidgets => {
                self.widgets.toggle();
            }
            HotkeyAction::WikiLookup => {
                // Make sure a wiki link for the current item is available.
                if self.price.model.wiki_url.is_none() {
                    if let Some(item) = self.game.hovered_item() {
                        let prefs = self.settings.prefs();
                        self.price.model.set_item(item, &prefs);
                    }
                }
                match &self.price.model.wiki_url {
                    Some(url) => {
                        self.price
                            .model
                            .set_status(format!("Wiki: {url}"));
                        if self.state == WindowState::Hidden {
                            self.set_state(WindowState::PriceCheck);
                        }
                    }
                    None => self
                        .price
                        .model
                        .set_status("Wiki lookup: no item hovered"),
                }
            }
            HotkeyAction::Hideout => {
                if let Err(err) = self.game.travel_to_hideout() {
                    self.last_error = Some(err.to_string());
                }
            }
        }
    }

    /// Read the hovered item (memory first, clipboard fallback), run the
    /// trade search and show the price-check window.
    fn open_price_check(&mut self, sticky: bool) {
        let item = self.game.hovered_item().or_else(|| self.game.clipboard_item());
        let prefs = self.settings.prefs();
        match item {
            Some(item) => {
                let _ = self.price.model.check_item(&item, &prefs, self.trade.as_ref());
                // A crafting tab belongs to the previous item; drop it.
                #[cfg(feature = "crafting")]
                {
                    self.crafting = None;
                }
            }
            None => {
                self.price.model.error = None;
                self.price
                    .model
                    .set_status("No item hovered — hover an item in game (or copy one) and try again.");
            }
        }
        self.set_state(if sticky { WindowState::Sticky } else { WindowState::PriceCheck });
    }

    /// Open the crafting tab for the item currently shown in the price check.
    fn open_crafting(&mut self) {
        #[cfg(feature = "crafting")]
        {
            let Some(item) = self.price.model.item.clone() else {
                return;
            };
            if !crate::crafting::is_eligible(&item) {
                return;
            }
            self.crafting = Some(
                CraftingTab::from_prefill(&item, self.craft.as_ref()).with_sim_defaults(
                    self.settings.simulate_trials,
                    self.settings.simulate_seed,
                ),
            );
            self.set_state(WindowState::Crafting);
        }
        #[cfg(not(feature = "crafting"))]
        {
            self.price
                .model
                .set_status("Crafting module is not compiled in (rebuild with --features crafting).");
        }
    }

    fn toggle_settings(&mut self) {
        if self.state == WindowState::Settings {
            let back = self.back_to;
            self.state = if back == WindowState::Settings { WindowState::Hidden } else { back };
        } else {
            self.back_to = self.state;
            self.state = WindowState::Settings;
        }
    }

    fn toggle_sticky(&mut self) {
        match self.state {
            WindowState::Sticky => self.set_state(WindowState::PriceCheck),
            WindowState::PriceCheck => self.set_state(WindowState::Sticky),
            _ => {}
        }
    }

    /// Switch windows and keep the model's sticky mirror in sync.
    pub fn set_state(&mut self, state: WindowState) {
        self.state = state;
        self.price.model.set_sticky(state == WindowState::Sticky);
    }

    /// Apply navigation intents raised by the windows.
    pub fn apply_actions(&mut self, actions: Vec<UiAction>) {
        for action in actions {
            match action {
                UiAction::Close => self.set_state(WindowState::Hidden),
                UiAction::ShowPriceCheck => {
                    let sticky = self.price.model.sticky;
                    self.set_state(if sticky { WindowState::Sticky } else { WindowState::PriceCheck });
                }
                UiAction::ShowCrafting => self.open_crafting(),
                UiAction::ShowSettings => self.toggle_settings(),
                UiAction::ToggleSticky => self.toggle_sticky(),
                UiAction::Refresh => {
                    let _ = self.price.model.refresh(self.trade.as_ref());
                }
            }
        }
    }

    /// Resolve in-window key presses (the focused-window fallback when the
    /// global hook is unavailable) against the configured hotkey table.
    pub fn fallback_hotkeys(&mut self, ctx: &egui::Context) {
        if self.settings.pending_rebind.is_some() {
            return; // the settings table is capturing this key
        }
        let mut events: Vec<(String, bool, bool, bool)> = Vec::new();
        ctx.input(|input| {
            for event in &input.events {
                if let egui::Event::Key {
                    key,
                    pressed: true,
                    modifiers,
                    ..
                } = event
                {
                    events.push((
                        key.name().to_owned(),
                        modifiers.ctrl || modifiers.command,
                        modifiers.alt,
                        modifiers.shift,
                    ));
                }
            }
        });
        for (key, ctrl, alt, shift) in events {
            if let Some(action) = self.settings.action_for_event(&key, ctrl, alt, shift) {
                self.handle_hotkey(action);
            }
        }
    }

    /// Send viewport commands when the window flags or visibility change.
    fn sync_viewport(&mut self, ctx: &egui::Context) {
        let flags = OverlayWindowFlags::for_state(self.state);
        if flags != self.applied_flags {
            for cmd in self.applied_flags.transition_commands(flags) {
                ctx.send_viewport_cmd(cmd);
            }
            self.applied_flags = flags;
        }
        let visible = self.state.is_visible() || self.widgets.visible;
        if visible != self.viewport_visible {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(visible));
            self.viewport_visible = visible;
        }
    }

    /// Draw the active window(s) and apply the intents they return.
    fn draw(&mut self, ctx: &egui::Context) {
        if self.theme_applied != Some(self.settings.theme) {
            self.settings.theme.apply(ctx);
            self.theme_applied = Some(self.settings.theme);
        }

        let mut actions: Vec<UiAction> = Vec::new();
        match self.state {
            WindowState::Hidden => {}
            WindowState::PriceCheck | WindowState::Sticky => {
                let sticky = self.state == WindowState::Sticky;
                actions.extend(self.price.draw(ctx, &self.settings, sticky));
            }
            WindowState::Settings => actions.extend(self.settings_window.draw(ctx, &mut self.settings)),
            WindowState::Crafting => {
                #[cfg(feature = "crafting")]
                if let Some(tab) = self.crafting.as_mut() {
                    actions.extend(tab.draw(ctx, self.craft.as_ref()));
                }
            }
        }
        if self.widgets.visible {
            actions.extend(self.widgets.draw(ctx, self.price.model.wiki_url.as_deref()));
        }
        self.apply_actions(actions);
    }
}

impl eframe::App for ExchangeApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.drain_hotkeys();
        self.fallback_hotkeys(ctx);

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.settings.pending_rebind.is_none() {
            self.toggle_settings_back_or_hide();
        }

        self.draw(ctx);
        self.sync_viewport(ctx);
    }
}

impl ExchangeApp {
    fn toggle_settings_back_or_hide(&mut self) {
        if self.state == WindowState::Settings {
            self.toggle_settings();
        } else {
            self.set_state(WindowState::Hidden);
        }
    }
}

/// Launch the overlay natively. Blocks until the window closes.
pub fn run_native(app: ExchangeApp) -> eframe::Result {
    let options = native_options(OverlayWindowFlags::for_state(app.state));
    eframe::run_native(
        "Exiled Exchange RS",
        options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}

/// Convenience: default combo for a hotkey (used by docs/tests).
pub fn default_combo(text: &str) -> Option<HotkeyCombo> {
    HotkeyCombo::parse(text)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{NullCraftBackend, NullGameBackend, NullTradeBackend};
    use crate::test_support;

    fn app() -> (ExchangeApp, NullGameBackend, NullTradeBackend) {
        let trade = NullTradeBackend::new();
        let game = NullGameBackend::new();
        let craft = NullCraftBackend::with_methods(vec!["Exalted Orb".to_owned()]);
        let app = ExchangeApp::new(
            Box::new(trade.clone()),
            Box::new(craft),
            Box::new(game.clone()),
            SettingsModel::default(),
        );
        (app, game, trade)
    }

    #[test]
    fn hotkey_price_check_reads_hovered_item_and_searches() {
        let (mut app, game, trade) = app();
        game.set_hovered_item(Some(test_support::rare_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        assert_eq!(app.state, WindowState::PriceCheck);
        assert_eq!(trade.search_calls(), 1);
        assert!(app.price.model.item.is_some());
        assert!(app.price.model.query.is_some());
    }

    #[test]
    fn clipboard_fallback_when_nothing_hovered() {
        let (mut app, game, trade) = app();
        game.set_clipboard_item(Some(test_support::magic_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        assert_eq!(app.state, WindowState::PriceCheck);
        assert_eq!(trade.search_calls(), 1);
        assert_eq!(app.price.model.item.unwrap().rarity, x2_data::Rarity::Magic);
    }

    #[test]
    fn sticky_variant_pins_and_mirrors_flag() {
        let (mut app, game, _trade) = app();
        game.set_hovered_item(Some(test_support::rare_item()));
        app.handle_hotkey(HotkeyAction::StickyPriceCheck);
        assert_eq!(app.state, WindowState::Sticky);
        assert!(app.price.model.sticky);
        app.apply_actions(vec![UiAction::ToggleSticky]);
        assert_eq!(app.state, WindowState::PriceCheck);
        assert!(!app.price.model.sticky);
    }

    #[test]
    fn close_action_hides_and_settings_round_trips() {
        let (mut app, _game, _trade) = app();
        app.set_state(WindowState::PriceCheck);
        app.handle_hotkey(HotkeyAction::OpenSettings);
        assert_eq!(app.state, WindowState::Settings);
        app.handle_hotkey(HotkeyAction::OpenSettings);
        assert_eq!(app.state, WindowState::PriceCheck);
        app.apply_actions(vec![UiAction::Close]);
        assert_eq!(app.state, WindowState::Hidden);
    }

    #[test]
    fn widgets_hotkey_toggles_overlay() {
        let (mut app, _game, _trade) = app();
        assert!(!app.widgets.visible);
        app.handle_hotkey(HotkeyAction::ToggleWidgets);
        assert!(app.widgets.visible);
        app.handle_hotkey(HotkeyAction::ToggleWidgets);
        assert!(!app.widgets.visible);
    }

    #[test]
    fn registered_callback_feeds_the_hotkey_channel() {
        let (mut app, game, _trade) = app();
        assert_eq!(game.callback_count(), 1);
        game.set_hovered_item(Some(test_support::rare_item()));
        game.trigger_hotkey(HotkeyAction::PriceCheck);
        app.drain_hotkeys();
        assert_eq!(app.state, WindowState::PriceCheck);
    }

    #[test]
    fn hideout_hotkey_surfaces_backend_error() {
        let (mut app, game, _trade) = app();
        app.handle_hotkey(HotkeyAction::Hideout);
        assert_eq!(game.hideout_calls(), 1);
        assert!(app.last_error.is_some());
    }

    #[test]
    fn crafting_action_requires_item_and_feature() {
        let (mut app, _game, _trade) = app();
        app.set_state(WindowState::PriceCheck);
        app.apply_actions(vec![UiAction::ShowCrafting]);
        assert_eq!(app.state, WindowState::PriceCheck, "no item -> no crafting tab");

        app.price
            .model
            .set_item(test_support::rare_item(), &app.settings.prefs());
        app.apply_actions(vec![UiAction::ShowCrafting]);

        #[cfg(feature = "crafting")]
        {
            assert_eq!(app.state, WindowState::Crafting);
            assert!(app.crafting.is_some());
        }
        #[cfg(not(feature = "crafting"))]
        {
            assert_eq!(app.state, WindowState::PriceCheck);
            assert!(app.price.model.status.contains("not compiled in"));
        }
    }

    #[test]
    fn default_combos_parse() {
        assert!(default_combo("Ctrl+D").is_some());
        assert!(default_combo("Shift+Space").is_some());
        assert!(default_combo("F5").is_some());
    }
}
