//! Application shell: window state machine, hotkey dispatch and the
//! `eframe::App` implementation that ties the windows to the facade backends.
//!
//! Everything here is plain logic except [`eframe::App::update`], so the state
//! machine is unit-testable headlessly with the `Null*Backend`s.

use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::actions::UiAction;
#[cfg(feature = "crafting")]
use crate::crafting::CraftingTab;
use crate::facade::{CraftBackend, GameBackend, TradeBackend};
use crate::hotkeys::{HotkeyAction, HotkeyCombo};
use crate::overlay::{native_options, OverlayWindowFlags};
use crate::price_check::PriceCheckWindow;
use crate::settings::{SettingsModel, SettingsWindow, ThemePref};
use crate::design::{self, Tokens};
use crate::shell::{self, ShellState, StatusSpec, TitleSpec};
use crate::views_price::{self, PriceViewState};
use crate::chrome::StatusKind;
use crate::trade_worker::{TradeEvent, TradeWorker};
use crate::watchlist::{WatchlistModel, WatchlistWindow};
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
    /// Watchlist + price alerts.
    Watchlist,
}

impl WindowState {
    pub fn is_visible(self) -> bool {
        self != WindowState::Hidden
    }
}

/// Callback used to persist the watchlist when it changes.
pub type WatchlistPersist = Box<dyn Fn(&WatchlistModel) + Send>;

/// The overlay application.
pub struct ExchangeApp {
    pub state: WindowState,
    /// Where to return to when leaving Settings.
    pub back_to: WindowState,
    pub settings: SettingsModel,
    pub settings_window: SettingsWindow,
    pub price: PriceCheckWindow,
    pub widgets: WidgetsOverlay,
    pub watchlist: WatchlistModel,
    pub watchlist_window: WatchlistWindow,
    #[cfg(feature = "crafting")]
    pub crafting: Option<CraftingTab>,
    pub trade: Arc<dyn TradeBackend>,
    pub craft: Box<dyn CraftBackend>,
    pub game: Box<dyn GameBackend>,
    /// Background trade worker (searches, watch polls, history).
    pub worker: TradeWorker,
    /// Last error surfaced by a hotkey action (e.g. hideout travel unavailable).
    pub last_error: Option<String>,
    /// Alert raised by the most recent watch poll (for a status line/notifier).
    pub last_alert: Option<String>,
    hotkey_tx: Sender<HotkeyAction>,
    hotkey_rx: Receiver<HotkeyAction>,
    applied_flags: OverlayWindowFlags,
    viewport_visible: bool,
    theme_applied: Option<ThemePref>,
    /// Design tokens applied to every frame (§4 of docs/UI_REWORK.md).
    tokens: Tokens,
    /// Redesign shell state (rail selection, divider) + price view state.
    shell: ShellState,
    price_view: PriceViewState,
    watch_poll_due: Instant,
    persist_watchlist: Option<WatchlistPersist>,
}

impl ExchangeApp {
    /// Wire the app to its backends. Registers the hotkey callback on the
    /// game backend; hotkeys are queued and drained on the next `update` /
    /// [`ExchangeApp::drain_hotkeys`] call. Trade searches run on the worker
    /// thread owned by the app.
    pub fn new(
        trade: Arc<dyn TradeBackend>,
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
        let worker = TradeWorker::spawn(Arc::clone(&trade));
        Self {
            state: WindowState::Hidden,
            back_to: WindowState::Hidden,
            settings,
            settings_window: SettingsWindow::new(),
            price: PriceCheckWindow::new(),
            widgets: WidgetsOverlay::new(),
            watchlist: WatchlistModel::new(),
            watchlist_window: WatchlistWindow::new(),
            #[cfg(feature = "crafting")]
            crafting: None,
            trade,
            craft,
            game,
            worker,
            last_error: None,
            last_alert: None,
            hotkey_tx: tx,
            hotkey_rx: rx,
            applied_flags: flags,
            viewport_visible: true,
            theme_applied: None,
            tokens: Tokens::dark(),
            shell: ShellState::default(),
            price_view: PriceViewState::new(),
            watch_poll_due: Instant::now() + Duration::from_secs(5),
            persist_watchlist: None,
        }
    }

