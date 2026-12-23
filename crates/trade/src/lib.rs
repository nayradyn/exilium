//! exilium-trade — PoE2 official trade-site client, query builder, pseudo-stat
//! folding, price conversion and (stubbed) price history.
//!
//! Everything here targets the official PoE2 trade API
//! (`https://www.pathofexile.com/api/trade2`), verified live in December 2026
//! against the `Conquerors of Wraeclast` league. See `docs/API.md` for the
//! captured request/response shapes.
//!
//! Quick start:
//!
//! ```no_run
//! use exilium_data::{GroupKind, SellerStatus, StatFilter, StatGroup, TradeQuery};
//!
//! # fn main() -> Result<(), exilium_trade::TradeError> {
//! let query = TradeQuery {
//!     name: None,
//!     category: Some("armour.chest".into()),
//!     rarity: None,
//!     ilvl_min: Some(60),
//!     ilvl_max: None,
//!     quality_min: None,
//!     groups: vec![StatGroup {
//!         kind: GroupKind::And,
//!         target: None,
//!         filters: vec![StatFilter {
//!             stat: "life".into(),
//!             min: Some(80.0),
//!             max: None,
//!         }],
//!     }],
//!     status: SellerStatus::Online,
//!     league: "Conquerors of Wraeclast".into(),
//!     price_currency: "chaos".into(),
//!     sort_by_price: true,
//! };
//!
//! let client = exilium_trade::TradeClient::new(&query.league)?;
//! let cheapest = client.full_search_top(&query, 10)?;
//! let rates = exilium_trade::Rates::new(80.0, 200.0); // user/league supplied
//! if let Some(best) = exilium_trade::cheapest(&cheapest, &rates) {
//!     println!("{:?} {:?}", best.price_amount, best.price_currency);
//! }
//! # Ok(())
//! # }
//! ```

pub mod client;
pub mod error;
pub mod history;
pub mod price;
pub mod pseudo;
pub mod query;
pub mod stats;

pub use client::{
    Listing, ListingId, ReqwestTransport, SearchResponse, TradeClient, Transport,
    TransportRequest, TransportResponse, DEFAULT_BASE_URL, DEFAULT_THROTTLE,
    DEFAULT_WEB_BASE_URL, FETCH_BATCH_SIZE,
};
pub use error::TradeError;
pub use history::{HistoryWindow, MockSource, PriceHistorySource, PricePoint};
pub use price::{cheapest, convert, listing_chaos_price, to_chaos, total_cost, Rates};
pub use pseudo::{fold_group, fold_stat_filters, PseudoContributor, PseudoRule, DEFAULT_RULES};
pub use query::{
    build_search_body, build_search_body_with_rules, deeplink, deeplink_for_query_id,
    rarity_option, search_url, status_option,
};
pub use stats::{canonical_stat, is_trade_stat_id, resolve_stat_id, StatMapping, STAT_TABLE};

/// Re-export of the shared data model for convenience.
pub use exilium_data;

#[cfg(test)]
mod tests {
    //! Cross-module integration tests exercising the public surface the UI and
    //! CLI use, with no network access.

    use super::*;
    use exilium_data::{GroupKind, Rarity, SellerStatus, StatFilter, StatGroup, TradeQuery};

    fn item_query() -> TradeQuery {
        TradeQuery {
            name: None,
            category: Some("accessory.ring".into()),
            rarity: Some(Rarity::Rare),
            ilvl_min: Some(60),
            ilvl_max: Some(80),
            quality_min: None,
            groups: vec![StatGroup {
                kind: GroupKind::And,
                target: None,
                filters: vec![
                    StatFilter { stat: "fire_resonance_%".into(), min: Some(25.0), max: None },
                    StatFilter { stat: "cold_resonance_%".into(), min: Some(20.0), max: None },
                ],
            }],
            status: SellerStatus::Online,
            league: "Conquerors of Wraeclast".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        }
    }

    #[test]
    fn query_to_deeplink_end_to_end() {
        let q = item_query();
        let body = build_search_body(&q).unwrap();
        // folding happened: two res mods -> one pseudo total res filter
        let filters = body["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(filters.len(), 1);
        assert_eq!(
            filters[0]["id"],
            serde_json::json!("pseudo.pseudo_total_elemental_resistance")
        );
        let link = deeplink("https://www.pathofexile.com", &q).unwrap();
        assert!(link.contains("/trade2/search/poe2/Conquerors%20of%20Wraeclast?q="));
    }

    #[test]
    fn price_helpers_work_on_parsed_listing_shape() {
        let rates = Rates::new(80.0, 200.0);
        let mut l = Listing {
            id: "id".into(),
            price_amount: Some(2.0),
            price_currency: Some("exalted".into()),
            seller: "seller#1".into(),
            character_name: Some("char".into()),
            account_online: Some(true),
            account_status: Some("online".into()),
            whisper: Some("@char hi".into()),
            item_name: "Ring".into(),
            indexed: None,
            is_instant_buyout: true,
            item: None,
        };
        assert_eq!(listing_chaos_price(&l, &rates), Some(160.0));
        l.price_currency = Some("chaos".into());
        l.price_amount = Some(150.0);
        assert_eq!(listing_chaos_price(&l, &rates), Some(150.0));
        assert_eq!(convert(1.0, "divine", "exalted", &rates), Some(2.5));
    }

    #[test]
    fn history_stub_is_pluggable() {
        let src = MockSource::synth("divine", 160.0, 5.0, 10, 1_700_000_000);
        let pts = src.history("divine", HistoryWindow::Week).unwrap();
        assert_eq!(pts.len(), 10);
        // usable behind a trait object, which is how a live source will plug in
        let _dyn: &dyn PriceHistorySource = &src;
    }
}