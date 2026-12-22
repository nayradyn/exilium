//! Settings model + the settings window (hotkey rebinding table, league,
//! price currency, seller status, theme, simulator defaults).
//!
//! All mutation logic lives on [`SettingsModel`] so it is unit-testable
//! without an egui context; [`SettingsWindow::draw`] only renders widgets.

use serde::{Deserialize, Serialize};
use x2_data::SellerStatus;

use crate::actions::UiAction;
use crate::facade::UiError;
use crate::hotkeys::{normalize_key, HotkeyAction, HotkeyBinding, HotkeyCombo};

/// Leagues offered as quick picks; the league is stored as free text too.
pub const LEAGUES: &[&str] = &["Standard", "Hardcore"];

/// Price currencies offered in the settings dropdown.
pub const CURRENCY_OPTIONS: &[&str] = &["chaos", "exalted", "divine"];

/// Seller-presence filters offered in the settings dropdown.
pub const SELLER_STATUS_OPTIONS: [(SellerStatus, &str); 4] = [
    (SellerStatus::Any, "Any"),
    (SellerStatus::Online, "Online"),
    (SellerStatus::OnlineInLeague, "Online in league"),
    (SellerStatus::InstantBuyout, "Instant buyout"),
];

/// Visual theme preference.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ThemePref {
    #[default]
    System,
    Dark,
    Light,
}

impl ThemePref {
    pub const ALL: [ThemePref; 3] = [ThemePref::System, ThemePref::Dark, ThemePref::Light];

    pub fn label(self) -> &'static str {
        match self {
            ThemePref::System => "System",
            ThemePref::Dark => "Dark",
            ThemePref::Light => "Light",
        }
    }

    pub fn to_egui(self) -> egui::ThemePreference {
        match self {
            ThemePref::System => egui::ThemePreference::System,
            ThemePref::Dark => egui::ThemePreference::Dark,
            ThemePref::Light => egui::ThemePreference::Light,
        }
    }

    /// Apply to an egui context (cheap; the app only calls it on change).
    pub fn apply(self, ctx: &egui::Context) {
        ctx.set_theme(self.to_egui());
    }
}

/// Search preferences that the price-check prefill applies on top of
/// `TradeQuery::from_item`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct QueryPrefs {
    pub league: String,
    pub price_currency: String,
    pub seller_status: SellerStatus,
}

/// Persisted UI settings (config.json via serde in the app crate).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct SettingsModel {
    /// Hotkey table rows (one per [`HotkeyAction`]).
    pub bindings: Vec<HotkeyBinding>,
    pub league: String,
    pub price_currency: String,
    pub seller_status: SellerStatus,
    pub theme: ThemePref,
    /// Default trial count for the crafting simulator.
    pub simulate_trials: u32,
    /// Default RNG seed for the crafting simulator (reproducible runs).
    pub simulate_seed: u64,
    /// Action currently waiting for a key press in the rebinding table.
    #[serde(skip)]
    pub pending_rebind: Option<HotkeyAction>,
    /// Last rebind/validation message shown in the settings window.
    #[serde(skip)]
    pub status: String,
}

impl Default for SettingsModel {
    fn default() -> Self {
        Self {
            bindings: default_bindings(),
            league: "Standard".to_owned(),
            price_currency: "chaos".to_owned(),
            seller_status: SellerStatus::Any,
            theme: ThemePref::System,
            simulate_trials: 1_000,
            simulate_seed: 1,
            pending_rebind: None,
            status: String::new(),
        }
    }
}