    /// Load a persisted watchlist (`watchlist.json`).
    pub fn with_watchlist(mut self, watchlist: WatchlistModel) -> Self {
        self.watchlist = watchlist;
        self.watch_poll_due = Instant::now() + Duration::from_secs(5);
        self
    }

    /// Install a persistence callback, invoked whenever the watchlist changes.
    pub fn with_watchlist_persist(mut self, persist: WatchlistPersist) -> Self {
        self.persist_watchlist = Some(persist);
        self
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

    /// Apply every finished background trade job.
    pub fn poll_worker(&mut self) {
        while let Some(event) = self.worker.try_next() {
            match event {
                TradeEvent::Search { seq, result } => {
                    let _ = self.price.model.apply_search(seq, result);
                }
                TradeEvent::WatchSearch { watch_id, result } => {
                    if let Ok(listings) = result {
                        let now = utc_hhmm(unix_now());
                        if let Some(alert) = self.watchlist.apply_results(&watch_id, &listings, now) {
                            self.last_alert = Some(format!(
                                "{} {} ({})",
                                alert.label, alert.price, alert.currency
                            ));
                        }
                    }
                }
                TradeEvent::History { result } => {
                    let _ = self.price.model.apply_history(result);
                }
            }
        }
    }

    /// Queue due watchlist polls on the worker.
    pub fn poll_watchlist(&mut self) {
        if self.watchlist.items.is_empty() || Instant::now() < self.watch_poll_due {
            return;
        }
        let interval = Duration::from_secs(self.watchlist.interval_secs.max(30));
        self.watch_poll_due = Instant::now() + interval;
        let queries: Vec<(String, exilium_data::TradeQuery)> = self
            .watchlist
            .enabled_items()
            .map(|w| (w.id.clone(), w.query.clone()))
            .collect();
        for (id, query) in queries {
            self.worker.watch_search(id, query);
        }
    }

    /// Persist the watchlist if it changed since the last save.
    pub fn save_watchlist_if_dirty(&mut self) {
        if !self.watchlist.dirty {
            return;
        }
        if let Some(persist) = &self.persist_watchlist {
            persist(&self.watchlist);
            self.watchlist.mark_saved();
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
                self.price.model.set_item(item, &prefs);
                if let Some((seq, query)) = self.price.model.begin_search() {
                    self.worker.search(seq, query);
                }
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
                    if let Some((seq, query)) = self.price.model.begin_search() {
                        self.worker.search(seq, query);
                    }
                }
                UiAction::ShowWatchlist => {
                    if self.state != WindowState::Watchlist {
                        self.back_to = self.state;
                        self.set_state(WindowState::Watchlist);
                    }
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
            let dark = self.settings.theme != ThemePref::Light;
            self.tokens = if dark { Tokens::dark() } else { Tokens::light() };
            design::apply(ctx, &self.tokens, dark);
            self.theme_applied = Some(self.settings.theme);
        }

        let mut actions: Vec<UiAction> = Vec::new();
        match self.state {
            WindowState::Hidden => {}
            WindowState::PriceCheck | WindowState::Sticky => {
                let t = self.tokens;
                let header = self.price.model.header.clone();
                let title = header.as_ref().map(|h| h.name.clone()).unwrap_or_else(|| "Exilium".to_owned());
                let subtitle = header.as_ref().map(|h| h.summary());
                let name_color = header.as_ref().map(|h| crate::price_check::rarity_color(h.rarity)).unwrap_or(t.text);
                let status = if let Some(err) = &self.price.model.error { err.clone() } else { self.price.model.status.clone() };
                let kind = if self.price.model.error.is_some() { StatusKind::Error } else if self.price.model.busy { StatusKind::Info } else { StatusKind::Success };
                let actions_spec: &[(&'static str, crate::icons::Icon, &'static str, bool)] = &[
                    ("refresh", crate::icons::Icon::Refresh, "Refresh", false),
                    ("pin", crate::icons::Icon::Pin, "Pin", self.state == WindowState::Sticky),
                ];
                egui::CentralPanel::default().frame(egui::Frame::NONE).show(ctx, |ui| {
                    let t2 = t;
                    let shell = &mut self.shell;
                    let pv = &mut self.price_view;
                    let item = self.price.model.item.as_ref();
                    let listings = &self.price.model.listings;
                    let error = self.price.model.error.clone();
                    let shell_actions = shell::render_shell(
                        ui, &t2, shell,
                        TitleSpec { title: &title, name_color, subtitle: subtitle.as_deref(), actions: actions_spec },
                        StatusSpec { message: &status, kind, shortcuts: &["ctrl+d price", "ctrl+k commands", "esc close"] },
                        |ui, _layout| {
                            let a = views_price::draw_price(ui, &t2, pv, item, listings, error.as_deref());
                            if let Some(a) = a { actions.push(a); }
                        },
                    );
                    actions.extend(shell_actions);
                });
            }
            WindowState::Settings => actions.extend(self.settings_window.draw(ctx, &mut self.settings)),
            WindowState::Watchlist => {
                let prefs = self.settings.prefs();
                let item = self.price.model.item.clone();
                actions.extend(self.watchlist_window.draw(
                    ctx,
                    &mut self.watchlist,
                    item.as_ref(),
                    &prefs,
                ));
            }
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
        self.poll_worker();
        self.poll_watchlist();

        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) && self.settings.pending_rebind.is_none() {
            self.toggle_settings_back_or_hide();
        }

        self.draw(ctx);
        self.save_watchlist_if_dirty();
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
        "Exilium",
        options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}

/// Convenience: default combo for a hotkey (used by docs/tests).
pub fn default_combo(text: &str) -> Option<HotkeyCombo> {
    HotkeyCombo::parse(text)
}

fn unix_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// `HH:MM` in UTC — a dependency-free timestamp label for poll results.
fn utc_hhmm(epoch_secs: u64) -> String {
    let secs_in_day = epoch_secs % 86_400;
    format!(
        "{:02}:{:02} UTC",
        secs_in_day / 3600,
        (secs_in_day % 3600) / 60
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{NullCraftBackend, NullGameBackend, NullTradeBackend};
    use crate::test_support;

    fn app() -> (ExchangeApp, NullGameBackend, NullTradeBackend) {
        let trade = NullTradeBackend::with_listings(vec![
            crate::facade::ListingView::new(
                "a",
                10.0,
                "chaos",
                "alice",
                crate::facade::ListingStatus::Online,
            ),
            crate::facade::ListingView::new(
                "b",
                5.0,
                "chaos",
                "bob",
                crate::facade::ListingStatus::Online,
            ),
        ]);
        let game = NullGameBackend::new();
        let craft = NullCraftBackend::with_methods(vec!["Exalted Orb".to_owned()]);
        let app = ExchangeApp::new(
            Arc::new(trade.clone()),
            Box::new(craft),
            Box::new(game.clone()),
            SettingsModel::default(),
        );
        (app, game, trade)
    }

    /// Spin until `cond` holds (the trade worker answers off-thread).
    fn wait_until(mut cond: impl FnMut() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while std::time::Instant::now() < deadline {
            if cond() {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        panic!("condition not met within 5s");
    }

    #[test]
    fn async_price_check_searches_off_thread_and_sorts() {
        let (mut app, game, trade) = app();
        game.set_hovered_item(Some(test_support::rare_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        assert_eq!(app.state, WindowState::PriceCheck);
        assert!(app.price.model.busy, "search is in flight");
        wait_until(|| trade.search_calls() == 1);
        // Results are applied when the app polls the worker, as in `update()`.
        wait_until(|| {
            app.poll_worker();
            !app.price.model.busy
        });
        assert_eq!(app.price.model.item.as_ref().unwrap().base, "ornate_belt");
        assert_eq!(app.price.model.query.as_ref().unwrap().rarity, Some(exilium_data::Rarity::Rare));
        assert_eq!(app.price.model.listings.len(), 2);
        assert_eq!(app.price.model.listings[0].seller, "bob", "cheapest first");
    }

    #[test]
    fn stale_results_cannot_overwrite_newer_ones() {
        let (mut app, game, _trade) = app();
        game.set_hovered_item(Some(test_support::rare_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        wait_until(|| {
            app.poll_worker();
            !app.price.model.busy
        });
        let stale_seq = app.price.model.search_seq;
        let _ = app.price.model.begin_search(); // newer request in flight
        let _ = app.price.model.apply_search(
            stale_seq,
            Ok(vec![crate::facade::ListingView::new(
                "old",
                1.0,
                "chaos",
                "ghost",
                crate::facade::ListingStatus::Online,
            )]),
        );
        assert_ne!(app.price.model.listings.first().map(|l| l.seller.as_str()), Some("ghost"));
    }

    #[test]
    fn clipboard_fallback_when_nothing_hovered() {
        let (mut app, game, trade) = app();
        game.set_clipboard_item(Some(test_support::magic_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        wait_until(|| trade.search_calls() == 1);
        assert_eq!(app.state, WindowState::PriceCheck);
        assert_eq!(app.price.model.item.unwrap().rarity, exilium_data::Rarity::Magic);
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

    #[test]
    fn utc_label_formats_epoch_seconds() {
        assert_eq!(utc_hhmm(0), "00:00 UTC");
        assert_eq!(utc_hhmm(3_661), "01:01 UTC");
        assert_eq!(utc_hhmm(86_399), "23:59 UTC");
    }

    #[test]
    fn watchlist_window_opens_and_polls_on_the_worker() {
        let (mut app, game, trade) = app();
        game.set_hovered_item(Some(test_support::rare_item()));
        app.handle_hotkey(HotkeyAction::PriceCheck);
        wait_until(|| {
            app.poll_worker();
            !app.price.model.busy
        });

        app.apply_actions(vec![UiAction::ShowWatchlist]);
        assert_eq!(app.state, WindowState::Watchlist);

        let prefs = app.settings.prefs();
        let item = app.price.model.item.clone().expect("item from price check");
        app.watchlist.add_from_item(&item, &prefs, Some(20.0));
        app.watchlist.dirty = false;

        app.watch_poll_due = std::time::Instant::now();
        let before = trade.search_calls();
        app.poll_watchlist();
        wait_until(|| trade.search_calls() > before);
        wait_until(|| {
            app.poll_worker();
            app.watchlist.items[0].last_cheapest.is_some()
        });
        assert_eq!(app.watchlist.items[0].last_cheapest, Some(5.0));
        assert!(app.last_alert.is_some(), "first result under the ceiling alerts");
    }

    #[test]
    fn watchlist_persistence_runs_once_per_change() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let hits = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&hits);
        let (mut app, _game, _trade) = app();
        app = app.with_watchlist_persist(Box::new(move |model| {
            assert_eq!(model.items.len(), 1);
            counter.fetch_add(1, Ordering::SeqCst);
        }));
        let prefs = app.settings.prefs();
        app.watchlist
            .add_from_item(&test_support::rare_item(), &prefs, None);
        app.save_watchlist_if_dirty();
        assert_eq!(hits.load(Ordering::SeqCst), 1);
        assert!(!app.watchlist.dirty);
        app.save_watchlist_if_dirty();
        assert_eq!(hits.load(Ordering::SeqCst), 1, "clean model is not re-saved");
    }
}
