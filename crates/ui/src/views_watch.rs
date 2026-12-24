//! Watch view, settings view and the Ctrl+K command palette (UI rework §3, §6).
//!
//! This module is presentation only: every piece of state lives in the models
//! that already own it ([`WatchlistModel`], [`SettingsModel`]) or in the small
//! UI-local state structs below ([`WatchViewState`], [`SettingsViewState`],
//! [`PaletteState`]). All decisions that can be made without a painter —
//! formatting, validation, ranking, keyboard stepping, the two-step confirm
//! and the alert-to-watch scroll mapping — are pure functions tested
//! headlessly.
//!
//! Layout per §2/§3:
//! * [`draw_watch`]: primary "Watch current item" action + optional ceiling,
//!   the watches table (enable / label / ceiling / last seen / state / remove)
//!   and the alerts feed underneath (newest first, rows scroll to their watch).
//! * [`draw_settings`]: two columns — prefs (league, price currency, seller
//!   status, theme as segmented controls) on the left, hotkey rebinding table
//!   and simulator defaults on the right. Inline validation under each field;
//!   "reset to defaults" is a two-step button, never a popup.
//! * [`palette_draw`]: centred overlay panel with a search field and a ranked
//!   command list, fades in over at most 180 ms unless reduced motion is on.

use std::collections::HashMap;

use exilium_data::Item;

use crate::actions::UiAction;
use crate::chrome::{self, StatusKind};
use crate::design::{self, Tokens};
use crate::facade::UiError;
use crate::hotkeys::{HotkeyAction, HotkeyCombo};
use crate::icons::{self, Icon};
use crate::settings::{
    self, QueryPrefs, SettingsModel, ThemePref, CURRENCY_OPTIONS, SELLER_STATUS_OPTIONS,
};
use crate::watchlist::{Alert, WatchItem, WatchlistModel};

// ---------------------------------------------------------------------------
// Layout constants (points)
// ---------------------------------------------------------------------------

/// Height of one watch table row.
const TABLE_ROW_HEIGHT: f32 = 26.0;
/// Width of the enable-checkbox column.
const WATCH_COL_CHECK: f32 = 20.0;
/// Width of the ceiling column.
const WATCH_COL_CEILING: f32 = 96.0;
/// Width of the last-seen column.
const WATCH_COL_SEEN: f32 = 116.0;
/// Width of the state chip column.
const WATCH_COL_STATE: f32 = 88.0;
/// Width of the remove-button column.
const WATCH_COL_REMOVE: f32 = 24.0;
/// Minimum width kept for the label column.
const WATCH_COL_LABEL_MIN: f32 = 72.0;
/// Height of the scrollable watch table before it scrolls.
const TABLE_MAX_HEIGHT: f32 = 240.0;
/// Height of one alert feed row.
const ALERT_ROW_HEIGHT: f32 = 24.0;
/// Height of the scrollable alert feed before it scrolls.
const ALERT_MAX_HEIGHT: f32 = 200.0;
/// Preferred width of the command palette panel.
const PALETTE_WIDTH: f32 = 420.0;
/// Height of one palette row.
const PALETTE_ROW_HEIGHT: f32 = 26.0;
/// Height of the scrollable palette list before it scrolls.
const PALETTE_LIST_HEIGHT: f32 = 234.0;
/// Longest palette open transition allowed by §6, in seconds.
const PALETTE_FADE_SECS: f32 = 0.18;
/// Key used by the two-step "reset to defaults" confirmation.
const RESET_KEY: &str = "reset_defaults";
/// Env switch that disables every transition (§6).
const REDUCED_MOTION_ENV: &str = "EXILIUM_REDUCED_MOTION";
/// Egui temp-data key for the per-context reduced-motion flag.
const REDUCED_MOTION_ID: &str = "views_watch_reduced_motion";

// ---------------------------------------------------------------------------
// Pure helpers
// ---------------------------------------------------------------------------

/// Format an age in seconds as a compact relative label.
///
/// Boundaries: under a minute is `"just now"`, under an hour is `"{n}m ago"`,
/// under a day is `"{n}h ago"`, everything else is `"{n}d ago"`.
pub fn relative(secs: u64) -> String {
    match secs {
        0..=59 => "just now".to_owned(),
        60..=3_599 => format!("{}m ago", secs / 60),
        3_600..=86_399 => format!("{}h ago", secs / 3_600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// Two-step confirmation for destructive actions: no popups, the first press
/// arms the key and the second press on the same key fires.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TwoStep {
    armed: Option<String>,
}

impl TwoStep {
    /// Fresh, unarmed state.
    pub fn new() -> Self {
        Self::default()
    }

    /// The key currently armed for confirmation, if any.
    pub fn armed_key(&self) -> Option<&str> {
        self.armed.as_deref()
    }

    /// True when `key` is the armed control (draw it as "confirm").
    pub fn is_armed(&self, key: &str) -> bool {
        self.armed.as_deref() == Some(key)
    }

    /// Press a control identified by `key`. Returns `true` only on the second
    /// consecutive press of the same key; pressing another key re-arms.
    pub fn press(&mut self, key: &str) -> bool {
        if self.armed.as_deref() == Some(key) {
            self.armed = None;
            true
        } else {
            self.armed = Some(key.to_owned());
            false
        }
    }

    /// Forget the armed control (e.g. when the view closes).
    pub fn cancel(&mut self) {
        self.armed = None;
    }
}

/// Map a clicked alert feed row (0 = newest) to its index in
/// [`WatchlistModel::alerts`] (which stores oldest first), or `None` when the
/// row index is out of range.
pub fn scroll_target(alerts: &[Alert], feed_index: usize) -> Option<usize> {
    let len = alerts.len();
    if feed_index >= len {
        None
    } else {
        Some(len - 1 - feed_index)
    }
}

/// Index in `items` of the watch an alert belongs to, if it still exists.
pub fn watch_index_for_alert(items: &[WatchItem], alert: &Alert) -> Option<usize> {
    items.iter().position(|w| w.id == alert.watch_id)
}

/// Parse the optional ceiling input: empty means "any price", otherwise a
/// finite positive number.
pub fn parse_ceiling(input: &str) -> Result<Option<f64>, UiError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    match trimmed.parse::<f64>() {
        Ok(value) if value.is_finite() && value > 0.0 => Ok(Some(value)),
        _ => Err(UiError::invalid(
            "Ceiling must be a positive number (or empty for any)",
        )),
    }
}

/// State chip label for a watch row.
pub fn state_label(item: &WatchItem) -> &'static str {
    if !item.enabled {
        "disabled"
    } else if item.last_checked.is_some() {
        "polled"
    } else {
        "not polled"
    }
}

/// State chip colour for a watch row.
pub fn state_color(t: &Tokens, item: &WatchItem) -> egui::Color32 {
    if !item.enabled {
        t.muted
    } else if item.last_checked.is_some() {
        t.success
    } else {
        t.info
    }
}

// ---------------------------------------------------------------------------
// Watch view
// ---------------------------------------------------------------------------

/// UI-local state of the watch view (kept by the app shell across frames).
#[derive(Debug, Default)]
pub struct WatchViewState {
    /// Text of the optional ceiling input beside the primary action.
    pub ceiling_input: String,
    /// Inline error from the last "Watch current item" press.
    pub ceiling_error: Option<String>,
    /// Two-step confirm for the per-row remove button.
    pub confirm_remove: TwoStep,
    /// Index into `model.items` to scroll into view on the next table draw.
    pub scroll_to: Option<usize>,
}

impl WatchViewState {
    /// Fresh state.
    pub fn new() -> Self {
        Self::default()
    }
}

/// What happened while drawing the watch view this frame.
#[derive(Debug, Default, Clone, PartialEq, Eq)]
pub struct WatchIntent {
    /// Id of the watch added by "Watch current item", if any.
    pub added: Option<String>,
    /// Index into `model.items` scrolled into view by an alert click.
    pub scrolled_to: Option<usize>,
}

/// Which mutation a row's widgets requested.
#[derive(Debug, Clone, PartialEq)]
enum RowAction {
    Toggle(bool),
    Remove,
}