/// Default hotkey table: Ctrl+D price check, Ctrl+Alt+D sticky price check,
/// Ctrl+O settings, Shift+Space widget bar, Alt+W wiki, F5 hideout.
pub fn default_bindings() -> Vec<HotkeyBinding> {
    let combo = |text: &str| HotkeyCombo::parse(text).expect("default hotkey literal is valid");
    vec![
        HotkeyBinding::new(HotkeyAction::PriceCheck, combo("Ctrl+D")),
        HotkeyBinding::new(HotkeyAction::StickyPriceCheck, combo("Ctrl+Alt+D")),
        HotkeyBinding::new(HotkeyAction::OpenSettings, combo("Ctrl+O")),
        HotkeyBinding::new(HotkeyAction::ToggleWidgets, combo("Shift+Space")),
        HotkeyBinding::new(HotkeyAction::WikiLookup, combo("Alt+W")),
        HotkeyBinding::new(HotkeyAction::Hideout, combo("F5")),
    ]
}

impl SettingsModel {
    /// Search preferences derived from the current settings.
    pub fn prefs(&self) -> QueryPrefs {
        QueryPrefs {
            league: self.league.clone(),
            price_currency: self.price_currency.clone(),
            seller_status: self.seller_status,
        }
    }

    pub fn combo_for(&self, action: HotkeyAction) -> Option<&HotkeyCombo> {
        self.bindings
            .iter()
            .find(|b| b.action == action)
            .map(|b| &b.combo)
    }

    /// Label for the settings table cell (`"Unbound"` when missing).
    pub fn binding_label(&self, action: HotkeyAction) -> String {
        self.combo_for(action)
            .map(HotkeyCombo::label)
            .unwrap_or_else(|| "Unbound".to_owned())
    }

    /// Enter capture mode for `action`: the next key press is bound to it.
    pub fn begin_rebind(&mut self, action: HotkeyAction) {
        self.pending_rebind = Some(action);
        self.status = format!("Press a key combination for “{}” (Esc cancels)", action.label());
    }

    pub fn cancel_rebind(&mut self) {
        if let Some(action) = self.pending_rebind.take() {
            self.status = format!("Rebinding “{}” cancelled", action.label());
        }
    }

    /// Capture a key press while in capture mode. On validation failure the
    /// capture stays active so the user can try again.
    pub fn capture(&mut self, combo: HotkeyCombo) -> Result<(), UiError> {
        match self.pending_rebind {
            Some(action) => self.set_binding(action, combo),
            None => Err(UiError::invalid("no rebind in progress")),
        }
    }

    /// Validate and assign `combo` to `action`. Rejects empty keys and combos
    /// already bound to a different action.
    pub fn set_binding(&mut self, action: HotkeyAction, mut combo: HotkeyCombo) -> Result<(), UiError> {
        combo.key = normalize_key(&combo.key);
        if !combo.is_valid() {
            let msg = "A hotkey needs a non-modifier key".to_owned();
            self.status = msg.clone();
            return Err(UiError::invalid(msg));
        }
        if let Some(existing) = self
            .bindings
            .iter()
            .find(|b| b.action != action && b.combo == combo)
        {
            let msg = format!(
                "{} is already bound to “{}”",
                combo.label(),
                existing.action.label()
            );
            self.status = msg.clone();
            return Err(UiError::invalid(msg));
        }
        if let Some(binding) = self.bindings.iter_mut().find(|b| b.action == action) {
            binding.combo = combo.clone();
        } else {
            self.bindings.push(HotkeyBinding::new(action, combo.clone()));
        }
        self.pending_rebind = None;
        self.status = format!("“{}” bound to {}", action.label(), combo.label());
        Ok(())
    }

    /// Resolve a keyboard event to an action using the configured table.
    pub fn action_for_event(&self, key: &str, ctrl: bool, alt: bool, shift: bool) -> Option<HotkeyAction> {
        self.bindings
            .iter()
            .find(|b| b.combo.matches(key, ctrl, alt, shift))
            .map(|b| b.action)
    }

    /// Restore default bindings/prefs (keeps pending state cleared).
    pub fn reset_defaults(&mut self) {
        *self = SettingsModel::default();
        self.status = "Settings reset to defaults".to_owned();
    }
}

