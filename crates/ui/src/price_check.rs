//! Price-check window: item header, results table (price / currency / seller /
//! status), whisper/wiki actions and the sticky toggle.
//!
//! [`PriceCheckModel`] holds all logic (query prefill, search, sorting,
//! selection, history) and is unit-tested headlessly; [`PriceCheckWindow::draw`]
//! only renders widgets.

use x2_data::{Item, Rarity, TradeQuery};

use crate::actions::UiAction;
use crate::facade::{format_price, HistoryPoint, ListingView, TradeBackend, UiError};
use crate::settings::{QueryPrefs, SettingsModel};

/// `"ornate_belt"` -> `"Ornate Belt"`.
pub fn prettify_base(base_id: &str) -> String {
    base_id
        .split(['_', ' '])
        .filter(|word| !word.is_empty())
        .map(|word| {
            let mut chars = word.chars();
            match chars.next() {
                Some(first) => format!("{}{}", first.to_uppercase(), chars.as_str()),
                None => String::new(),
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Wiki lookup URL for a base id (poe2db, English names).
pub fn wiki_url(base_id: &str) -> String {
    format!(
        "https://poe2db.tw/us/{}",
        prettify_base(base_id).replace(' ', "_")
    )
}

/// Derived header text for the checked item.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemHeaderView {
    pub name: String,
    pub base_id: String,
    pub rarity: Rarity,
    pub ilvl: u16,
    pub quality: u8,
    pub mod_count: usize,
    pub socket_count: usize,
    pub badges: Vec<String>,
}

impl ItemHeaderView {
    pub fn from_item(item: &Item) -> Self {
        let mut badges = Vec::new();
        if item.flags.corrupted {
            badges.push("Corrupted".to_owned());
        }
        if item.flags.mirrored {
            badges.push("Mirrored".to_owned());
        }
        if item.flags.synthesized {
            badges.push("Synthesized".to_owned());
        }
        if item.flags.fractured {
            badges.push("Fractured".to_owned());
        }
        if let Some(influenced) = &item.flags.influenced {
            badges.push(format!("{influenced} influenced"));
        }
        let socket_count: usize = item.sockets.iter().map(Vec::len).sum();
        Self {
            name: prettify_base(&item.base),
            base_id: item.base.clone(),
            rarity: item.rarity,
            ilvl: item.ilvl,
            quality: item.quality,
            mod_count: item.mods.len(),
            socket_count,
            badges,
        }
    }

    pub fn rarity_label(&self) -> &'static str {
        rarity_label(self.rarity)
    }

    pub fn summary(&self) -> String {
        let mut text = format!(
            "{} • ilvl {} • {}% quality • {} mod{}",
            self.rarity_label(),
            self.ilvl,
            self.quality,
            self.mod_count,
            if self.mod_count == 1 { "" } else { "s" }
        );
        if self.socket_count > 0 {
            text.push_str(&format!(" • {} socket(s)", self.socket_count));
        }
        text
    }
}

pub fn rarity_label(rarity: Rarity) -> &'static str {
    match rarity {
        Rarity::Normal => "Normal",
        Rarity::Magic => "Magic",
        Rarity::Rare => "Rare",
        Rarity::Unique => "Unique",
        Rarity::Currency => "Currency",
        Rarity::Gem => "Gem",
    }
}

/// Rarity tint for the header (PoE-like colours).
pub fn rarity_color(rarity: Rarity) -> egui::Color32 {
    match rarity {
        Rarity::Normal => egui::Color32::from_rgb(200, 200, 200),
        Rarity::Magic => egui::Color32::from_rgb(136, 136, 255),
        Rarity::Rare => egui::Color32::from_rgb(255, 255, 119),
        Rarity::Unique => egui::Color32::from_rgb(175, 96, 37),
        Rarity::Currency => egui::Color32::from_rgb(255, 215, 120),
        Rarity::Gem => egui::Color32::from_rgb(90, 200, 180),
    }
}

/// Build the trade query for an item: `TradeQuery::from_item` (same base, mods
/// as an AND group, ilvl ±2, quality floor) with the user's search preferences
/// applied on top.
pub fn build_trade_query(item: &Item, prefs: &QueryPrefs) -> TradeQuery {
    let mut query = TradeQuery::from_item(item);
    query.league = prefs.league.clone();
    query.price_currency = prefs.price_currency.clone();
    query.status = prefs.seller_status;
    query.sort_by_price = true;
    query
}

/// Cheap item identity comparison used to avoid re-searching when the hovered
/// item has not changed between frames.
pub fn same_item(a: &Item, b: &Item) -> bool {
    if a.base != b.base
        || a.ilvl != b.ilvl
        || a.rarity != b.rarity
        || a.quality != b.quality
        || a.mods.len() != b.mods.len()
        || a.sockets.len() != b.sockets.len()
        || a.flags != b.flags
    {
        return false;
    }
    let mods_equal = a
        .mods
        .iter()
        .zip(&b.mods)
        .all(|(x, y)| x.stat == y.stat && x.value.to_bits() == y.value.to_bits() && x.tier == y.tier && x.crafted == y.crafted);
    if !mods_equal {
        return false;
    }
    a.sockets
        .iter()
        .zip(&b.sockets)
        .all(|(ga, gb)| {
            ga.len() == gb.len()
                && ga
                    .iter()
                    .zip(gb)
                    .all(|(sa, sb)| sa.color == sb.color && sa.meta == sb.meta)
        })
}

/// View-model for the price-check window.
#[derive(Debug, Default)]
pub struct PriceCheckModel {
    pub item: Option<Item>,
    pub header: Option<ItemHeaderView>,
    pub query: Option<TradeQuery>,
    pub listings: Vec<ListingView>,
    pub selected: Option<usize>,
    pub history: Vec<HistoryPoint>,
    /// Human-readable search status ("12 listings found", "Search failed: …").
    pub status: String,
    /// Last error, shown in red.
    pub error: Option<String>,
    pub busy: bool,
    /// Local mirror of the app's sticky flag (set by `set_sticky`).
    pub sticky: bool,
    pub wiki_url: Option<String>,
    /// Sequence number of the newest search request (async stale-result guard).
    pub search_seq: u64,
}

impl PriceCheckModel {
    pub fn new() -> Self {
        Self::default()
    }

    /// Prefill the query (via `build_trade_query`) and header for `item`,
    /// clearing the previous results.
    pub fn set_item(&mut self, item: Item, prefs: &QueryPrefs) {
        self.query = Some(build_trade_query(&item, prefs));
        self.header = Some(ItemHeaderView::from_item(&item));
        self.wiki_url = Some(wiki_url(&item.base));
        self.item = Some(item);
        self.listings.clear();
        self.selected = None;
        self.history.clear();
        self.error = None;
        self.busy = false;
        self.status = "Ready to search".to_owned();
    }

    /// Set the item, run the search through the trade backend and store the
    /// (sorted) results. Errors are stored on the model as well as returned.
    pub fn check_item(
        &mut self,
        item: &Item,
        prefs: &QueryPrefs,
        backend: &dyn TradeBackend,
    ) -> Result<usize, UiError> {
        self.set_item(item.clone(), prefs);
        self.search(backend)
    }

    /// Re-run the current query (synchronous; used by the CLI and tests).
    pub fn search(&mut self, backend: &dyn TradeBackend) -> Result<usize, UiError> {
        let Some((seq, query)) = self.begin_search() else {
            let err = UiError::invalid("no query: check an item first");
            self.error = Some(err.to_string());
            self.status = "No item selected".to_owned();
            return Err(err);
        };
        let result = backend.search(&query);
        match self.apply_search(seq, result) {
            Ok(count) => Ok(count),
            Err(err) => Err(err),
        }
    }

    /// Mark the model busy and hand the query to an asynchronous worker.
    /// Returns `None` when there is nothing to search. The caller runs the
    /// search elsewhere and feeds the result back through [`Self::apply_search`].
    pub fn begin_search(&mut self) -> Option<(u64, TradeQuery)> {
        let query = self.query.clone()?;
        self.busy = true;
        self.error = None;
        self.search_seq = self.search_seq.wrapping_add(1);
        Some((self.search_seq, query))
    }

    /// Apply a search result produced for sequence number `seq`. Stale results
    /// (an older request finishing after a newer one) are ignored.
    pub fn apply_search(
        &mut self,
        seq: u64,
        result: Result<Vec<ListingView>, UiError>,
    ) -> Result<usize, UiError> {
        if seq != self.search_seq {
            // Outdated response: keep whatever the current request produced.
            return Ok(self.listings.len());
        }
        let sort_by_price = self.query.as_ref().map_or(true, |q| q.sort_by_price);
        match result {
            Ok(mut listings) => {
                if sort_by_price {
                    listings.sort_by(|a, b| a.price.total_cmp(&b.price));
                }
                let count = listings.len();
                self.listings = listings;
                self.selected = if count > 0 { Some(0) } else { None };
                self.busy = false;
                self.status = format!(
                    "{count} listing{} found",
                    if count == 1 { "" } else { "s" }
                );
                Ok(count)
            }
            Err(err) => {
                self.busy = false;
                self.listings.clear();
                self.selected = None;
                self.status = format!("Search failed: {err}");
                self.error = Some(err.to_string());
                Err(err)
            }
        }
    }

    /// Re-run the search for the stored item (the ⟳ button).
    pub fn refresh(&mut self, backend: &dyn TradeBackend) -> Result<usize, UiError> {
        self.search(backend)
    }

    /// Load price history for the current query.
    pub fn load_history(
        &mut self,
        backend: &dyn TradeBackend,
        limit: usize,
    ) -> Result<usize, UiError> {
        let Some(query) = self.query.clone() else {
            return Err(UiError::invalid("no query: check an item first"));
        };
        match backend.history(&query, limit) {
            Ok(points) => {
                let count = points.len();
                self.history = points;
                Ok(count)
            }
            Err(err) => {
                self.error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub fn selected_listing(&self) -> Option<&ListingView> {
        self.selected.and_then(|idx| self.listings.get(idx))
    }

    /// Apply a price-history result that arrived from the background worker.
    pub fn apply_history(&mut self, result: Result<Vec<HistoryPoint>, UiError>) -> Result<usize, UiError> {
        match result {
            Ok(points) => {
                let count = points.len();
                self.history = points;
                Ok(count)
            }
            Err(err) => {
                self.error = Some(err.to_string());
                Err(err)
            }
        }
    }

    pub fn select(&mut self, index: usize) -> bool {
        if index < self.listings.len() {
            self.selected = Some(index);
            true
        } else {
            false
        }
    }

    /// Mirror of the app's sticky state for the button highlight.
    pub fn set_sticky(&mut self, sticky: bool) {
        self.sticky = sticky;
    }

    pub fn toggle_sticky(&mut self) -> bool {
        self.sticky = !self.sticky;
        self.sticky
    }

    pub fn set_status(&mut self, message: impl Into<String>) {
        self.status = message.into();
    }

    /// Cheapest listing (listings are normally sorted, but be robust).
    pub fn cheapest(&self) -> Option<&ListingView> {
        self.listings
            .iter()
            .min_by(|a, b| a.price.total_cmp(&b.price))
    }
}

/// Price-check window renderer; owns the model.
#[derive(Debug, Default)]
pub struct PriceCheckWindow {
    pub model: PriceCheckModel,
}

impl PriceCheckWindow {
    pub fn new() -> Self {
        Self::default()
    }

    /// Draw the overlay panel. Returns navigation intents for the app shell.
    pub fn draw(
        &mut self,
        ctx: &egui::Context,
        settings: &SettingsModel,
        sticky: bool,
    ) -> Vec<UiAction> {
        let mut actions = Vec::new();
        let model = &mut self.model;

        egui::Window::new("Exiled Exchange RS — Price Check")
            .title_bar(false)
            .collapsible(false)
            .resizable(true)
            .default_size([640.0, 480.0])
            .default_pos([80.0, 80.0])
            .show(ctx, |ui| {
                // -- custom title bar --------------------------------------
                ui.horizontal(|ui| {
                    ui.heading("Exiled Exchange RS");
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button("✕").on_hover_text("Close (Esc)").clicked() {
                            actions.push(UiAction::Close);
                        }
                        if ui.button("⚙").on_hover_text("Settings").clicked() {
                            actions.push(UiAction::ShowSettings);
                        }
                        let sticky_fill = if sticky {
                            ui.visuals().selection.bg_fill
                        } else {
                            ui.visuals().widgets.inactive.bg_fill
                        };
                        let sticky_hint = if sticky {
                            "Sticky (pinned) — click to unpin"
                        } else {
                            "Sticky / pinned mode (Ctrl+Alt+D)"
                        };
                        if ui
                            .add(egui::Button::new("📌 Sticky").fill(sticky_fill))
                            .on_hover_text(sticky_hint)
                            .clicked()
                        {
                            actions.push(UiAction::ToggleSticky);
                        }
                        if model.query.is_some()
                            && ui.button("⟳").on_hover_text("Refresh search").clicked()
                        {
                            actions.push(UiAction::Refresh);
                        }
                        if ui
                            .button("☰")
                            .on_hover_text("Watchlist / price alerts")
                            .clicked()
                        {
                            actions.push(UiAction::ShowWatchlist);
                        }
                    });
                });
                ui.separator();

                // -- item header panel ------------------------------------
                let warn = ui.visuals().warn_fg_color;
                if let Some(header) = &model.header {
                    let color = rarity_color(header.rarity);
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new(&header.name).heading().color(color));
                        ui.label(egui::RichText::new(header.rarity_label()).color(color).strong());
                        for badge in &header.badges {
                            ui.label(egui::RichText::new(badge).small().color(warn));
                        }
                    });
                    ui.label(egui::RichText::new(header.summary()).small());
                } else {
                    ui.label(
                        egui::RichText::new(
                            "Hover an item in game and press Ctrl+D (or paste an item link) to price-check it.",
                        )
                        .small(),
                    );
                }

                // -- tab strip (price check / crafting) -------------------
                if let Some(item) = &model.item {
                    if crate::crafting_tab_visible(item) {
                        ui.horizontal(|ui| {
                            let _ = ui.selectable_label(true, "Price check");
                            if ui.selectable_label(false, "Crafting").clicked() {
                                actions.push(UiAction::ShowCrafting);
                            }
                        });
                    }
                }

                // -- status line ------------------------------------------
                let error_color = ui.visuals().error_fg_color;
                ui.horizontal(|ui| {
                    if let Some(err) = &model.error {
                        ui.colored_label(error_color, format!("⚠ {err}"));
                    } else if !model.status.is_empty() {
                        ui.label(egui::RichText::new(&model.status).small());
                    }
                    if model.busy {
                        ui.spinner();
                    }
                });
                ui.separator();

                // -- selected listing action row --------------------------
                let mut copy_whisper: Option<String> = None;
                if let Some(listing) = model.selected_listing() {
                    let seller = if listing.seller.is_empty() {
                        "—"
                    } else {
                        listing.seller.as_str()
                    };
                    let whisper = listing.whisper.clone();
                    let url = listing
                        .wiki_url
                        .clone()
                        .or_else(|| model.wiki_url.clone());
                    ui.horizontal_wrapped(|ui| {
                        ui.strong(format!("Selected: {seller} — {}", listing.price_label()));
                        if !whisper.is_empty() && ui.button("Whisper").on_hover_text("Copy whisper message").clicked() {
                            copy_whisper = Some(whisper.clone());
                        }
                        if let Some(url) = url {
                            if ui.button("Wiki").on_hover_text(&url).clicked() {
                                ctx.open_url(egui::OpenUrl::new_tab(url));
                            }
                        }
                        if let Some(note) = &listing.note {
                            ui.label(egui::RichText::new(note).small().weak());
                        }
                    });
                }
                if let Some(whisper) = copy_whisper {
                    ctx.copy_text(whisper);
                    model.set_status("Copied whisper to clipboard");
                }

                // -- results table ----------------------------------------
                if model.listings.is_empty() {
                    if model.query.is_some() && !model.busy {
                        ui.label(egui::RichText::new("No listings found for this item.").weak());
                    } else if model.query.is_none() {
                        ui.label(egui::RichText::new("No item checked yet.").weak());
                    }
                } else {
                    let mut new_selection: Option<usize> = None;
                    egui::ScrollArea::vertical()
                        .id_salt("price_results_scroll")
                        .max_height(260.0)
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            egui::Grid::new("price_results_table")
                                .num_columns(4)
                                .striped(true)
                                .spacing([18.0, 4.0])
                                .show(ui, |ui| {
                                    ui.strong("Price");
                                    ui.strong("Currency");
                                    ui.strong("Seller");
                                    ui.strong("Status");
                                    ui.end_row();
                                    for (idx, listing) in model.listings.iter().enumerate() {
                                        let selected = model.selected == Some(idx);
                                        if ui
                                            .selectable_label(
                                                selected,
                                                format_price(listing.price),
                                            )
                                            .clicked()
                                        {
                                            new_selection = Some(idx);
                                        }
                                        ui.label(if listing.currency.is_empty() {
                                            "?"
                                        } else {
                                            listing.currency.as_str()
                                        });
                                        ui.label(if listing.seller.is_empty() {
                                            "—"
                                        } else {
                                            listing.seller.as_str()
                                        });
                                        let status_color = if listing.status.is_online() {
                                            ui.visuals().text_color()
                                        } else {
                                            ui.visuals().weak_text_color()
                                        };
                                        ui.colored_label(status_color, listing.status.label());
                                        ui.end_row();
                                    }
                                });
                        });
                    if let Some(idx) = new_selection {
                        model.select(idx);
                    }
                }

                // -- price history strip ----------------------------------
                if !model.history.is_empty() {
                    ui.separator();
                    ui.horizontal_wrapped(|ui| {
                        ui.label(egui::RichText::new("History").strong());
                        for point in model.history.iter().take(8) {
                            let price = format!("{} {}", format_price(point.price), point.currency);
                            let text = if point.day.is_empty() {
                                price
                            } else {
                                format!("{}: {price}", point.day)
                            };
                            ui.label(egui::RichText::new(text).small());
                        }
                    });
                }

                // -- footer hint ------------------------------------------
                ui.separator();
                ui.label(
                    egui::RichText::new(format!(
                        "League: {} • Currency: {} • Ctrl+D price check • Ctrl+Alt+D sticky • Ctrl+O settings",
                        settings.league, settings.price_currency
                    ))
                    .small()
                    .weak(),
                );
            });

        actions
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::facade::{HistoryPoint, ListingStatus, NullTradeBackend, TradeBackend};
    use crate::settings::SettingsModel;
    use crate::test_support;
    use x2_data::SellerStatus;

    struct FailingTrade;
    impl TradeBackend for FailingTrade {
        fn search(&self, _query: &TradeQuery) -> Result<Vec<ListingView>, UiError> {
            Err(UiError::Backend("trade api 503".into()))
        }
        fn history(&self, _query: &TradeQuery, _limit: usize) -> Result<Vec<HistoryPoint>, UiError> {
            Err(UiError::Backend("history down".into()))
        }
    }

    struct HistoryTrade(Vec<HistoryPoint>);
    impl TradeBackend for HistoryTrade {
        fn search(&self, _query: &TradeQuery) -> Result<Vec<ListingView>, UiError> {
            Ok(Vec::new())
        }
        fn history(&self, _query: &TradeQuery, _limit: usize) -> Result<Vec<HistoryPoint>, UiError> {
            Ok(self.0.clone())
        }
    }

    fn prefs_matching_from_item() -> QueryPrefs {
        let from_item = TradeQuery::from_item(&test_support::rare_item());
        QueryPrefs {
            league: from_item.league,
            price_currency: from_item.price_currency,
            seller_status: from_item.status,
        }
    }

    fn input() -> egui::RawInput {
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1200.0, 800.0),
            )),
            ..Default::default()
        }
    }

    fn sample_listings() -> Vec<ListingView> {
        vec![
            ListingView::new("c", 30.0, "chaos", "carol", ListingStatus::Online)
                .with_whisper("hi, I would like to buy your Ornate Belt listed for 30 chaos")
                .with_wiki("https://poe2db.tw/us/Ornate_Belt"),
            ListingView::new("a", 10.0, "chaos", "alice", ListingStatus::Online)
                .with_whisper("hi, I would like to buy your Ornate Belt listed for 10 chaos"),
            ListingView::new("b", 20.0, "divine", "bob", ListingStatus::Afk),
        ]
    }

    #[test]
    fn prefill_equals_trade_query_from_item_with_neutral_prefs() {
        let item = test_support::rare_item();
        let query = build_trade_query(&item, &prefs_matching_from_item());
        let expected = TradeQuery::from_item(&item);
        assert_eq!(query.league, expected.league);
        assert_eq!(query.price_currency, expected.price_currency);
        assert_eq!(query.status, expected.status);
        assert_eq!(query.rarity, expected.rarity);
        assert_eq!(query.ilvl_min, expected.ilvl_min);
        assert_eq!(query.ilvl_max, expected.ilvl_max);
        assert_eq!(query.quality_min, expected.quality_min);
        assert_eq!(query.groups.len(), expected.groups.len());
        assert_eq!(query.groups[0].filters.len(), item.mods.len());
        for (got, want) in query.groups[0].filters.iter().zip(&expected.groups[0].filters) {
            assert_eq!(got.stat, want.stat);
            assert_eq!(got.min, want.min);
            assert_eq!(got.max, want.max);
        }
        assert!(query.sort_by_price);
        assert_eq!(query.name, expected.name);
        assert_eq!(query.category, expected.category);
    }

    #[test]
    fn prefill_applies_user_preferences() {
        let item = test_support::rare_item();
        let prefs = QueryPrefs {
            league: "Hardcore".into(),
            price_currency: "divine".into(),
            seller_status: SellerStatus::Online,
        };
        let query = build_trade_query(&item, &prefs);
        assert_eq!(query.league, "Hardcore");
        assert_eq!(query.price_currency, "divine");
        assert_eq!(query.status, SellerStatus::Online);
        // Everything from `from_item` that is not a preference is untouched.
        let base = TradeQuery::from_item(&item);
        assert_eq!(query.rarity, base.rarity);
        assert_eq!(query.ilvl_min, base.ilvl_min);
        assert_eq!(query.ilvl_max, base.ilvl_max);
        assert_eq!(query.quality_min, base.quality_min);
        // `status` is a user preference, so it intentionally overrides the
        // neutral default carried by `from_item` (SellerStatus::Any).
        assert_eq!(base.status, SellerStatus::Any);
        assert_eq!(query.groups.len(), base.groups.len());
        assert_eq!(query.groups[0].filters.len(), base.groups[0].filters.len());
        for (got, want) in query.groups[0].filters.iter().zip(&base.groups[0].filters) {
            assert_eq!(got.stat, want.stat);
            assert_eq!(got.min, want.min);
            assert_eq!(got.max, want.max);
        }
    }

    #[test]
    fn model_set_item_derives_header_wiki_and_query() {
        let mut model = PriceCheckModel::new();
        let item = test_support::rare_item();
        let prefs = prefs_matching_from_item();
        model.set_item(item.clone(), &prefs);

        let header = model.header.as_ref().unwrap();
        assert_eq!(header.name, "Ornate Belt");
        assert_eq!(header.rarity, Rarity::Rare);
        assert_eq!(header.ilvl, 68);
        assert_eq!(header.mod_count, 2);
        assert!(header.summary().contains("Rare"));
        assert_eq!(model.wiki_url.as_deref(), Some("https://poe2db.tw/us/Ornate_Belt"));
        assert_eq!(model.query.as_ref().unwrap().rarity, Some(Rarity::Rare));
        assert!(model.listings.is_empty());
        assert!(model.selected.is_none());
    }

    #[test]
    fn check_item_searches_sorts_and_selects_cheapest() {
        let backend = NullTradeBackend::with_listings(sample_listings());
        let prefs = prefs_matching_from_item();
        let mut model = PriceCheckModel::new();
        let item = test_support::rare_item();

        let count = model.check_item(&item, &prefs, &backend).unwrap();
        assert_eq!(count, 3);
        assert_eq!(model.search_calls_for_test(&backend), 1);
        assert_eq!(model.listings[0].price, 10.0);
        assert_eq!(model.listings[1].price, 20.0);
        assert_eq!(model.listings[2].price, 30.0);
        assert_eq!(model.selected, Some(0));
        assert_eq!(model.selected_listing().unwrap().seller, "alice");
        assert_eq!(model.cheapest().unwrap().seller, "alice");
        assert!(model.status.contains("3 listings"));
        assert!(model.error.is_none());

        let recorded = backend.last_query().unwrap();
        assert_eq!(recorded.rarity, Some(Rarity::Rare));
        assert_eq!(recorded.league, prefs.league);
        assert_eq!(recorded.groups[0].filters[0].stat, "fire_resonance_%");
    }

    #[test]
    fn model_search_handles_no_item_and_errors() {
        let mut model = PriceCheckModel::new();
        let backend = NullTradeBackend::new();
        let err = model.search(&backend).unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
        assert!(model.error.is_some());

        let item = test_support::rare_item();
        let prefs = prefs_matching_from_item();
        let err = model
            .check_item(&item, &prefs, &FailingTrade)
            .unwrap_err();
        assert_eq!(err, UiError::Backend("trade api 503".into()));
        assert!(model.listings.is_empty());
        assert_eq!(model.selected, None);
        assert!(model.status.contains("Search failed"));
        assert!(model.error.as_ref().unwrap().contains("503"));
        assert!(!model.busy);
    }

    #[test]
    fn refresh_reuses_stored_query() {
        let backend = NullTradeBackend::with_listings(sample_listings());
        let prefs = prefs_matching_from_item();
        let mut model = PriceCheckModel::new();
        let item = test_support::rare_item();
        model.check_item(&item, &prefs, &backend).unwrap();
        model.refresh(&backend).unwrap();
        assert_eq!(backend.search_calls(), 2);
        assert_eq!(backend.last_query().unwrap().rarity, Some(Rarity::Rare));
    }

    #[test]
    fn selection_is_bounds_checked_and_sticky_toggles() {
        let mut model = PriceCheckModel::new();
        assert!(!model.select(0));
        model.listings = sample_listings();
        assert!(model.select(2));
        assert_eq!(model.selected, Some(2));
        assert!(!model.select(9));
        assert_eq!(model.selected, Some(2));

        assert!(!model.sticky);
        assert!(model.toggle_sticky());
        assert!(model.sticky);
        model.set_sticky(false);
        assert!(!model.sticky);
        assert_eq!(model.selected_listing().unwrap().seller, "bob");
    }

    #[test]
    fn load_history_stores_points_and_reports_errors() {
        let prefs = prefs_matching_from_item();
        let item = test_support::rare_item();
        let points = vec![
            HistoryPoint {
                day: "Mon".into(),
                price: 12.0,
                currency: "chaos".into(),
                listings: 4,
            },
            HistoryPoint {
                day: "Tue".into(),
                price: 9.5,
                currency: "chaos".into(),
                listings: 7,
            },
        ];
        let mut model = PriceCheckModel::new();
        model.set_item(item.clone(), &prefs);
        assert_eq!(model.load_history(&HistoryTrade(points.clone()), 14).unwrap(), 2);
        assert_eq!(model.history, points);

        let mut failing = PriceCheckModel::new();
        failing.set_item(item.clone(), &prefs);
        let err = failing.load_history(&FailingTrade, 14).unwrap_err();
        assert!(matches!(err, UiError::Backend(_)));
        assert!(failing.error.is_some());

        let mut empty = PriceCheckModel::new();
        assert!(empty.load_history(&HistoryTrade(vec![]), 5).is_err());
    }

    #[test]
    fn header_badges_and_helpers() {
        assert_eq!(prettify_base("ornate_belt"), "Ornate Belt");
        assert_eq!(prettify_base("2h_sword"), "2h Sword");
        assert_eq!(wiki_url("ornate_belt"), "https://poe2db.tw/us/Ornate_Belt");

        let mut item = test_support::rare_item();
        item.flags.corrupted = true;
        item.flags.influenced = Some("vaal".into());
        let header = ItemHeaderView::from_item(&item);
        assert_eq!(header.badges, vec!["Corrupted".to_owned(), "vaal influenced".to_owned()]);
        assert_eq!(header.rarity_label(), "Rare");
    }

    #[test]
    fn same_item_detects_identity_changes() {
        let a = test_support::rare_item();
        let b = a.clone();
        assert!(same_item(&a, &b));

        let mut c = a.clone();
        c.ilvl += 1;
        assert!(!same_item(&a, &c));

        let mut d = a.clone();
        d.mods[0].value += 1.0;
        assert!(!same_item(&a, &d));

        let mut e = a.clone();
        e.flags.corrupted = true;
        assert!(!same_item(&a, &e));

        let mut f = a.clone();
        f.quality = 20;
        assert!(!same_item(&a, &f));
    }

    #[test]
    fn rarity_colors_differ_for_rare_and_magic() {
        assert_ne!(
            rarity_color(Rarity::Rare),
            rarity_color(Rarity::Magic)
        );
        assert_eq!(rarity_label(Rarity::Unique), "Unique");
    }

    #[test]
    fn window_draws_headlessly_with_and_without_results() {
        let ctx = egui::Context::default();
        let settings = SettingsModel::default();

        let mut window = PriceCheckWindow::new();
        for _ in 0..2 {
            let mut actions = Vec::new();
            let _ = ctx.run(input(), |ctx| {
                actions = window.draw(ctx, &settings, false);
            });
            assert!(actions.is_empty());
        }

        let backend = NullTradeBackend::with_listings(sample_listings());
        let prefs = settings.prefs();
        window
            .model
            .check_item(&test_support::rare_item(), &prefs, &backend)
            .unwrap();
        window
            .model
            .load_history(&HistoryTrade(vec![HistoryPoint { day: "Mon".into(), price: 9.0, currency: "chaos".into(), listings: 2 }]), 7)
            .unwrap();
        window.model.select(1);

        for sticky in [false, true, false] {
            let _ = ctx.run(input(), |ctx| {
                let _ = window.draw(ctx, &settings, sticky);
            });
        }
    }

    #[test]
    fn empty_model_draws_error_and_busy_states() {
        let ctx = egui::Context::default();
        let settings = SettingsModel::default();
        let mut window = PriceCheckWindow::new();
        window.model.error = Some("backend unavailable".into());
        window.model.busy = true;
        window.model.query = Some(TradeQuery::from_item(&test_support::rare_item()));
        let _ = ctx.run(input(), |ctx| {
            let _ = window.draw(ctx, &settings, false);
        });
    }
}

#[cfg(test)]
impl PriceCheckModel {
    /// Test-only convenience to read how many searches reached the backend.
    fn search_calls_for_test(&self, backend: &crate::facade::NullTradeBackend) -> usize {
        backend.search_calls()
    }
}