/// Width left for the label column after the fixed columns and gaps.
fn label_width(ui: &egui::Ui, t: &Tokens) -> f32 {
    let fixed = WATCH_COL_CHECK
        + WATCH_COL_CEILING
        + WATCH_COL_SEEN
        + WATCH_COL_STATE
        + WATCH_COL_REMOVE
        + t.space_sm * 5.0;
    (ui.available_width() - fixed).max(WATCH_COL_LABEL_MIN)
}

/// Header cell: muted caps text in a fixed-width slot.
fn header_cell(ui: &mut egui::Ui, t: &Tokens, text: &str, width: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(width, TABLE_ROW_HEIGHT),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.add(
                egui::Label::new(
                    egui::RichText::new(text.to_uppercase())
                        .size(t.text_caps)
                        .color(t.muted),
                )
                .selectable(false)
                .truncate(),
            );
        },
    );
}

/// Table header: enable / label / ceiling / last seen / state / remove.
fn watch_header(ui: &mut egui::Ui, t: &Tokens) {
    let label_w = label_width(ui, t);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_sm;
        ui.set_min_height(TABLE_ROW_HEIGHT);
        ui.allocate_exact_size(egui::vec2(WATCH_COL_CHECK, TABLE_ROW_HEIGHT), egui::Sense::hover());
        header_cell(ui, t, "Label", label_w);
        header_cell(ui, t, "Ceiling", WATCH_COL_CEILING);
        header_cell(ui, t, "Last seen", WATCH_COL_SEEN);
        header_cell(ui, t, "State", WATCH_COL_STATE);
        ui.allocate_exact_size(egui::vec2(WATCH_COL_REMOVE, TABLE_ROW_HEIGHT), egui::Sense::hover());
    });
    let (rule, _) = ui.allocate_exact_size(
        egui::vec2(ui.available_width().max(0.0), 1.0),
        egui::Sense::hover(),
    );
    ui.painter().rect_filled(rule, 0.0, t.line);
}

/// Rounded status chip (`polled` / `not polled` / `disabled`).
fn chip(ui: &mut egui::Ui, t: &Tokens, label: &str, color: egui::Color32) {
    let font = egui::FontId::proportional(t.text_caps);
    let galley = ui.fonts(|fonts| fonts.layout_no_wrap(label.to_owned(), font, color));
    let size = egui::vec2(
        galley.size().x + 2.0 * t.space_sm,
        galley.size().y + 2.0 * t.space_xs,
    );
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    let painter = ui.painter();
    painter.rect_filled(rect, t.radius_control, color.gamma_multiply(0.16));
    painter.rect_stroke(
        rect,
        t.radius_control,
        egui::Stroke::new(1.0_f32, color.gamma_multiply(0.55)),
        egui::StrokeKind::Inside,
    );
    painter.galley(
        egui::pos2(
            rect.center().x - galley.size().x * 0.5,
            rect.center().y - galley.size().y * 0.5,
        ),
        galley,
        color,
    );
}

/// One watch row. Returns its rect and whatever the row's widgets requested.
fn watch_row(
    ui: &mut egui::Ui,
    t: &Tokens,
    watch: &WatchItem,
    armed: bool,
    label_w: f32,
) -> (egui::Rect, Option<RowAction>) {
    let mut action = None;
    let response = ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_sm;
        ui.set_min_height(TABLE_ROW_HEIGHT);

        let mut enabled = watch.enabled;
        if ui
            .add(egui::Checkbox::without_text(&mut enabled))
            .on_hover_text(if enabled {
                "Polling enabled (click to disable)"
            } else {
                "Polling disabled (click to enable)"
            })
            .changed()
        {
            action = Some(RowAction::Toggle(enabled));
        }

        ui.allocate_ui_with_layout(
            egui::vec2(label_w, TABLE_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let color = if watch.enabled { t.text } else { t.muted };
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(&watch.label)
                            .size(t.text_body)
                            .color(color),
                    )
                    .truncate()
                    .selectable(false),
                );
            },
        );

        let ceiling = match watch.max_price {
            Some(max) => design::format_price(max, &watch.currency),
            None => "any".to_owned(),
        };
        let ceiling_color = if watch.max_price.is_some() {
            t.text
        } else {
            t.muted
        };
        ui.allocate_ui_with_layout(
            egui::vec2(WATCH_COL_CEILING, TABLE_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.add(
                    egui::Label::new(
                        egui::RichText::new(ceiling)
                            .size(t.text_body)
                            .monospace()
                            .color(ceiling_color),
                    )
                    .truncate()
                    .selectable(false),
                );
            },
        );

        ui.allocate_ui_with_layout(
            egui::vec2(WATCH_COL_SEEN, TABLE_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| match watch.last_cheapest {
                Some(price) => {
                    ui.add(
                        egui::Label::new(design::price_text(t, price, &watch.currency))
                            .truncate()
                            .selectable(false),
                    );
                }
                None => {
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new("—").size(t.text_body).color(t.muted),
                        )
                        .selectable(false),
                    );
                }
            },
        );

        ui.allocate_ui_with_layout(
            egui::vec2(WATCH_COL_STATE, TABLE_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                chip(ui, t, state_label(watch), state_color(t, watch));
            },
        );

        ui.allocate_ui_with_layout(
            egui::vec2(WATCH_COL_REMOVE, TABLE_ROW_HEIGHT),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                let (icon, tooltip) = if armed {
                    (Icon::Check, "Confirm remove")
                } else {
                    (Icon::Close, "Remove watch")
                };
                if icons::icon_button(ui, icon, tooltip, armed).clicked() {
                    action = Some(RowAction::Remove);
                }
            },
        );
    });
    (response.response.rect, action)
}

/// Draw the alerts feed: newest first, `label` on the left and
/// `timestamp · price · seller` muted on the right. Clicking a row records the
/// matching watch index in `state.scroll_to` and returns it.
fn alerts_feed(
    ui: &mut egui::Ui,
    t: &Tokens,
    model: &WatchlistModel,
    state: &mut WatchViewState,
) -> Option<usize> {
    if model.alerts.is_empty() {
        ui.add(
            egui::Label::new(
                egui::RichText::new("No alerts yet")
                    .size(t.text_body)
                    .color(t.muted),
            )
            .selectable(false),
        );
        return None;
    }

    let total = model.alerts.len();
    let mut scrolled = None;
    egui::ScrollArea::vertical()
        .id_salt("views_watch_alerts")
        .max_height(ALERT_MAX_HEIGHT)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            for feed_index in 0..total {
                let Some(storage_index) = scroll_target(&model.alerts, feed_index) else {
                    continue;
                };
                let alert = &model.alerts[storage_index];
                let width = ui.available_width().max(120.0);
                let (rect, response) = ui.allocate_exact_size(
                    egui::vec2(width, ALERT_ROW_HEIGHT),
                    egui::Sense::click(),
                );
                if response.hovered() {
                    ui.painter().rect_filled(rect, t.radius_control, t.panel_alt);
                }

                let time = model
                    .items
                    .iter()
                    .find(|w| w.id == alert.watch_id)
                    .and_then(|w| w.last_checked.as_deref())
                    .unwrap_or("—");
                let price = design::format_price(alert.price, &alert.currency);
                let meta = format!("{time} · {price} · {}", alert.seller);
                let font = egui::FontId::proportional(t.text_body);
                let meta_galley =
                    ui.fonts(|fonts| fonts.layout_no_wrap(meta.clone(), font.clone(), t.muted));
                let meta_left = rect.right() - t.space_sm - meta_galley.size().x;
                let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
                painter.galley(
                    egui::pos2(meta_left, rect.center().y - meta_galley.size().y * 0.5),
                    meta_galley,
                    t.muted,
                );
                let label_clip = egui::Rect::from_min_max(
                    egui::pos2(rect.left() + t.space_sm, rect.top()),
                    egui::pos2(
                        (meta_left - t.space_md).max(rect.left() + t.space_sm),
                        rect.bottom(),
                    ),
                );
                ui.painter()
                    .with_clip_rect(label_clip.intersect(rect).intersect(ui.clip_rect()))
                    .text(
                        egui::pos2(rect.left() + t.space_sm, rect.center().y),
                        egui::Align2::LEFT_CENTER,
                        &alert.label,
                        font,
                        t.text,
                    );

                let accessible = format!("{}: {time}, {price}, {}", alert.label, alert.seller);
                response.widget_info(|| {
                    egui::WidgetInfo::labeled(egui::WidgetType::Button, true, accessible.clone())
                });
                if response.clicked() {
                    if let Some(item_index) = watch_index_for_alert(&model.items, alert) {
                        state.scroll_to = Some(item_index);
                        scrolled = Some(item_index);
                    }
                }
            }
        });
    scrolled
}

