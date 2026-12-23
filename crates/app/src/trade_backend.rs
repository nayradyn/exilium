//! Adapter: the `exilium-trade` official trade-site client behind the `exilium-ui`
//! [`TradeBackend`] facade.
//!
//! One [`TradeClient`] is kept per league (the UI's query carries the league,
//! which can differ from the configured default). Requests are synchronous and
//! rate-limited by `exilium-trade` (1 req/s, retry with backoff) — the UI calls this
//! from the frame that triggered the search, so a live search blocks that
//! frame for the duration of the HTTP round trip.
//!
//! Price history has no public data source wired yet: [`LiveTrade::history`]
//! returns `UiError::Unavailable` (honest stub; `exilium-trade::history` defines the
//! `PriceHistorySource` seam for a future poe.ninja-style source).

use std::collections::HashMap;
use std::sync::Mutex;

use exilium_data::{Item, TradeQuery};
use exilium_trade::{Rates, TradeClient, TradeError};
use exilium_ui::facade::{HistoryPoint, ListingStatus, ListingView, TradeBackend, UiError};

fn trade_err(err: TradeError) -> UiError {
    UiError::Backend(err.to_string())
}

pub struct LiveTrade {
    clients: Mutex<HashMap<String, TradeClient>>,
    /// How many listings to fetch (cheapest first) per search.
    top_n: usize,
    /// Conversion rates used for the "cheapest in chaos" helpers.
    rates: Rates,
}

impl LiveTrade {
    pub fn new(top_n: usize, rates: Rates) -> Self {
        Self {
            clients: Mutex::new(HashMap::new()),
            top_n: top_n.max(1),
            rates,
        }
    }

    #[allow(dead_code)]
    pub fn top_n(&self) -> usize {
        self.top_n
    }

    pub fn rates(&self) -> Rates {
        self.rates.clone()
    }

    /// Run `f` with a client for `league` (created on first use).
    fn with_client<T>(
        &self,
        league: &str,
        f: impl FnOnce(&TradeClient) -> Result<T, TradeError>,
    ) -> Result<T, UiError> {
        let mut clients = self
            .clients
            .lock()
            .map_err(|_| UiError::Backend("trade client cache lock poisoned".into()))?;
        if !clients.contains_key(league) {
            let client = TradeClient::new(league).map_err(trade_err)?;
            clients.insert(league.to_owned(), client);
        }
        let client = clients
            .get(league)
            .ok_or_else(|| UiError::Backend("trade client missing after insert".into()))?;
        f(client).map_err(trade_err)
    }

    /// Full search returning normalized listings (cheapest first).
    pub fn search_listings(&self, query: &TradeQuery) -> Result<Vec<exilium_trade::Listing>, UiError> {
        let league = if query.league.trim().is_empty() {
            "Standard".to_owned()
        } else {
            query.league.clone()
        };
        let top_n = self.top_n;
        self.with_client(&league, |client| client.full_search_top(query, top_n))
    }
}

fn status_of(listing: &exilium_trade::Listing) -> ListingStatus {
    match listing.account_status.as_deref() {
        Some(s) if s.eq_ignore_ascii_case("online") => ListingStatus::Online,
        Some(s) if s.eq_ignore_ascii_case("afk") => ListingStatus::Afk,
        _ => match listing.account_online {
            Some(true) => ListingStatus::Online,
            Some(false) => ListingStatus::Offline,
            None => ListingStatus::Unknown,
        },
    }
}

/// Map one `exilium-trade` listing onto the UI's display row.
pub fn listing_to_view(listing: &exilium_trade::Listing) -> ListingView {
    let item: Option<&Item> = listing.item.as_ref();
    let wiki_url = item.map(|it| exilium_ui::price_check::wiki_url(&it.base));
    ListingView {
        id: listing.id.clone(),
        price: listing.price_amount.unwrap_or(0.0),
        currency: listing.price_currency.clone().unwrap_or_default(),
        seller: listing.seller.clone(),
        status: status_of(listing),
        item_name: listing.item_name.clone(),
        ilvl: item.map(|it| it.ilvl),
        stock: None,
        whisper: listing.whisper.clone().unwrap_or_default(),
        wiki_url,
        listed_at: listing.indexed.clone(),
        note: if listing.is_instant_buyout {
            Some("instant buyout".to_owned())
        } else {
            None
        },
    }
}

