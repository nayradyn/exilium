//! Watchlist and price alerts.
//!
//! A watch item is a saved trade query plus an optional price ceiling. The app
//! polls due items through the trade worker at a fixed interval; when a listing
//! lands at or below the ceiling **and** cheaper than the last observed price, an
//! [`Alert`] is recorded. Everything here is pure data + logic (no IO, no egui
//! in the model), so the app can persist it as JSON and the tests can drive it.

use serde::{Deserialize, Serialize};

use exilium_data::{Item, TradeQuery};

use crate::facade::ListingView;
use crate::settings::QueryPrefs;

/// One watched query.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct WatchItem {
    pub id: String,
    pub label: String,
    pub query: TradeQuery,
    /// Alert when the cheapest listing is at or below this price (None = any).
    pub max_price: Option<f64>,
    /// Currency the ceiling is expressed in.
    pub currency: String,
    /// Cheapest price seen on the previous poll.
    pub last_cheapest: Option<f64>,
    /// Human-readable timestamp of the previous poll.
    pub last_checked: Option<String>,
    pub enabled: bool,
}

/// One alert raised by a poll.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Alert {
    pub watch_id: String,
    pub label: String,
    pub price: f64,
    pub currency: String,
    pub seller: String,
    pub note: String,
}

/// Watchlist state, serialisable as `watchlist.json`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WatchlistModel {
    pub items: Vec<WatchItem>,
    pub alerts: Vec<Alert>,
    /// Poll interval in seconds.
    pub interval_secs: u64,
    /// Set by any mutation; the app clears it after saving to disk.
    #[serde(skip)]
    pub dirty: bool,
    next_id: u64,
}

impl Default for WatchlistModel {
    fn default() -> Self {
        Self {
            items: Vec::new(),
            alerts: Vec::new(),
            interval_secs: 300,
            dirty: false,
            next_id: 1,
        }
    }
}

impl WatchlistModel {
    pub fn new() -> Self {
        Self::default()
    }

    fn next_id(&mut self) -> String {
        let id = format!("w{}", self.next_id);
        self.next_id += 1;
        id
    }

    /// Add the current item as a watch (query derived from the item and the
    /// user's search preferences).
    pub fn add_from_item(
        &mut self,
        item: &Item,
        prefs: &QueryPrefs,
        max_price: Option<f64>,
    ) -> &WatchItem {
        let mut query = TradeQuery::from_item(item);
        query.league = prefs.league.clone();
        query.price_currency = prefs.price_currency.clone();
        query.status = prefs.seller_status;
        let label = format!("{} (ilvl {})", crate::price_check::prettify_base(&item.base), item.ilvl);
        let id = self.next_id();
        self.items.push(WatchItem {
            id,
            label,
            query,
            max_price,
            currency: prefs.price_currency.clone(),
            last_cheapest: None,
            last_checked: None,
            enabled: true,
        });
        self.dirty = true;
        self.items.last().expect("just pushed")
    }

    /// Add a watch from an explicit query (used by tests and the CLI).
    pub fn add_query(
        &mut self,
        label: impl Into<String>,
        query: TradeQuery,
        max_price: Option<f64>,
    ) -> &WatchItem {
        let id = self.next_id();
        self.items.push(WatchItem {
            id,
            label: label.into(),
            currency: query.price_currency.clone(),
            query,
            max_price,
            last_cheapest: None,
            last_checked: None,
            enabled: true,
        });
        self.dirty = true;
        self.items.last().expect("just pushed")
    }

    pub fn remove(&mut self, id: &str) -> bool {
        let before = self.items.len();
        self.items.retain(|w| w.id != id);
        let removed = self.items.len() != before;
        if removed {
            self.alerts.retain(|a| a.watch_id != id);
            self.dirty = true;
        }
        removed
    }