/// Draw the watch view: primary action, watches table, alerts feed.
pub fn draw_watch(
    ui: &mut egui::Ui,
    t: &Tokens,
    model: &mut WatchlistModel,
    state: &mut WatchViewState,
    current_item: Option<&Item>,
    prefs: &QueryPrefs,
) -> WatchIntent {
    let mut intent = WatchIntent::default();

    // -- primary action -----------------------------------------------------
    let mut add_pressed = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = t.space_sm;
        let has_item = current_item.is_some();
        let button = egui::Button::new(
            egui::RichText::new("Watch current item")
                .size(t.text_body)
                .color(t.surface),
        )
        .fill(t.accent)
        .stroke(egui::Stroke::NONE)
        .corner_radius(t.radius_control);
        if ui
            .add_enabled(has_item, button)
            .on_disabled_hover_text("price-check an item first")
            .clicked()
        {
            add_pressed = true;
        }
        ui.add(
            egui::TextEdit::singleline(&mut state.ceiling_input)
                .desired_width(88.0)
                .hint_text("ceiling"),
        )
        .on_hover_text("Optional maximum price; empty means any price");
        ui.add(
            egui::Label::new(
                egui::RichText::new(format!(
                    "poll every {}s · {} watched",
                    model.interval_secs,
                    model.items.len()
                ))
                .size(t.text_caps)
                .color(t.muted),
            )
            .selectable(false),
        );
    });
    if add_pressed {
        match parse_ceiling(&state.ceiling_input) {
            Err(err) => state.ceiling_error = Some(err.to_string()),
            Ok(max) => {
                if let Some(item) = current_item {
                    let id = model.add_from_item(item, prefs, max).id.clone();
                    state.ceiling_input.clear();
                    state.ceiling_error = None;
                    intent.added = Some(id);
                }
            }
        }
    }
    if let Some(err) = state.ceiling_error.clone() {
        inline_error(ui, t, &err);
    }

    // -- watches table ------------------------------------------------------
    chrome::section(ui, t, "Watches", |ui| {
        if model.items.is_empty() {
            chrome::empty_state(
                ui,
                t,
                Icon::Bell,
                "Nothing watched",
                "price-check an item and add it",
                None,
            );
            return;
        }
        if let Some(index) = state.scroll_to {
            if index >= model.items.len() {
                state.scroll_to = None;
            }
        }

        let mut toggle: Option<(String, bool)> = None;
        let mut remove: Option<String> = None;
        let scroll_to = state.scroll_to;
        let mut scrolled = false;

        egui::ScrollArea::vertical()
            .id_salt("views_watch_table")
            .max_height(TABLE_MAX_HEIGHT)
            .auto_shrink([false, true])
            .show(ui, |ui| {
                watch_header(ui, t);
                let label_w = label_width(ui, t);
                for (index, watch) in model.items.iter().enumerate() {
                    let armed = state.confirm_remove.is_armed(&watch.id);
                    let (row_rect, action) = watch_row(ui, t, watch, armed, label_w);
                    if let Some(action) = action {
                        match action {
                            RowAction::Toggle(enabled) => {
                                toggle = Some((watch.id.clone(), enabled));
                            }
                            RowAction::Remove => {
                                if state.confirm_remove.press(&watch.id) {
                                    remove = Some(watch.id.clone());
                                }
                            }
                        }
                    }
                    if scroll_to == Some(index) {
                        ui.scroll_to_rect(row_rect, Some(egui::Align::Center));
                        scrolled = true;
                    }
                }
            });
        if scrolled {
            state.scroll_to = None;
        }
        if let Some((id, enabled)) = toggle {
            model.set_enabled(&id, enabled);
        }
        if let Some(id) = remove {
            model.remove(&id);
            state.confirm_remove.cancel();
        }
    });

    // -- alerts feed --------------------------------------------------------
    let alert_total = model.alerts.len();
    let title = if alert_total == 0 {
        "Alerts".to_owned()
    } else {
        format!("Alerts · {alert_total}")
    };
    chrome::section(ui, t, &title, |ui| {
        if let Some(index) = alerts_feed(ui, t, model, state) {
            intent.scrolled_to = Some(index);
        }
    });

    intent
}

/// Inline validation message, danger-coloured, directly under its field.
fn inline_error(ui: &mut egui::Ui, t: &Tokens, message: &str) {
    ui.add_space(t.space_xs);
    ui.add(
        egui::Label::new(
            egui::RichText::new(message)
                .size(t.text_body)
                .color(t.danger),
        )
        .selectable(false)
        .wrap(),
    );
}

// ---------------------------------------------------------------------------
// Settings view
// ---------------------------------------------------------------------------

/// One editable settings field, used to key inline validation messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SettingField {
    /// League name.
    League,
    /// Price currency (`chaos`, `exalted`, `divine`).
    PriceCurrency,
    /// Seller presence filter.
    SellerStatus,
    /// Visual theme.
    Theme,
    /// Simulator default trial count.
    Trials,
    /// Simulator default RNG seed.
    Seed,
}

impl SettingField {
    /// All fields, in form order.
    pub const ALL: [SettingField; 6] = [
        SettingField::League,
        SettingField::PriceCurrency,
        SettingField::SellerStatus,
        SettingField::Theme,
        SettingField::Trials,
        SettingField::Seed,
    ];
}

/// Validate and store one settings field. Pure: no egui involved, so the
/// validation rules are testable headlessly. On error the model is unchanged.
pub fn set_field(
    model: &mut SettingsModel,
    field: SettingField,
    value: &str,
) -> Result<(), UiError> {
    let raw = value.trim();
    match field {
        SettingField::League => {
            if raw.is_empty() {
                return Err(UiError::invalid("League cannot be empty"));
            }
            model.league = raw.to_owned();
        }
        SettingField::PriceCurrency => {
            let lowered = raw.to_ascii_lowercase();
            let Some(found) = CURRENCY_OPTIONS.iter().find(|c| **c == lowered) else {
                return Err(UiError::invalid(format!(
                    "Unknown currency “{raw}” (expected one of {})",
                    CURRENCY_OPTIONS.join(", ")
                )));
            };
            model.price_currency = (*found).to_owned();
        }
        SettingField::SellerStatus => {
            if raw.is_empty() {
                return Err(UiError::invalid("Seller status cannot be empty"));
            }
            let Some((status, _)) = SELLER_STATUS_OPTIONS.iter().find(|(status, label)| {
                label.eq_ignore_ascii_case(raw) || format!("{status:?}").eq_ignore_ascii_case(raw)
            }) else {
                return Err(UiError::invalid(format!("Unknown seller status “{raw}”")));
            };
            model.seller_status = *status;
        }
        SettingField::Theme => {
            let Some(theme) = ThemePref::ALL
                .iter()
                .find(|theme| theme.label().eq_ignore_ascii_case(raw))
            else {
                return Err(UiError::invalid(format!(
                    "Unknown theme “{raw}” (expected System, Dark or Light)"
                )));
            };
            model.theme = *theme;
        }
        SettingField::Trials => {
            let parsed: u32 = raw
                .parse()
                .map_err(|_| UiError::invalid("Trials must be a positive whole number"))?;
            if parsed == 0 {
                return Err(UiError::invalid("Trials must be at least 1"));
            }
            model.simulate_trials = parsed;
        }
        SettingField::Seed => {
            let parsed: u64 = raw
                .parse()
                .map_err(|_| UiError::invalid("Seed must be a whole number (no NaN or decimals)"))?;
            model.simulate_seed = parsed;
        }
    }
    Ok(())
}

/// Validate and assign a key combination to a hotkey action. Pure wrapper over
/// [`SettingsModel::set_binding`] so the rebinding table is testable without
/// drawing: rejects empty keys and combos already bound to another action.
pub fn apply_combo_change(
    model: &mut SettingsModel,
    action: HotkeyAction,
    combo: HotkeyCombo,
) -> Result<(), UiError> {
    if !combo.is_valid() {
        return Err(UiError::invalid("A hotkey needs a non-modifier key"));
    }
    model.set_binding(action, combo)
}