/// Candidate spellings for a parsed/seed stat id, most literal first.
///
/// The item-text parser emits slugs from the display text (`to_fire_resistance`,
/// `to_maximum_life`) while the seed data uses RePoE-style ids
/// (`base_fire_damage_resistance_%`, `maximum_life_+%`). The trade stat table
/// uses canonical keys (`fire_res`, `life`). This ladder bridges the three.
pub fn trade_stat_candidates(stat: &str) -> Vec<String> {
    let raw = stat.trim().to_lowercase();
    let mut bases = vec![raw.clone()];
    for prefix in ["to_", "base_", "local_", "increased_"] {
        if let Some(rest) = raw.strip_prefix(prefix) {
            bases.push(rest.to_owned());
        }
    }
    let mut out: Vec<String> = Vec::new();
    let mut push = |candidate: String| {
        if !candidate.is_empty() && !out.contains(&candidate) {
            out.push(candidate);
        }
    };
    for base in bases {
        push(base.clone());
        if let Some(rest) = base.strip_prefix("maximum_") {
            push(rest.to_owned());
        }
        push(base.replace("_damage_resistance", "_res"));
        push(base.replace("_resistance", "_res"));
        push(base.replace("damage_resistance", "res"));
        push(base.replace("resistance", "res"));
    }
    out
}

/// Resolve a parsed/seed stat id to a trade-site stat id, if the stat table
/// knows it.
pub fn resolve_trade_stat(stat: &str) -> Option<String> {
    if exilium_trade::stats::is_trade_stat_id(stat.trim()) {
        return Some(stat.trim().to_owned());
    }
    trade_stat_candidates(stat)
        .into_iter()
        .find_map(|candidate| exilium_trade::stats::resolve_stat_id(&candidate))
}

/// Rewrite a query's stat filters to trade-site stat ids and drop filters whose
/// stat cannot be resolved. Returns the rewritten query plus the dropped stat
/// names (so the UI/CLI can say which requirements were ignored).
pub fn normalize_query(query: &TradeQuery) -> (TradeQuery, Vec<String>) {
    let mut out = query.clone();
    let mut dropped = Vec::new();
    let mut groups = Vec::new();
    for group in &query.groups {
        let mut filters = Vec::new();
        for filter in &group.filters {
            match resolve_trade_stat(&filter.stat) {
                Some(id) => {
                    let mut f = filter.clone();
                    f.stat = id;
                    filters.push(f);
                }
                None => dropped.push(filter.stat.clone()),
            }
        }
        if !filters.is_empty() {
            let mut g = group.clone();
            g.filters = filters;
            groups.push(g);
        }
    }
    out.groups = groups;
    (out, dropped)
}

impl TradeBackend for LiveTrade {
    fn search(&self, query: &TradeQuery) -> Result<Vec<ListingView>, UiError> {
        let (normalized, _dropped) = normalize_query(query);
        let listings = self.search_listings(&normalized)?;
        Ok(listings.iter().map(listing_to_view).collect())
    }