    pub fn set_enabled(&mut self, id: &str, enabled: bool) -> bool {
        if let Some(item) = self.items.iter_mut().find(|w| w.id == id) {
            item.enabled = enabled;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    pub fn set_max_price(&mut self, id: &str, max_price: Option<f64>) -> bool {
        if let Some(item) = self.items.iter_mut().find(|w| w.id == id) {
            item.max_price = max_price;
            self.dirty = true;
            true
        } else {
            false
        }
    }

    /// Watch items that should be polled now.
    pub fn enabled_items(&self) -> impl Iterator<Item = &WatchItem> {
        self.items.iter().filter(|w| w.enabled)
    }

    pub fn clear_alerts(&mut self) {
        self.alerts.clear();
    }

    pub fn mark_saved(&mut self) {
        self.dirty = false;
    }

    /// Feed one poll result back into the model. Returns the alert it raised,
    /// if any: the cheapest listing must satisfy the ceiling and beat the last
    /// observed price.
    pub fn apply_results(
        &mut self,
        watch_id: &str,
        listings: &[ListingView],
        now: impl Into<String>,
    ) -> Option<Alert> {
        let now = now.into();
        let cheapest = listings
            .iter()
            .filter(|l| l.price > 0.0)
            .min_by(|a, b| a.price.total_cmp(&b.price))?;
        let Some(watch) = self.items.iter_mut().find(|w| w.id == watch_id) else {
            return None;
        };
        let previous = watch.last_cheapest;
        watch.last_cheapest = Some(cheapest.price);
        watch.last_checked = Some(now.clone());
        self.dirty = true;

        let under_ceiling = watch.max_price.map_or(true, |max| cheapest.price <= max);
        let cheaper_than_before = previous.map_or(true, |prev| cheapest.price < prev);
        if !(under_ceiling && cheaper_than_before) {
            return None;
        }
        let alert = Alert {
            watch_id: watch.id.clone(),
            label: watch.label.clone(),
            price: cheapest.price,
            currency: cheapest.currency.clone(),
            seller: cheapest.seller.clone(),
            note: match previous {
                Some(prev) => format!("new low: {} -> {} (was {prev})", cheapest.price, cheapest.price),
                None => "first listing at or below the target".to_owned(),
            },
        };
        self.alerts.push(alert.clone());
        if self.alerts.len() > 50 {
            self.alerts.remove(0);
        }
        Some(alert)
    }
}

/// Renderer for the watchlist window.
#[derive(Debug, Default)]
pub struct WatchlistWindow {
    pub max_price_input: String,
}

impl WatchlistWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw the window. Mutations happen directly on the model; the returned
    /// actions are navigation intents only.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        model: &mut WatchlistModel,
        current_item: Option<&Item>,
        prefs: &QueryPrefs,
    ) -> Vec<crate::actions::UiAction> {
        let mut actions = Vec::new();
        egui::Window::new("Exilium — Watchlist")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size([620.0, 420.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new("Watchlist").strong());
                    if ui.button("Back").clicked() {
                        actions.push(crate::actions::UiAction::ShowPriceCheck);
                    }
                    if ui.small_button("hide").clicked() {
                        actions.push(crate::actions::UiAction::Close);
                    }
                });

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label("Max price:");
                    ui.add(
                        egui::TextEdit::singleline(&mut self.max_price_input)
                            .desired_width(70.0)
                            .hint_text("any"),
                    );
                    let has_item = current_item.is_some();
                    if ui
                        .add_enabled(has_item, egui::Button::new("Watch current item"))
                        .on_disabled_hover_text("price-check an item first")
                        .clicked()
                    {
                        let max = self.max_price_input.trim().parse::<f64>().ok();
                        if let Some(item) = current_item {
                            model.add_from_item(item, prefs, max);
                            self.max_price_input.clear();
                        }
                    }
                    ui.label(
                        egui::RichText::new(format!(
                            "poll every {}s · {} watched",
                            model.interval_secs,
                            model.items.len()
                        ))
                        .small(),
                    );
                });

                ui.separator();
                if model.items.is_empty() {
                    ui.label("Nothing watched yet. Price-check an item, then add it here.");
                }
                let mut remove: Option<String> = None;
                egui::ScrollArea::vertical()
                    .max_height(220.0)
                    .show(ui, |ui| {
                        for watch in model.items.iter_mut() {
                            ui.horizontal(|ui| {
                                let mut enabled = watch.enabled;
                                if ui.checkbox(&mut enabled, "").changed() {
                                    watch.enabled = enabled;
                                    model.dirty = true;
                                }
                                ui.label(egui::RichText::new(&watch.label).strong());
                                ui.label(
                                    egui::RichText::new(match watch.last_cheapest {
                                        Some(p) => format!("last {p:.1} {}", watch.currency),
                                        None => "not polled yet".to_owned(),
                                    })
                                    .small(),
                                );
                                if let Some(max) = watch.max_price {
                                    ui.label(egui::RichText::new(format!("≤ {max:.1}")).small());
                                }
                                if ui.small_button("remove").clicked() {
                                    remove = Some(watch.id.clone());
                                }
                            });
                        }
                    });
                if let Some(id) = remove {
                    model.remove(&id);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(format!("Alerts ({})", model.alerts.len())).strong());
                    if ui.small_button("clear").clicked() {
                        model.clear_alerts();
                    }
                });
                for alert in model.alerts.iter().rev().take(10) {
                    ui.label(
                        egui::RichText::new(format!(
                            "{} — {} {} from {} ({})",
                            alert.label, alert.price, alert.currency, alert.seller, alert.note
                        ))
                        .small(),
                    );
                }
            });
        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::ListingStatus;

    fn listing(price: f64, seller: &str) -> ListingView {
        ListingView::new("id", price, "chaos", seller, ListingStatus::Online)
    }

    fn prefs() -> QueryPrefs {
        QueryPrefs {
            league: "Standard".into(),
            price_currency: "chaos".into(),
            seller_status: exilium_data::SellerStatus::Any,
        }
    }

    #[test]
    fn add_from_item_builds_query_and_label() {
        let mut model = WatchlistModel::new();
        let item = crate::test_support::rare_item();
        let watch = model.add_from_item(&item, &prefs(), Some(50.0));
        assert_eq!(watch.label, "Ornate Belt (ilvl 68)");
        assert_eq!(watch.query.rarity, Some(exilium_data::Rarity::Rare));
        assert_eq!(watch.query.league, "Standard");
        assert_eq!(watch.max_price, Some(50.0));
        assert!(model.dirty);
        assert_eq!(model.items.len(), 1);
    }

    #[test]
    fn alerts_fire_on_ceiling_and_new_low_only() {
        let mut model = WatchlistModel::new();
        model.add_query("belt", TradeQuery::from_item(&crate::test_support::rare_item()), Some(100.0));
        let id = model.items[0].id.clone();

        // First poll under the ceiling -> alert.
        assert!(model.apply_results(&id, &[listing(80.0, "a"), listing(95.0, "b")], "t1").is_some());
        assert_eq!(model.items[0].last_cheapest, Some(80.0));
        // Same price again -> no alert.
        assert!(model.apply_results(&id, &[listing(80.0, "a")], "t2").is_none());
        // Cheaper -> alert.
        assert!(model.apply_results(&id, &[listing(70.0, "c")], "t3").is_some());
        // Above the ceiling -> no alert even though it is "new".
        assert!(model.apply_results(&id, &[listing(120.0, "d")], "t4").is_none());
        // Empty results -> no update, no alert.
        assert!(model.apply_results(&id, &[], "t5").is_none());
        assert_eq!(model.alerts.len(), 2);
        assert_eq!(model.alerts[1].price, 70.0);
    }

    #[test]
    fn remove_drops_item_and_its_alerts() {
        let mut model = WatchlistModel::new();
        model.add_query("belt", TradeQuery::from_item(&crate::test_support::rare_item()), None);
        let id = model.items[0].id.clone();
        model.apply_results(&id, &[listing(10.0, "a")], "t");
        assert_eq!(model.alerts.len(), 1);
        assert!(model.remove(&id));
        assert!(model.items.is_empty());
        assert!(model.alerts.is_empty());
        assert!(!model.remove(&id));
    }

    #[test]
    fn toggle_and_ceiling_edits_mark_dirty() {
        let mut model = WatchlistModel::new();
        model.add_query("belt", TradeQuery::from_item(&crate::test_support::rare_item()), None);
        let id = model.items[0].id.clone();
        model.mark_saved();
        assert!(!model.dirty);
        assert!(model.set_enabled(&id, false));
        assert!(model.dirty);
        assert_eq!(model.enabled_items().count(), 0);
        assert!(model.set_max_price(&id, Some(5.0)));
        assert!(!model.set_enabled("missing", true));
    }

    #[test]
    fn serde_roundtrip_skips_dirty_flag() {
        let mut model = WatchlistModel::new();
        model.add_query("belt", TradeQuery::from_item(&crate::test_support::rare_item()), Some(3.0));
        let json = serde_json::to_string(&model).unwrap();
        let back: WatchlistModel = serde_json::from_str(&json).unwrap();
        assert_eq!(back.items.len(), 1);
        assert!(!back.dirty);
        assert_eq!(back.interval_secs, model.interval_secs);
    }

    #[test]
    fn window_draws_headlessly() {
        let ctx = egui::Context::default();
        let mut model = WatchlistModel::new();
        model.add_query("belt", TradeQuery::from_item(&crate::test_support::rare_item()), None);
        let mut window = WatchlistWindow::new();
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1200.0, 800.0))),
            ..Default::default()
        };
        let item = crate::test_support::rare_item();
        for _ in 0..2 {
            let mut actions = Vec::new();
            let _ = ctx.run(input.clone(), |ctx| {
                actions = window.draw(ctx, &mut model, Some(&item), &prefs());
            });
            assert!(actions.is_empty());
        }
    }
}