/// UI-local state of the settings view.
#[derive(Debug, Default)]
pub struct SettingsViewState {
    trials_text: String,
    seed_text: String,
    synced: bool,
    errors: HashMap<SettingField, String>,
    hotkey_error: Option<String>,
    reset: TwoStep,
}

impl SettingsViewState {
    /// Fresh state; text buffers are filled from the model on first draw.
    pub fn new() -> Self {
        Self::default()
    }

    /// Inline validation message currently shown for `field`, if any.
    pub fn error(&self, field: SettingField) -> Option<&str> {
        self.errors.get(&field).map(String::as_str)
    }

    /// Copy the model's numeric fields into the text buffers.
    pub fn sync_from(&mut self, model: &SettingsModel) {
        self.trials_text = model.simulate_trials.to_string();
        self.seed_text = model.simulate_seed.to_string();
        self.synced = true;
    }
}

/// Record a field result: clear the error on success, store it on failure.
fn record(
    state: &mut SettingsViewState,
    field: SettingField,
    result: Result<(), UiError>,
    changed: &mut bool,
) {
    match result {
        Ok(()) => {
            state.errors.remove(&field);
            *changed = true;
        }
        Err(UiError::Invalid(message)) => {
            state.errors.insert(field, message);
        }
        Err(other) => {
            state.errors.insert(field, other.to_string());
        }
    }
}

/// Small caps label above a form control.
fn field_label(ui: &mut egui::Ui, t: &Tokens, text: &str) {
    ui.add_space(t.space_xs);
    ui.add(
        egui::Label::new(
            egui::RichText::new(text.to_uppercase())
                .size(t.text_caps)
                .color(t.muted),
        )
        .selectable(false),
    );
}

/// Inline error under a field when `message` is present.
fn field_error(ui: &mut egui::Ui, t: &Tokens, message: Option<&str>) {
    if let Some(message) = message {
        inline_error(ui, t, message);
    }
}

/// Segmented control: the selected option is filled with the accent, the rest
/// sit on `panel_alt`. Returns the clicked option index, if any.
fn segmented(ui: &mut egui::Ui, t: &Tokens, options: &[&str], selected: usize) -> Option<usize> {
    let mut clicked = None;
    ui.horizontal_wrapped(|ui| {
        for (index, label) in options.iter().enumerate() {
            let is_selected = index == selected;
            let text_color = if is_selected { t.surface } else { t.muted };
            let button = egui::Button::new(
                egui::RichText::new(*label).size(t.text_caps).color(text_color),
            )
            .fill(if is_selected { t.accent } else { t.panel_alt })
            .stroke(egui::Stroke::new(
                1.0_f32,
                if is_selected { t.accent } else { t.line },
            ))
            .corner_radius(t.radius_control)
            .min_size(egui::vec2(0.0, 22.0));
            if ui.add(button).clicked() {
                clicked = Some(index);
            }
        }
    });
    clicked
}

/// Debug name of an egui key, normalised by [`HotkeyCombo`].
fn key_name(key: egui::Key) -> String {
    format!("{key:?}")
}

/// Consume a pressed key while a rebind is pending: `Esc` cancels, any other
/// key is captured and applied through [`apply_combo_change`].
fn capture_pending_key(ui: &egui::Ui, model: &mut SettingsModel) -> Option<Result<(), UiError>> {
    let action = model.pending_rebind?;
    let (escaped, pressed) = ui.input(|input| {
        let mut escaped = false;
        let mut pressed: Option<HotkeyCombo> = None;
        for event in &input.events {
            if let egui::Event::Key {
                key,
                pressed: true,
                modifiers,
                ..
            } = event
            {
                if *key == egui::Key::Escape {
                    escaped = true;
                } else if pressed.is_none() {
                    pressed = Some(HotkeyCombo::from_egui(&key_name(*key), modifiers));
                }
            }
        }
        (escaped, pressed)
    });
    if escaped {
        model.cancel_rebind();
        return None;
    }
    let combo = pressed?;
    if !combo.is_valid() {
        return None;
    }
    Some(apply_combo_change(model, action, combo))
}

/// Draw the two-column settings view. Returns `true` when any setting changed.
pub fn draw_settings(
    ui: &mut egui::Ui,
    t: &Tokens,
    model: &mut SettingsModel,
    state: &mut SettingsViewState,
) -> bool {
    if !state.synced {
        state.sync_from(model);
    }
    let mut changed = false;

    if let Some(result) = capture_pending_key(ui, model) {
        match result {
            Ok(()) => {
                state.hotkey_error = None;
                changed = true;
            }
            Err(err) => state.hotkey_error = Some(err.to_string()),
        }
    }

    ui.columns(2, |cols| {
        let (left_slice, right_slice) = cols.split_at_mut(1);
        let left = &mut left_slice[0];
        let right = &mut right_slice[0];

        // -- left column: prefs ---------------------------------------------
        chrome::section(left, t, "Search", |ui| {
            field_label(ui, t, "League");
            let mut leagues: Vec<String> = settings::LEAGUES
                .iter()
                .map(|league| (*league).to_owned())
                .collect();
            if !leagues.contains(&model.league) {
                leagues.push(model.league.clone());
            }
            let options: Vec<&str> = leagues.iter().map(String::as_str).collect();
            let selected = leagues
                .iter()
                .position(|league| *league == model.league)
                .unwrap_or(0);
            if let Some(index) = segmented(ui, t, &options, selected) {
                let value = leagues[index].clone();
                record(
                    state,
                    SettingField::League,
                    set_field(model, SettingField::League, &value),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::League));

            field_label(ui, t, "Price currency");
            let options: Vec<&str> = CURRENCY_OPTIONS.to_vec();
            let selected = options
                .iter()
                .position(|currency| *currency == model.price_currency)
                .unwrap_or(0);
            if let Some(index) = segmented(ui, t, &options, selected) {
                record(
                    state,
                    SettingField::PriceCurrency,
                    set_field(model, SettingField::PriceCurrency, options[index]),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::PriceCurrency));

            field_label(ui, t, "Seller status");
            let options: Vec<&str> = SELLER_STATUS_OPTIONS
                .iter()
                .map(|(_, label)| *label)
                .collect();
            let selected = SELLER_STATUS_OPTIONS
                .iter()
                .position(|(status, _)| *status == model.seller_status)
                .unwrap_or(0);
            if let Some(index) = segmented(ui, t, &options, selected) {
                record(
                    state,
                    SettingField::SellerStatus,
                    set_field(model, SettingField::SellerStatus, options[index]),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::SellerStatus));
        });

        chrome::section(left, t, "Appearance", |ui| {
            field_label(ui, t, "Theme");
            let options: Vec<&str> = ThemePref::ALL.iter().map(|theme| theme.label()).collect();
            let selected = ThemePref::ALL
                .iter()
                .position(|theme| *theme == model.theme)
                .unwrap_or(0);
            if let Some(index) = segmented(ui, t, &options, selected) {
                record(
                    state,
                    SettingField::Theme,
                    set_field(model, SettingField::Theme, options[index]),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::Theme));
        });

        // -- right column: hotkeys + simulator defaults ----------------------
        chrome::section(right, t, "Hotkeys", |ui| {
            let row_width = ui.available_width().max(120.0);
            for action in HotkeyAction::ALL {
                let pending = model.pending_rebind == Some(action);
                ui.horizontal(|ui| {
                    ui.set_min_width(row_width);
                    ui.add(
                        egui::Label::new(
                            egui::RichText::new(action.label())
                                .size(t.text_body)
                                .color(t.text),
                        )
                        .selectable(false),
                    );
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if pending {
                            let cancel = egui::Button::new(
                                egui::RichText::new("Cancel")
                                    .size(t.text_caps)
                                    .color(t.muted),
                            )
                            .frame(false);
                            if ui.add(cancel).clicked() {
                                model.cancel_rebind();
                            }
                            ui.add(
                                egui::Label::new(
                                    egui::RichText::new("press keys…")
                                        .size(t.text_body)
                                        .color(t.accent),
                                )
                                .selectable(false),
                            );
                        } else {
                            let label = model.binding_label(action);
                            let button = egui::Button::new(
                                egui::RichText::new(label)
                                    .size(t.text_body)
                                    .monospace()
                                    .color(t.text),
                            )
                            .fill(t.panel_alt)
                            .stroke(egui::Stroke::new(1.0_f32, t.line))
                            .corner_radius(t.radius_control);
                            if ui
                                .add(button)
                                .on_hover_text("Click, then press the new key combination")
                                .clicked()
                            {
                                model.begin_rebind(action);
                            }
                        }
                    });
                });
            }
            if let Some(message) = state.hotkey_error.as_deref() {
                inline_error(ui, t, message);
            } else if !model.status.is_empty() {
                chrome::status_line(ui, t, &model.status, StatusKind::Info);
            }
        });

        chrome::section(right, t, "Simulator defaults", |ui| {
            field_label(ui, t, "Trials");
            let trials = ui.add(
                egui::TextEdit::singleline(&mut state.trials_text)
                    .desired_width(110.0)
                    .hint_text("1000"),
            );
            if trials.changed() {
                let value = state.trials_text.clone();
                record(
                    state,
                    SettingField::Trials,
                    set_field(model, SettingField::Trials, &value),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::Trials));

            field_label(ui, t, "Seed");
            let seed = ui.add(
                egui::TextEdit::singleline(&mut state.seed_text)
                    .desired_width(110.0)
                    .hint_text("1"),
            );
            if seed.changed() {
                let value = state.seed_text.clone();
                record(
                    state,
                    SettingField::Seed,
                    set_field(model, SettingField::Seed, &value),
                    &mut changed,
                );
            }
            field_error(ui, t, state.error(SettingField::Seed));
        });
    });

    // -- reset to defaults: two-step button, never a popup -------------------
    ui.add_space(t.space_md);
    let armed = state.reset.is_armed(RESET_KEY);
    ui.horizontal(|ui| {
        let label = if armed {
            "Confirm reset"
        } else {
            "Reset to defaults"
        };
        let button = egui::Button::new(
            egui::RichText::new(label)
                .size(t.text_body)
                .color(if armed { t.danger } else { t.muted }),
        )
        .fill(t.panel)
        .stroke(egui::Stroke::new(
            1.0_f32,
            if armed { t.danger } else { t.line },
        ))
        .corner_radius(t.radius_control);
        if ui.add(button).clicked() && state.reset.press(RESET_KEY) {
            model.reset_defaults();
            state.errors.clear();
            state.hotkey_error = None;
            state.sync_from(model);
            changed = true;
        }
        if armed {
            ui.add(
                egui::Label::new(
                    egui::RichText::new("click again to confirm")
                        .size(t.text_caps)
                        .color(t.danger),
                )
                .selectable(false),
            );
        }
    });

    changed
}