/// Settings window renderer. State (open/closed) is owned by the app shell's
/// window state machine; this struct only carries UI-local flags.
#[derive(Debug, Default)]
pub struct SettingsWindow {
    pub dirty_marker: bool,
}

impl SettingsWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw the settings window. Returns navigation intents for the app shell.
    pub fn draw(&mut self, ctx: &egui::Context, model: &mut SettingsModel) -> Vec<UiAction> {
        let mut actions = Vec::new();
        egui::Window::new("Exiled Exchange RS — Settings")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size([470.0, 540.0])
            .default_pos([140.0, 60.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.heading("Settings");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").on_hover_text("Close").clicked() {
                            actions.push(UiAction::Close);
                        }
                    });
                });
                ui.separator();

                ui.strong("Hotkeys");
                ui.label(
                    egui::RichText::new(
                        "Click Rebind, then press the new key combination (Esc cancels).",
                    )
                    .small(),
                );
                let warn = ui.visuals().warn_fg_color;
                egui::Grid::new("hotkey_grid")
                    .num_columns(3)
                    .striped(true)
                    .show(ui, |ui| {
                        ui.strong("Action");
                        ui.strong("Hotkey");
                        ui.label("");
                        ui.end_row();
                        for action in HotkeyAction::ALL {
                            ui.label(action.label());
                            let pending = model.pending_rebind == Some(action);
                            if pending {
                                ui.colored_label(warn, "press keys…");
                            } else {
                                ui.label(model.binding_label(action));
                            }
                            if pending {
                                if ui.button("Cancel").clicked() {
                                    model.cancel_rebind();
                                }
                            } else if ui.button("Rebind").clicked() {
                                model.begin_rebind(action);
                            }
                            ui.end_row();
                        }
                    });

                ui.separator();
                ui.strong("Search");
                egui::Grid::new("search_prefs_grid")
                    .num_columns(2)
                    .spacing([12.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("League");
                        egui::ComboBox::from_id_salt("league_combo")
                            .selected_text(model.league.clone())
                            .show_ui(ui, |ui| {
                                for league in LEAGUES {
                                    if ui
                                        .selectable_label(model.league == *league, *league)
                                        .clicked()
                                    {
                                        model.league = (*league).to_owned();
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label("Price currency");
                        egui::ComboBox::from_id_salt("currency_combo")
                            .selected_text(model.price_currency.clone())
                            .show_ui(ui, |ui| {
                                for currency in CURRENCY_OPTIONS {
                                    if ui
                                        .selectable_label(
                                            model.price_currency == *currency,
                                            *currency,
                                        )
                                        .clicked()
                                    {
                                        model.price_currency = (*currency).to_owned();
                                    }
                                }
                            });
                        ui.end_row();

                        ui.label("Seller status");
                        egui::ComboBox::from_id_salt("seller_status_combo")
                            .selected_text(
                                SELLER_STATUS_OPTIONS
                                    .iter()
                                    .find(|(s, _)| *s == model.seller_status)
                                    .map(|(_, label)| *label)
                                    .unwrap_or("Any"),
                            )
                            .show_ui(ui, |ui| {
                                for (status, label) in SELLER_STATUS_OPTIONS {
                                    if ui
                                        .selectable_label(model.seller_status == status, label)
                                        .clicked()
                                    {
                                        model.seller_status = status;
                                    }
                                }
                            });
                        ui.end_row();
                    });

                ui.separator();
                ui.strong("Appearance");
                ui.horizontal(|ui| {
                    ui.label("Theme");
                    for theme in ThemePref::ALL {
                        if ui
                            .selectable_label(model.theme == theme, theme.label())
                            .clicked()
                        {
                            model.theme = theme;
                        }
                    }
                });

                ui.separator();
                ui.strong("Crafting simulator defaults");
                ui.horizontal(|ui| {
                    ui.label("Trials");
                    ui.add(
                        egui::DragValue::new(&mut model.simulate_trials)
                            .range(1..=1_000_000)
                            .speed(10),
                    );
                    ui.label("Seed");
                    ui.add(egui::DragValue::new(&mut model.simulate_seed).speed(1));
                });

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button("Reset defaults").clicked() {
                        model.reset_defaults();
                    }
                    if !model.status.is_empty() {
                        ui.label(egui::RichText::new(&model.status).small());
                    }
                });
            });
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;

    fn headless_input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 800.0),
            )),
            ..Default::default()
        }
    }

    #[test]
    fn defaults_bind_ctrl_d_and_ctrl_alt_d() {
        let settings = SettingsModel::default();
        assert_eq!(
            settings.combo_for(HotkeyAction::PriceCheck),
            Some(&HotkeyCombo::parse("Ctrl+D").unwrap())
        );
        assert_eq!(
            settings.combo_for(HotkeyAction::StickyPriceCheck),
            Some(&HotkeyCombo::parse("Ctrl+Alt+D").unwrap())
        );
        assert_eq!(settings.league, "Standard");
        assert_eq!(settings.price_currency, "chaos");
        assert_eq!(settings.theme, ThemePref::System);
        assert_eq!(settings.simulate_trials, 1000);
        assert_eq!(settings.binding_label(HotkeyAction::WikiLookup), "Alt+W");
    }

    #[test]
    fn prefs_snapshot_settings() {
        let mut settings = SettingsModel::default();
        settings.league = "Hardcore".into();
        settings.price_currency = "divine".into();
        settings.seller_status = SellerStatus::Online;
        let prefs = settings.prefs();
        assert_eq!(prefs.league, "Hardcore");
        assert_eq!(prefs.price_currency, "divine");
        assert_eq!(prefs.seller_status, SellerStatus::Online);
    }

    #[test]
    fn rebind_flow_captures_next_combo() {
        let mut settings = SettingsModel::default();
        settings.begin_rebind(HotkeyAction::ToggleWidgets);
        assert_eq!(settings.pending_rebind, Some(HotkeyAction::ToggleWidgets));

        // Bare modifier press is rejected and capture stays active.
        let bare = HotkeyCombo::new("");
        assert!(settings.capture(bare).is_err());
        assert_eq!(settings.pending_rebind, Some(HotkeyAction::ToggleWidgets));

        settings
            .capture(HotkeyCombo::parse("Ctrl+Shift+W").unwrap())
            .unwrap();
        assert_eq!(settings.pending_rebind, None);
        assert_eq!(
            settings.combo_for(HotkeyAction::ToggleWidgets),
            Some(&HotkeyCombo::parse("Ctrl+Shift+W").unwrap())
        );
        // Old binding is gone and replaced.
        assert!(settings
            .combo_for(HotkeyAction::ToggleWidgets)
            .map(|c| c.label())
            .unwrap()
            .eq("Ctrl+Shift+W"));
    }

    #[test]
    fn rebind_rejects_duplicates_and_leaves_capture_open() {
        let mut settings = SettingsModel::default();
        settings.begin_rebind(HotkeyAction::OpenSettings);
        let err = settings
            .capture(HotkeyCombo::parse("Ctrl+D").unwrap())
            .unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
        assert_eq!(settings.pending_rebind, Some(HotkeyAction::OpenSettings));
        // Ctrl+D still belongs to price check.
        assert_eq!(
            settings.combo_for(HotkeyAction::PriceCheck),
            Some(&HotkeyCombo::parse("Ctrl+D").unwrap())
        );
        assert_eq!(
            settings.combo_for(HotkeyAction::OpenSettings),
            Some(&HotkeyCombo::parse("Ctrl+O").unwrap())
        );
    }

    #[test]
    fn capture_without_pending_errors() {
        let mut settings = SettingsModel::default();
        let err = settings.capture(HotkeyCombo::new("K")).unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
    }

    #[test]
    fn cancel_rebind_clears_pending() {
        let mut settings = SettingsModel::default();
        settings.begin_rebind(HotkeyAction::Hideout);
        settings.cancel_rebind();
        assert_eq!(settings.pending_rebind, None);
        assert_eq!(
            settings.combo_for(HotkeyAction::Hideout),
            Some(&HotkeyCombo::parse("F5").unwrap())
        );
    }

    #[test]
    fn event_resolution_is_modifier_exact() {
        let settings = SettingsModel::default();
        assert_eq!(
            settings.action_for_event("d", true, false, false),
            Some(HotkeyAction::PriceCheck)
        );
        assert_eq!(
            settings.action_for_event("D", true, true, false),
            Some(HotkeyAction::StickyPriceCheck)
        );
        assert_eq!(
            settings.action_for_event("Space", false, false, true),
            Some(HotkeyAction::ToggleWidgets)
        );
        assert_eq!(settings.action_for_event("d", false, false, false), None);
    }

    #[test]
    fn settings_serde_roundtrip_skips_transient_state() {
        let mut settings = SettingsModel::default();
        settings.league = "Hardcore".into();
        settings.theme = ThemePref::Light;
        settings.begin_rebind(HotkeyAction::Hideout);

        let json = serde_json::to_string(&settings).unwrap();
        let back: SettingsModel = serde_json::from_str(&json).unwrap();
        assert_eq!(back.league, "Hardcore");
        assert_eq!(back.theme, ThemePref::Light);
        assert_eq!(back.bindings.len(), HotkeyAction::ALL.len());
        assert_eq!(back.pending_rebind, None);
        assert_eq!(back.simulate_trials, 1000);
    }

    #[test]
    fn serde_default_fills_missing_fields() {
        let back: SettingsModel = serde_json::from_str("{}").unwrap();
        assert_eq!(back.league, "Standard");
        assert_eq!(back.bindings.len(), HotkeyAction::ALL.len());
        assert_eq!(back.price_currency, "chaos");
    }

    #[test]
    fn theme_maps_to_egui_preference() {
        assert_eq!(ThemePref::Dark.to_egui(), egui::ThemePreference::Dark);
        assert_eq!(ThemePref::Light.to_egui(), egui::ThemePreference::Light);
        assert_eq!(ThemePref::System.to_egui(), egui::ThemePreference::System);
        let ctx = egui::Context::default();
        ThemePref::Dark.apply(&ctx);
        ThemePref::System.apply(&ctx);
    }

    #[test]
    fn reset_defaults_restores_defaults() {
        let mut settings = SettingsModel::default();
        settings.league = "Hardcore".into();
        settings.price_currency = "divine".into();
        settings.set_binding(HotkeyAction::Hideout, HotkeyCombo::new("F8"))
            .unwrap();
        settings.reset_defaults();
        assert_eq!(settings.league, "Standard");
        assert_eq!(
            settings.combo_for(HotkeyAction::Hideout),
            Some(&HotkeyCombo::parse("F5").unwrap())
        );
    }

    #[test]
    fn settings_window_draws_headlessly() {
        let ctx = egui::Context::default();
        let mut model = SettingsModel::default();
        let mut window = SettingsWindow::new();
        // Two frames: the first lays out, the second exercises cached state.
        for _ in 0..2 {
            let mut actions = Vec::new();
            let _ = ctx.run(headless_input(), |ctx| {
                actions = window.draw(ctx, &mut model);
            });
            assert!(actions.is_empty());
        }
        model.begin_rebind(HotkeyAction::PriceCheck);
        let _ = ctx.run(headless_input(), |ctx| {
            let _ = window.draw(ctx, &mut model);
        });
    }

    #[test]
    fn item_helper_is_available_to_this_module() {
        // Ensures the shared test support module is wired for sibling tests.
        let item = test_support::rare_item();
        assert!(item.is_craftable());
    }
}