    fn history(&self, _query: &TradeQuery, _limit: usize) -> Result<Vec<HistoryPoint>, UiError> {
        Err(UiError::unavailable(
            "price history: no data source configured (exilium-trade::history::PriceHistorySource seam)",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_listing(status: Option<&str>, online: Option<bool>) -> exilium_trade::Listing {
        exilium_trade::Listing {
            id: "abc123".into(),
            price_amount: Some(12.5),
            price_currency: Some("divine".into()),
            seller: "Seller#1234".into(),
            character_name: Some("SellerChar".into()),
            account_online: online,
            account_status: status.map(str::to_owned),
            whisper: Some("@SellerChar hi, I would like to buy your Ornate Belt".into()),
            item_name: "Ornate Belt".into(),
            indexed: Some("2026-12-22T00:00:00Z".into()),
            is_instant_buyout: true,
            item: Some(Item {
                base: "ornate_belt".into(),
                ilvl: 80,
                rarity: exilium_data::Rarity::Rare,
                quality: 0,
                sockets: vec![],
                mods: vec![],
                flags: Default::default(),
                raw_text: None,
            }),
        }
    }

    #[test]
    fn maps_listing_fields_and_status() {
        let view = listing_to_view(&sample_listing(Some("online"), Some(true)));
        assert_eq!(view.id, "abc123");
        assert_eq!(view.price, 12.5);
        assert_eq!(view.currency, "divine");
        assert_eq!(view.seller, "Seller#1234");
        assert_eq!(view.status, ListingStatus::Online);
        assert_eq!(view.ilvl, Some(80));
        assert_eq!(view.wiki_url.as_deref(), Some("https://poe2db.tw/us/Ornate_Belt"));
        assert!(view.whisper.starts_with('@'));
        assert_eq!(view.note.as_deref(), Some("instant buyout"));

        assert_eq!(listing_to_view(&sample_listing(Some("afk"), Some(true))).status, ListingStatus::Afk);
        assert_eq!(listing_to_view(&sample_listing(None, Some(false))).status, ListingStatus::Offline);
        assert_eq!(listing_to_view(&sample_listing(None, None)).status, ListingStatus::Unknown);
    }

    #[test]
    fn parser_and_seed_stat_ids_resolve_to_trade_stats() {
        assert_eq!(
            resolve_trade_stat("to_fire_resistance").as_deref(),
            Some("explicit.stat_3372524247")
        );
        assert_eq!(resolve_trade_stat("to_maximum_life").as_deref(), Some("explicit.stat_3299347043"));
        assert_eq!(resolve_trade_stat("base_fire_damage_resistance_%").as_deref(), Some("explicit.stat_3372524247"));
        assert_eq!(resolve_trade_stat("life").as_deref(), Some("explicit.stat_3299347043"));
        assert!(resolve_trade_stat("local_accuracy_rating").is_none());
    }

    #[test]
    fn normalize_query_rewrites_and_drops_unknown_stats() {
        let query = TradeQuery {
            name: None,
            category: None,
            rarity: Some(exilium_data::Rarity::Rare),
            ilvl_min: Some(78),
            ilvl_max: Some(82),
            quality_min: None,
            groups: vec![exilium_data::StatGroup {
                kind: exilium_data::GroupKind::And,
                target: None,
                filters: vec![
                    exilium_data::StatFilter {
                        stat: "to_fire_resistance".into(),
                        min: Some(25.0),
                        max: None,
                    },
                    exilium_data::StatFilter {
                        stat: "local_accuracy_rating".into(),
                        min: Some(1.0),
                        max: None,
                    },
                ],
            }],
            status: exilium_data::SellerStatus::Any,
            league: "Standard".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let (normalized, dropped) = normalize_query(&query);
        assert_eq!(normalized.groups.len(), 1);
        assert_eq!(normalized.groups[0].filters.len(), 1);
        assert_eq!(normalized.groups[0].filters[0].stat, "explicit.stat_3372524247");
        assert_eq!(normalized.groups[0].filters[0].min, Some(25.0));
        assert_eq!(dropped, vec!["local_accuracy_rating".to_owned()]);
    }

    #[test]
    fn history_is_an_honest_unavailable_error() {
        let trade = LiveTrade::new(10, Rates::new(80.0, 200.0));
        let query = TradeQuery::from_item(&Item {
            base: "ornate_belt".into(),
            ilvl: 80,
            rarity: exilium_data::Rarity::Rare,
            quality: 0,
            sockets: vec![],
            mods: vec![],
            flags: Default::default(),
            raw_text: None,
        });
        let err = trade.history(&query, 30).unwrap_err();
        assert!(matches!(err, UiError::Unavailable(_)));
        assert_eq!(trade.top_n(), 10);
    }
}