// ---------------------------------------------------------------------------
// Command palette (Ctrl+K)
// ---------------------------------------------------------------------------

/// One palette command: label, icon and the [`UiAction`] it raises.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteEntry {
    /// Command label shown in the list.
    pub label: &'static str,
    /// Icon painted left of the label.
    pub icon: Icon,
    /// Action emitted when the command is picked.
    pub action: UiAction,
}

/// Every palette command, in default (empty query) order.
pub const PALETTE_ENTRIES: &[PaletteEntry] = &[
    PaletteEntry {
        label: "Price check",
        icon: Icon::Search,
        action: UiAction::ShowPriceCheck,
    },
    PaletteEntry {
        label: "Crafting",
        icon: Icon::Filter,
        action: UiAction::ShowCrafting,
    },
    PaletteEntry {
        label: "Watchlist",
        icon: Icon::Bell,
        action: UiAction::ShowWatchlist,
    },
    PaletteEntry {
        label: "Settings",
        icon: Icon::Settings,
        action: UiAction::ShowSettings,
    },
    PaletteEntry {
        label: "Toggle sticky",
        icon: Icon::Pin,
        action: UiAction::ToggleSticky,
    },
    PaletteEntry {
        label: "Refresh",
        icon: Icon::Refresh,
        action: UiAction::Refresh,
    },
    PaletteEntry {
        label: "Close overlay",
        icon: Icon::Close,
        action: UiAction::Close,
    },
];

/// The command chosen in the palette.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PaletteCommand {
    /// Label of the chosen command.
    pub label: String,
    /// Action to raise.
    pub action: UiAction,
}

/// Palette state: open flag, query text and highlighted row.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct PaletteState {
    /// Whether the palette is currently visible.
    pub open: bool,
    /// Search text typed into the palette.
    pub query: String,
    /// Highlighted row index into the ranked command list.
    pub highlighted: usize,
}

impl PaletteState {
    /// A closed palette.
    pub fn new() -> Self {
        Self::default()
    }

    /// Open with a fresh query and the first row highlighted.
    pub fn open(&mut self) {
        self.open = true;
        self.query.clear();
        self.highlighted = 0;
    }

    /// Close and clear the query.
    pub fn close(&mut self) {
        self.open = false;
        self.query.clear();
        self.highlighted = 0;
    }

    /// Open when closed, close when open.
    pub fn toggle(&mut self) {
        if self.open {
            self.close();
        } else {
            self.open();
        }
    }
}

/// Exact-prefix (or word-prefix) matches rank first, then substrings, then
/// subsequence matches; `None` when the query does not match.
fn match_tier(label: &str, query: &str) -> Option<u8> {
    let query = query.trim().to_ascii_lowercase();
    if query.is_empty() {
        return Some(3);
    }
    let label = label.to_ascii_lowercase();
    if label.starts_with(&query) {
        return Some(0);
    }
    if label.split_whitespace().any(|word| word.starts_with(&query)) {
        return Some(0);
    }
    if label.contains(&query) {
        return Some(1);
    }
    if is_subsequence(&label, &query) {
        return Some(2);
    }
    None
}

/// True when every character of `needle` appears in `haystack`, in order.
fn is_subsequence(haystack: &str, needle: &str) -> bool {
    let mut chars = haystack.chars();
    needle.chars().all(|n| chars.any(|h| h == n))
}

/// Commands matching `query`, ranked (exact/word prefixes first) and stable
/// within a tier.
fn filtered_entries(query: &str) -> Vec<&'static PaletteEntry> {
    let mut ranked: Vec<(u8, usize, &'static PaletteEntry)> = PALETTE_ENTRIES
        .iter()
        .enumerate()
        .filter_map(|(index, entry)| {
            match_tier(entry.label, query).map(|tier| (tier, index, entry))
        })
        .collect();
    ranked.sort_by_key(|(tier, index, _)| (*tier, *index));
    ranked.into_iter().map(|(_, _, entry)| entry).collect()
}

/// Ranked palette commands for `query` as `(label, icon)` pairs.
pub fn commands(query: &str) -> Vec<(String, Icon)> {
    filtered_entries(query)
        .into_iter()
        .map(|entry| (entry.label.to_owned(), entry.icon))
        .collect()
}

/// Resolve a ranked command index to a [`PaletteCommand`], bounds-checked.
pub fn palette_command(query: &str, index: usize) -> Option<PaletteCommand> {
    let entries = filtered_entries(query);
    let picked = pick(entries.len(), index)?;
    entries.get(picked).map(|entry| PaletteCommand {
        label: entry.label.to_owned(),
        action: entry.action.clone(),
    })
}

/// Step from the top of a list of `len` rows by `step`, wrapping around.
///
/// Returns `0` for an empty list. Used directly for "move from index 0", and
/// by [`step_highlight`] for relative moves from the current highlight.
pub fn move_highlight(len: usize, step: i32) -> usize {
    step_highlight(0, len, step)
}

/// Step `current` by `step` through `len` rows, wrapping at both ends and
/// clamping an out-of-range `current` back into the list first.
pub fn step_highlight(current: usize, len: usize, step: i32) -> usize {
    if len == 0 {
        return 0;
    }
    let start = current.min(len - 1) as i64;
    (start + step as i64).rem_euclid(len as i64) as usize
}

/// Bounds-check a highlighted index against `items` row count.
pub fn pick(items: usize, index: usize) -> Option<usize> {
    (index < items).then_some(index)
}

/// Skip transitions when reduced motion is requested (§6).
///
/// Set per context with [`set_reduced_motion`], or globally with the
/// `EXILIUM_REDUCED_MOTION=1` environment variable.
pub fn reduced_motion(ctx: &egui::Context) -> bool {
    if ctx
        .data(|data| data.get_temp::<bool>(egui::Id::new(REDUCED_MOTION_ID)))
        .unwrap_or(false)
    {
        return true;
    }
    matches!(
        std::env::var(REDUCED_MOTION_ENV).as_deref(),
        Ok("1") | Ok("true") | Ok("TRUE")
    )
}

/// Set the reduced-motion flag for `ctx` (also stored in egui temp data so it
/// is cleared with the context).
pub fn set_reduced_motion(ctx: &egui::Context, reduced: bool) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(REDUCED_MOTION_ID), reduced));
}

/// Draw the command palette as a centred overlay panel.
///
/// Handles `ArrowUp` / `ArrowDown` (wrapping), `Enter` (pick) and `Esc`
/// (close). Returns the picked command, if any, and closes the palette when a
/// command is picked or `Esc` is pressed. The panel fades in over
/// [`PALETTE_FADE_SECS`] unless [`reduced_motion`] is set.
pub fn palette_draw(
    ui: &mut egui::Ui,
    t: &Tokens,
    state: &mut PaletteState,
) -> Option<PaletteCommand> {
    if !state.open {
        return None;
    }
    let ctx = ui.ctx().clone();
    let entries = filtered_entries(&state.query);
    let len = entries.len();
    if state.highlighted >= len {
        state.highlighted = len.saturating_sub(1);
    }

    let (up, down, enter, escape) = ctx.input(|input| {
        (
            input.key_pressed(egui::Key::ArrowUp),
            input.key_pressed(egui::Key::ArrowDown),
            input.key_pressed(egui::Key::Enter),
            input.key_pressed(egui::Key::Escape),
        )
    });
    if escape {
        state.close();
        return None;
    }
    if down {
        state.highlighted = step_highlight(state.highlighted, len, 1);
    }
    if up {
        state.highlighted = step_highlight(state.highlighted, len, -1);
    }
    if enter {
        if let Some(index) = pick(len, state.highlighted) {
            let command = entries.get(index).map(|entry| PaletteCommand {
                label: entry.label.to_owned(),
                action: entry.action.clone(),
            });
            state.close();
            return command;
        }
    }

    let fade = if reduced_motion(&ctx) {
        1.0
    } else {
        ctx.animate_bool_with_time(
            egui::Id::new("views_watch_palette_fade"),
            true,
            PALETTE_FADE_SECS,
        )
    };
    let screen_width = ctx.screen_rect().width();
    let width = PALETTE_WIDTH.min((screen_width - 2.0 * t.space_lg).max(220.0));

    let mut query_changed = false;
    let mut clicked_row: Option<usize> = None;
    let input_id = egui::Id::new("views_watch_palette_input");

    egui::Area::new(egui::Id::new("views_watch_palette"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::CENTER_CENTER, egui::vec2(0.0, 0.0))
        .show(&ctx, |ui| {
            egui::Frame::new()
                .fill(t.panel.gamma_multiply(fade))
                .stroke(egui::Stroke::new(
                    1.0_f32,
                    t.line.gamma_multiply(fade.max(0.35)),
                ))
                .corner_radius(t.radius_panel)
                .inner_margin(egui::Margin::same(t.space_md as i8))
                .show(ui, |ui| {
                    ui.set_width(width);

                    // -- search field with Icon::Search ----------------------
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = t.space_sm;
                        let (icon_rect, _) = ui.allocate_exact_size(
                            egui::Vec2::splat(14.0),
                            egui::Sense::hover(),
                        );
                        icons::paint(
                            ui.painter(),
                            icon_rect.center(),
                            14.0,
                            Icon::Search,
                            t.muted.gamma_multiply(fade),
                        );
                        let response = ui.add(
                            egui::TextEdit::singleline(&mut state.query)
                                .id(input_id)
                                .frame(false)
                                .hint_text("Type a command")
                                .desired_width((width - 40.0).max(120.0))
                                .text_color(t.text.gamma_multiply(fade)),
                        );
                        if response.changed() {
                            query_changed = true;
                        }
                        if ctx.memory(|memory| memory.focused().is_none()) {
                            response.request_focus();
                        }
                    });

                    let (rule, _) = ui.allocate_exact_size(
                        egui::vec2(ui.available_width().max(0.0), 1.0),
                        egui::Sense::hover(),
                    );
                    ui.painter()
                        .rect_filled(rule, 0.0, t.line.gamma_multiply(fade));

                    // -- ranked command list ---------------------------------
                    if entries.is_empty() {
                        ui.add_space(t.space_xs);
                        ui.add(
                            egui::Label::new(
                                egui::RichText::new("No matching commands")
                                    .size(t.text_body)
                                    .color(t.muted.gamma_multiply(fade)),
                            )
                            .selectable(false),
                        );
                        return;
                    }
                    egui::ScrollArea::vertical()
                        .id_salt("views_watch_palette_list")
                        .max_height(PALETTE_LIST_HEIGHT)
                        .auto_shrink([false, true])
                        .show(ui, |ui| {
                            for (index, entry) in entries.iter().enumerate() {
                                let selected = index == state.highlighted;
                                let (rect, response) = ui.allocate_exact_size(
                                    egui::vec2(ui.available_width(), PALETTE_ROW_HEIGHT),
                                    egui::Sense::click(),
                                );
                                let painter = ui.painter();
                                if selected {
                                    painter.rect_filled(
                                        rect,
                                        t.radius_control,
                                        t.accent.gamma_multiply(0.18).gamma_multiply(fade),
                                    );
                                } else if response.hovered() {
                                    painter.rect_filled(
                                        rect,
                                        t.radius_control,
                                        t.panel_alt.gamma_multiply(fade),
                                    );
                                }
                                let icon_color = if selected { t.accent } else { t.muted };
                                icons::paint(
                                    painter,
                                    egui::pos2(rect.left() + t.space_sm + 7.0, rect.center().y),
                                    14.0,
                                    entry.icon,
                                    icon_color.gamma_multiply(fade),
                                );
                                let text_color = if selected { t.text } else { t.muted };
                                painter.text(
                                    egui::pos2(
                                        rect.left() + t.space_sm + 14.0 + t.space_md,
                                        rect.center().y,
                                    ),
                                    egui::Align2::LEFT_CENTER,
                                    entry.label,
                                    egui::FontId::proportional(t.text_body),
                                    text_color.gamma_multiply(fade),
                                );
                                if response.hovered() && !selected {
                                    state.highlighted = index;
                                }
                                if response.clicked() {
                                    clicked_row = Some(index);
                                }
                                response.widget_info(|| {
                                    egui::WidgetInfo::selected(
                                        egui::WidgetType::Button,
                                        true,
                                        selected,
                                        entry.label,
                                    )
                                });
                            }
                        });
                });
        });

    if query_changed {
        state.highlighted = 0;
    }
    if let Some(index) = clicked_row {
        if let Some(picked) = pick(len, index) {
            let command = entries.get(picked).map(|entry| PaletteCommand {
                label: entry.label.to_owned(),
                action: entry.action.clone(),
            });
            state.close();
            return command;
        }
    }
    None
}

// ---------------------------------------------------------------------------
// Tests
// ---------------------------------------------------------------------------

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{ListingStatus, ListingView};
    use crate::watchlist::WatchlistModel;
    use exilium_data::SellerStatus;

    fn tokens() -> Tokens {
        Tokens::dark()
    }

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(900.0, 640.0),
            )),
            ..Default::default()
        }
    }

    fn headless<R>(run: impl FnOnce(&mut egui::Ui) -> R) -> R {
        let ctx = egui::Context::default();
        let mut run = Some(run);
        let mut out = None;
        let _ = ctx.run(input(), |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| {
                if let Some(run) = run.take() {
                    out = Some(run(ui));
                }
            });
        });
        out.expect("closure ran")
    }

    fn frame(ctx: &egui::Context, events: Vec<egui::Event>, mut run: impl FnMut(&mut egui::Ui)) {
        let mut raw = input();
        raw.events = events;
        let _ = ctx.run(raw, |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| run(ui));
        });
    }

    fn prefs() -> QueryPrefs {
        QueryPrefs {
            league: "Standard".to_owned(),
            price_currency: "chaos".to_owned(),
            seller_status: SellerStatus::Any,
        }
    }

    fn listing(price: f64, seller: &str) -> ListingView {
        ListingView::new("id", price, "chaos", seller, ListingStatus::Online)
    }

    fn key_event(key: egui::Key, modifiers: egui::Modifiers) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }
    }

    // -- pure helpers -------------------------------------------------------

    #[test]
    fn relative_boundaries() {
        assert_eq!(relative(0), "just now");
        assert_eq!(relative(59), "just now");
        assert_eq!(relative(60), "1m ago");
        assert_eq!(relative(3_599), "59m ago");
        assert_eq!(relative(3_600), "1h ago");
        assert_eq!(relative(86_399), "23h ago");
        assert_eq!(relative(86_400), "1d ago");
        assert_eq!(relative(172_800), "2d ago");
    }

    #[test]
    fn combo_parse_and_format_roundtrip() {
        for text in ["Ctrl+D", "Ctrl+Alt+D", "Shift+Space", "Alt+W", "F5"] {
            let combo = HotkeyCombo::parse(text).expect("valid literal");
            assert_eq!(combo.label(), text);
            assert_eq!(HotkeyCombo::parse(&combo.label()).as_ref(), Some(&combo));
        }
        let mut model = SettingsModel::default();
        apply_combo_change(&mut model, HotkeyAction::Hideout, HotkeyCombo::parse("Ctrl+Shift+W").unwrap())
            .unwrap();
        assert_eq!(
            model.binding_label(HotkeyAction::Hideout),
            "Ctrl+Shift+W"
        );
    }

    #[test]
    fn ranking_puts_exact_and_prefix_matches_first() {
        let all = commands("");
        assert_eq!(all.len(), PALETTE_ENTRIES.len());

        let watch = commands("watch");
        assert_eq!(watch.first().map(|(label, _)| label.as_str()), Some("Watchlist"));
        assert_eq!(watch[0].1, Icon::Bell);

        // Prefix beats substring even when the substring entry appears earlier.
        let ranked = commands("se");
        assert_eq!(ranked.first().map(|(label, _)| label.as_str()), Some("Settings"));
        assert!(ranked.iter().any(|(label, _)| label == "Close overlay"));

        // Fuzzy subsequence still matches, and unknown queries match nothing.
        assert!(commands("wtl").iter().any(|(label, _)| label == "Watchlist"));
        assert!(commands("zzzz").is_empty());
    }

    #[test]
    fn move_highlight_wraps_in_both_directions() {
        assert_eq!(move_highlight(3, 1), 1);
        assert_eq!(move_highlight(3, -1), 2);
        assert_eq!(move_highlight(3, 3), 0);
        assert_eq!(move_highlight(3, -3), 0);
        assert_eq!(move_highlight(0, 1), 0);
        assert_eq!(move_highlight(0, -1), 0);
        assert_eq!(step_highlight(2, 3, 1), 0);
        assert_eq!(step_highlight(0, 3, -1), 2);
        assert_eq!(step_highlight(9, 3, 1), 0);
    }

    #[test]
    fn pick_bounds() {
        assert_eq!(pick(3, 0), Some(0));
        assert_eq!(pick(3, 2), Some(2));
        assert_eq!(pick(3, 3), None);
        assert_eq!(pick(0, 0), None);
        assert_eq!(palette_command("watch", 0).map(|c| c.label), Some("Watchlist".to_owned()));
        assert_eq!(palette_command("watch", 9), None);
    }

    #[test]
    fn apply_combo_change_accepts_valid_and_rejects_duplicate_or_invalid() {
        let mut model = SettingsModel::default();
        apply_combo_change(
            &mut model,
            HotkeyAction::OpenSettings,
            HotkeyCombo::parse("Ctrl+K").unwrap(),
        )
        .unwrap();
        assert_eq!(model.binding_label(HotkeyAction::OpenSettings), "Ctrl+K");

        // Duplicate of another action is rejected and the old binding kept.
        let err = apply_combo_change(
            &mut model,
            HotkeyAction::OpenSettings,
            HotkeyCombo::parse("Ctrl+D").unwrap(),
        )
        .unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
        assert_eq!(model.binding_label(HotkeyAction::OpenSettings), "Ctrl+K");
        assert_eq!(model.binding_label(HotkeyAction::PriceCheck), "Ctrl+D");

        // Modifier-only / empty key is rejected.
        let err = apply_combo_change(&mut model, HotkeyAction::Hideout, HotkeyCombo::new(""))
            .unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
    }

    #[test]
    fn set_field_validates_each_field() {
        let mut model = SettingsModel::default();
        assert!(set_field(&mut model, SettingField::League, "Hardcore").is_ok());
        assert_eq!(model.league, "Hardcore");
        assert!(set_field(&mut model, SettingField::League, "  ").is_err());

        assert!(set_field(&mut model, SettingField::PriceCurrency, "divine").is_ok());
        assert_eq!(model.price_currency, "divine");
        assert!(set_field(&mut model, SettingField::PriceCurrency, "mirror").is_err());
        assert_eq!(model.price_currency, "divine");

        assert!(set_field(&mut model, SettingField::SellerStatus, "Online in league").is_ok());
        assert_eq!(model.seller_status, SellerStatus::OnlineInLeague);
        assert!(set_field(&mut model, SettingField::SellerStatus, "nobody").is_err());

        assert!(set_field(&mut model, SettingField::Theme, "dark").is_ok());
        assert_eq!(model.theme, ThemePref::Dark);
        assert!(set_field(&mut model, SettingField::Theme, "neon").is_err());
        assert_eq!(model.theme, ThemePref::Dark);

        assert!(set_field(&mut model, SettingField::Trials, "250").is_ok());
        assert_eq!(model.simulate_trials, 250);
        assert!(set_field(&mut model, SettingField::Trials, "-5").is_err());
        assert!(set_field(&mut model, SettingField::Trials, "0").is_err());
        assert_eq!(model.simulate_trials, 250);

        assert!(set_field(&mut model, SettingField::Seed, "42").is_ok());
        assert_eq!(model.simulate_seed, 42);
        assert!(set_field(&mut model, SettingField::Seed, "NaN").is_err());
        assert!(set_field(&mut model, SettingField::Seed, "-1").is_err());
        assert_eq!(model.simulate_seed, 42);
    }

    #[test]
    fn scroll_target_maps_feed_order_to_storage() {
        let mut model = WatchlistModel::new();
        model.add_query("belt", exilium_data::TradeQuery::from_item(&crate::test_support::rare_item()), Some(100.0));
        let id = model.items[0].id.clone();
        for (price, now) in [(90.0, "t1"), (80.0, "t2"), (70.0, "t3")] {
            model.apply_results(&id, &[listing(price, "seller")], now);
        }
        assert_eq!(model.alerts.len(), 3);
        let alerts = &model.alerts;

        // Feed index 0 is the newest alert, which is the last stored.
        assert_eq!(scroll_target(alerts, 0), Some(2));
        assert_eq!(scroll_target(alerts, 1), Some(1));
        assert_eq!(scroll_target(alerts, 2), Some(0));
        assert_eq!(scroll_target(alerts, 3), None);
        assert_eq!(scroll_target(&[], 0), None);

        assert_eq!(scroll_target(alerts, 0).and_then(|i| watch_index_for_alert(&model.items, &alerts[i])), Some(0));
        assert_eq!(watch_index_for_alert(&model.items, &alerts[0]), Some(0));
    }

    #[test]
    fn two_step_confirm_fires_only_on_second_press() {
        let mut confirm = TwoStep::new();
        assert!(!confirm.is_armed("w1"));
        assert!(!confirm.press("w1"));
        assert!(confirm.is_armed("w1"));
        assert!(confirm.press("w1"));
        assert!(!confirm.is_armed("w1"));
        // Fired state resets: a third press arms again.
        assert!(!confirm.press("w1"));
        // Pressing a different key re-arms that key without firing.
        assert!(!confirm.press("w2"));
        assert_eq!(confirm.armed_key(), Some("w2"));
        assert!(confirm.press("w2"));
        confirm.press("w3");
        confirm.cancel();
        assert_eq!(confirm.armed_key(), None);
    }

    #[test]
    fn parse_ceiling_accepts_empty_and_positive_numbers() {
        assert_eq!(parse_ceiling("").unwrap(), None);
        assert_eq!(parse_ceiling("  ").unwrap(), None);
        assert_eq!(parse_ceiling("12.5").unwrap(), Some(12.5));
        assert!(parse_ceiling("-1").is_err());
        assert!(parse_ceiling("0").is_err());
        assert!(parse_ceiling("NaN").is_err());
        assert!(parse_ceiling("abc").is_err());
    }

    #[test]
    fn state_label_and_color_track_poll_state() {
        let t = tokens();
        let mut model = WatchlistModel::new();
        model.add_query("belt", exilium_data::TradeQuery::from_item(&crate::test_support::rare_item()), None);
        let id = model.items[0].id.clone();

        assert_eq!(state_label(&model.items[0]), "not polled");
        assert_eq!(state_color(&t, &model.items[0]), t.info);

        model.apply_results(&id, &[listing(10.0, "s")], "t1");
        assert_eq!(state_label(&model.items[0]), "polled");
        assert_eq!(state_color(&t, &model.items[0]), t.success);

        model.set_enabled(&id, false);
        assert_eq!(state_label(&model.items[0]), "disabled");
        assert_eq!(state_color(&t, &model.items[0]), t.muted);
    }

    // -- watch view ---------------------------------------------------------

    #[test]
    fn watch_view_draws_table_and_alerts_headlessly() {
        let t = tokens();
        let item = crate::test_support::rare_item();
        let mut model = WatchlistModel::new();
        let id = model.add_from_item(&item, &prefs(), Some(50.0)).id.clone();
        model.apply_results(&id, &[listing(42.0, "someone")], "t1");

        let ctx = egui::Context::default();
        let mut state = WatchViewState::new();
        let mut last = WatchIntent::default();
        for _ in 0..2 {
            let mut raw = input();
            raw.events = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    last = draw_watch(
                        ui,
                        &t,
                        &mut model,
                        &mut state,
                        Some(&item),
                        &prefs(),
                    );
                });
            });
        }
        assert!(last.added.is_none());
        assert!(last.scrolled_to.is_none());
        assert_eq!(model.items.len(), 1);
    }

    #[test]
    fn watch_view_empty_states_draw_headlessly() {
        let t = tokens();
        let mut model = WatchlistModel::new();
        let mut state = WatchViewState::new();
        let _: WatchIntent = headless(|ui| {
            draw_watch(ui, &t, &mut model, &mut state, None, &prefs())
        });
        assert!(model.items.is_empty());
        assert!(model.alerts.is_empty());
    }

    #[test]
    fn watch_view_alert_click_scrolls_to_the_watch() {
        let t = tokens();
        let item = crate::test_support::rare_item();
        let mut model = WatchlistModel::new();
        let id = model.add_from_item(&item, &prefs(), Some(50.0)).id.clone();
        model.apply_results(&id, &[listing(42.0, "someone")], "t1");
        let mut state = WatchViewState::new();
        // Simulate the click side effect the feed records.
        state.scroll_to = scroll_target(&model.alerts, 0)
            .and_then(|i| watch_index_for_alert(&model.items, &model.alerts[i]));
        assert_eq!(state.scroll_to, Some(0));
        let _: WatchIntent = headless(|ui| {
            draw_watch(ui, &t, &mut model, &mut state, Some(&item), &prefs())
        });
        // The scroll request is consumed once the row has been drawn.
        assert_eq!(state.scroll_to, None);
    }

    // -- settings view ------------------------------------------------------

    #[test]
    fn settings_view_draws_headlessly() {
        let t = tokens();
        let mut model = SettingsModel::default();
        let mut state = SettingsViewState::new();
        let ctx = egui::Context::default();
        for _ in 0..2 {
            let mut raw = input();
            raw.events = Vec::new();
            let _ = ctx.run(raw, |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let _ = draw_settings(ui, &t, &mut model, &mut state);
                });
            });
        }
        assert!(state.error(SettingField::Trials).is_none());

        // Capture state draws, including the pending rebind row.
        model.begin_rebind(HotkeyAction::PriceCheck);
        frame(&ctx, Vec::new(), |ui| {
            let _ = draw_settings(ui, &t, &mut model, &mut state);
        });

        // Pressing Ctrl+K while capturing rebinds rather than closing.
        model.begin_rebind(HotkeyAction::OpenSettings);
        frame(
            &ctx,
            vec![key_event(egui::Key::K, egui::Modifiers::CTRL)],
            |ui| {
                let _ = draw_settings(ui, &t, &mut model, &mut state);
            },
        );
        assert_eq!(model.binding_label(HotkeyAction::OpenSettings), "Ctrl+K");

        // Escape cancels capture.
        model.begin_rebind(HotkeyAction::OpenSettings);
        frame(&ctx, vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)], |ui| {
            let _ = draw_settings(ui, &t, &mut model, &mut state);
        });
        assert_eq!(model.pending_rebind, None);
    }

    #[test]
    fn settings_inline_errors_are_stored_on_invalid_input() {
        let mut state = SettingsViewState::new();
        let mut changed = false;
        let mut model = SettingsModel::default();
        record(
            &mut state,
            SettingField::Trials,
            set_field(&mut model, SettingField::Trials, "-4"),
            &mut changed,
        );
        assert!(!changed);
        assert!(state.error(SettingField::Trials).is_some());
        record(
            &mut state,
            SettingField::Trials,
            set_field(&mut model, SettingField::Trials, "10"),
            &mut changed,
        );
        assert!(changed);
        assert!(state.error(SettingField::Trials).is_none());
    }

    // -- command palette ----------------------------------------------------

    #[test]
    fn palette_draws_open_empty_query_and_no_matches() {
        let t = tokens();
        let ctx = egui::Context::default();
        let mut state = PaletteState::new();
        assert!(palette_draw_state_closed_check(&ctx, &t, &mut state));

        state.open();
        for _ in 0..2 {
            frame(&ctx, Vec::new(), |ui| {
                let picked = palette_draw(ui, &t, &mut state);
                assert!(picked.is_none());
            });
        }
        assert!(state.open);

        // No matches still draws the empty result line.
        state.query = "zzzz".to_owned();
        frame(&ctx, Vec::new(), |ui| {
            let _ = palette_draw(ui, &t, &mut state);
        });
        assert!(state.open);

        // Enter picks the highlighted command and closes the palette.
        state.query.clear();
        state.highlighted = 2;
        let mut picked = None;
        frame(&ctx, vec![key_event(egui::Key::Enter, egui::Modifiers::NONE)], |ui| {
            picked = palette_draw(ui, &t, &mut state);
        });
        assert_eq!(picked.map(|c| c.label), Some("Watchlist".to_owned()));
        assert!(!state.open);
    }

    fn palette_draw_state_closed_check(
        ctx: &egui::Context,
        t: &Tokens,
        state: &mut PaletteState,
    ) -> bool {
        let mut any = false;
        frame(ctx, Vec::new(), |ui| {
            any = palette_draw(ui, t, state).is_some();
        });
        !any && !state.open
    }

    #[test]
    fn palette_escape_closes_and_arrow_keys_wrap() {
        let t = tokens();
        let ctx = egui::Context::default();
        let mut state = PaletteState::new();
        state.open();
        state.highlighted = 0;
        frame(&ctx, vec![key_event(egui::Key::ArrowUp, egui::Modifiers::NONE)], |ui| {
            let _ = palette_draw(ui, &t, &mut state);
        });
        assert_eq!(state.highlighted, PALETTE_ENTRIES.len() - 1);
        frame(&ctx, vec![key_event(egui::Key::ArrowDown, egui::Modifiers::NONE)], |ui| {
            let _ = palette_draw(ui, &t, &mut state);
        });
        assert_eq!(state.highlighted, 0);

        frame(&ctx, vec![key_event(egui::Key::Escape, egui::Modifiers::NONE)], |ui| {
            let _ = palette_draw(ui, &t, &mut state);
        });
        assert!(!state.open);
        assert!(state.query.is_empty());
    }

    #[test]
    fn reduced_motion_flag_skips_the_transition() {
        let ctx = egui::Context::default();
        assert!(!reduced_motion(&ctx));
        set_reduced_motion(&ctx, true);
        assert!(reduced_motion(&ctx));
        set_reduced_motion(&ctx, false);
        assert!(!reduced_motion(&ctx));
    }
}
