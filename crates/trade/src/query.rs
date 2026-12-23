//! Query builder: serializes [`exilium_data::TradeQuery`] into the request body of
//! the official PoE2 trade API search endpoint.
//!
//! Verified live against `POST https://www.pathofexile.com/api/trade2/search/poe2/{league}`
//! (2026-12, league "Conquerors of Wraeclast"). The request body shape is:
//!
//! ```json
//! {
//!   "query": {
//!     "status": { "option": "online" },
//!     "name": "...",
//!     "stats": [ { "type": "and", "filters": [ { "id": "explicit.stat_...", "value": { "min": 30 } } ] } ],
//!     "filters": {
//!       "type_filters": { "filters": { "rarity": { "option": "rare" }, "ilvl": { "min": 60, "max": 80 }, "quality": { "min": 10 }, "category": { "option": "accessory.amulet" } } },
//!       "trade_filters": { "filters": { "price": { "option": "chaos" } } }
//!     }
//!   },
//!   "sort": { "price": "asc" }
//! }
//! ```
//!
//! Stat-group mapping (verified by probing the live API):
//! * [`GroupKind::And`] → `"and"` — accepted.
//! * [`GroupKind::Count(n)`] → `"count"` with `"value": {"min": n}` — accepted
//!   (this is how EE2 serializes "at least N of these mods").
//! * [`GroupKind::WeightedSum`] → the API rejects `"weighted"`, `"weighted_sum"`
//!   and `"or"` group types (`{"error":{"code":2,"message":"Invalid statgroup type type"}}`).
//!   Weighted-sum semantics are therefore expressed through the pseudo-stat
//!   folding layer ([`crate::pseudo`]), which sums contributor bounds into one
//!   real trade stat; any leftover `WeightedSum` group is serialized as a
//!   conservative `"and"` group (every filter must match).
//!
//! Status mapping (verified: `"instant_buyout"` → `{"error":{"code":2,"message":"Unknown status type"}}`):
//! * `Any` → `"any"`, `Online` → `"online"`, `InstantBuyout` → `"securable"`,
//!   `OnlineInLeague` → `"securable"` (the PoE2 API has no separate
//!   online-in-league option; EE2 maps its `onlineleague` listing type to
//!   `securable` the same way).
//!
//! Rarity mapping: the API accepts `normal|magic|rare|unique|nonunique|uniquefoil`
//! but rejects `currency` (`{"error":{"code":2,"message":"Unknown rarity type"}}`),
//! so `Rarity::Currency` / `Rarity::Gem` queries omit the rarity filter (search
//! those by category instead).

use serde_json::{json, Map, Value};
use exilium_data::{GroupKind, Rarity, SellerStatus, StatFilter, StatGroup, TradeQuery};

use crate::{error::TradeError, pseudo, stats};

/// Path template of the search endpoint relative to the API base URL.
/// The league is appended percent-encoded: `{base}/search/poe2/{league}`.
pub const SEARCH_PATH: &str = "search/poe2";

/// Percent-encode a path segment (league names contain spaces).
pub fn url_encode_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Full search URL for a league (without performing the request).
pub fn search_url(base_url: &str, league: &str) -> String {
    format!(
        "{}/{}/{}",
        base_url.trim_end_matches('/'),
        SEARCH_PATH,
        url_encode_segment(league)
    )
}

/// Trade-site deep link for a query (opens the search in the browser).
///
/// Two forms, both used by the official site / EE2:
/// * before a search exists: `https://www.pathofexile.com/trade2/search/poe2/{league}?q={request JSON}`
/// * after a search: [`deeplink_for_query_id`]
pub fn deeplink(base_web_url: &str, query: &TradeQuery) -> Result<String, TradeError> {
    let body = build_search_body(query)?;
    Ok(format!(
        "{}/trade2/search/poe2/{}?q={}",
        base_web_url.trim_end_matches('/'),
        url_encode_segment(&query.league),
        url_encode_segment(&serde_json::to_string(&body)?)
    ))
}

/// Trade-site deep link for an existing search id.
pub fn deeplink_for_query_id(base_web_url: &str, league: &str, query_id: &str) -> String {
    format!(
        "{}/trade2/search/poe2/{}/{}",
        base_web_url.trim_end_matches('/'),
        url_encode_segment(league),
        query_id
    )
}

/// Map [`SellerStatus`] onto the trade API `status.option` values.
pub fn status_option(status: SellerStatus) -> &'static str {
    match status {
        SellerStatus::Any => "any",
        SellerStatus::Online => "online",
        SellerStatus::InstantBuyout => "securable",
        // No dedicated PoE2 option; EE2 maps its online-league listing type to
        // "securable" as well.
        SellerStatus::OnlineInLeague => "securable",
    }
}

/// Map [`Rarity`] onto the trade API `rarity.option` values.
/// `None` when the API has no rarity option for it (currency/gem items are
/// searched by category instead).
pub fn rarity_option(rarity: Rarity) -> Option<&'static str> {
    match rarity {
        Rarity::Normal => Some("normal"),
        Rarity::Magic => Some("magic"),
        Rarity::Rare => Some("rare"),
        Rarity::Unique => Some("unique"),
        Rarity::Currency | Rarity::Gem => None,
    }
}

/// Serialize one stat filter: `{ "id": <trade id>, "value": { "min"?, "max"? } }`.
///
/// Flag-like mods (no bounds) are serialized without a `value` object, and
/// unknown stat ids produce [`TradeError::UnknownStat`].
pub fn stat_filter_json(filter: &StatFilter) -> Result<Value, TradeError> {
    let id = stats::resolve_stat_id(&filter.stat)
        .ok_or_else(|| TradeError::UnknownStat(filter.stat.clone()))?;
    let mut out = Map::new();
    out.insert("id".into(), json!(id));
    if filter.min.is_some() || filter.max.is_some() {
        let mut value = Map::new();
        if let Some(min) = filter.min {
            value.insert("min".into(), json!(min));
        }
        if let Some(max) = filter.max {
            value.insert("max".into(), json!(max));
        }
        out.insert("value".into(), Value::Object(value));
    }
    Ok(Value::Object(out))
}

/// Serialize one stat group. See the module docs for the kind mapping.
pub fn stat_group_json(group: &StatGroup) -> Result<Value, TradeError> {
    let filters: Vec<Value> = group
        .filters
        .iter()
        .map(stat_filter_json)
        .collect::<Result<_, _>>()?;
    let mut out = Map::new();
    match group.kind {
        GroupKind::And => {
            out.insert("type".into(), json!("and"));
        }
        GroupKind::Count(n) => {
            out.insert("type".into(), json!("count"));
            out.insert("value".into(), json!({ "min": n }));
        }
        // The official API has no weighted-sum group type (verified: rejected
        // with "Invalid statgroup type"); folding in `pseudo` expresses the
        // sum semantics, leftover groups degrade to a conservative "and".
        GroupKind::WeightedSum => {
            out.insert("type".into(), json!("and"));
        }
    }
    out.insert("filters".into(), Value::Array(filters));
    Ok(Value::Object(out))
}

/// Build the `query.filters` object (type_filters / trade_filters), omitting
/// empty sections.
fn query_filters_json(query: &TradeQuery) -> Result<Value, TradeError> {
    let mut type_filters = Map::new();
    let mut tf = Map::new();
    if let Some(rarity) = query.rarity.and_then(rarity_option) {
        tf.insert("rarity".into(), json!({ "option": rarity }));
    }
    if let Some(category) = &query.category {
        tf.insert("category".into(), json!({ "option": category }));
    }
    if query.ilvl_min.is_some() || query.ilvl_max.is_some() {
        let mut ilvl = Map::new();
        if let Some(min) = query.ilvl_min {
            ilvl.insert("min".into(), json!(min));
        }
        if let Some(max) = query.ilvl_max {
            ilvl.insert("max".into(), json!(max));
        }
        tf.insert("ilvl".into(), Value::Object(ilvl));
    }
    if let Some(quality) = query.quality_min {
        tf.insert("quality".into(), json!({ "min": quality }));
    }
    if !tf.is_empty() {
        type_filters.insert("filters".into(), Value::Object(tf));
    }

    let mut trade_filters = Map::new();
    // Only emit a price filter for non-default currencies: an explicit
    // "chaos" option would restrict results to chaos-priced listings.
    if !query.price_currency.is_empty() && query.price_currency != "chaos" {
        trade_filters.insert(
            "price".into(),
            json!({ "option": query.price_currency }),
        );
    }

    let mut filters = Map::new();
    if !type_filters.is_empty() {
        filters.insert("type_filters".into(), Value::Object(type_filters));
    }
    if !trade_filters.is_empty() {
        filters.insert(
            "trade_filters".into(),
            json!({ "filters": trade_filters }),
        );
    }
    Ok(Value::Object(filters))
}

/// Build the full search request body (with pseudo-stat folding applied).
pub fn build_search_body(query: &TradeQuery) -> Result<Value, TradeError> {
    build_search_body_with_rules(query, pseudo::DEFAULT_RULES)
}

/// Like [`build_search_body`] but with a custom pseudo-stat ruleset.
pub fn build_search_body_with_rules(
    query: &TradeQuery,
    rules: &[pseudo::PseudoRule],
) -> Result<Value, TradeError> {
    let groups: Vec<Value> = query
        .groups
        .iter()
        .map(|g| pseudo::fold_group(g, rules))
        .map(|g| stat_group_json(&g))
        .collect::<Result<_, _>>()?;

    let mut q = Map::new();
    q.insert("status".into(), json!({ "option": status_option(query.status) }));
    if let Some(name) = &query.name {
        q.insert("name".into(), json!(name));
    }
    // Always include at least one (possibly empty) "and" group, mirroring EE2.
    let stats = if groups.is_empty() {
        vec![json!({ "type": "and", "filters": [] })]
    } else {
        groups
    };
    q.insert("stats".into(), Value::Array(stats));
    q.insert("filters".into(), query_filters_json(query)?);

    let mut body = Map::new();
    body.insert("query".into(), Value::Object(q));
    if query.sort_by_price {
        body.insert("sort".into(), json!({ "price": "asc" }));
    }
    Ok(Value::Object(body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use exilium_data::{StatFilter, StatGroup};

    fn filter(stat: &str, min: Option<f64>, max: Option<f64>) -> StatFilter {
        StatFilter {
            stat: stat.into(),
            min,
            max,
        }
    }

    fn base_query() -> TradeQuery {
        TradeQuery {
            name: None,
            category: None,
            rarity: Some(Rarity::Rare),
            ilvl_min: Some(60),
            ilvl_max: Some(80),
            quality_min: Some(10),
            groups: vec![StatGroup {
                kind: GroupKind::And,
                target: None,
                filters: vec![
                    filter("fire_resonance_%", Some(30.0), None),
                    filter("life", Some(40.0), None),
                ],
            }],
            status: SellerStatus::Online,
            league: "Conquerors of Wraeclast".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        }
    }

    // Golden fixture captured from the live API shape (see docs/API.md).
    const GOLDEN_BODY: &str = r#"{
  "query": {
    "status": { "option": "online" },
    "stats": [
      {
        "type": "and",
        "filters": [
          { "id": "explicit.stat_3372524247", "value": { "min": 30.0 } },
          { "id": "explicit.stat_3299347043", "value": { "min": 40.0 } }
        ]
      }
    ],
    "filters": {
      "type_filters": {
        "filters": {
          "rarity": { "option": "rare" },
          "ilvl": { "min": 60, "max": 80 },
          "quality": { "min": 10 }
        }
      }
    }
  },
  "sort": { "price": "asc" }
}"#;

    #[test]
    fn serializes_full_query_golden() {
        let body = build_search_body(&base_query()).unwrap();
        let got = serde_json::to_string_pretty(&body).unwrap();
        let want: Value = serde_json::from_str(GOLDEN_BODY).unwrap();
        assert_eq!(got, serde_json::to_string_pretty(&want).unwrap());
    }

    #[test]
    fn count_group_serializes_value_min() {
        let mut q = base_query();
        q.groups[0].kind = GroupKind::Count(2);
        let body = build_search_body(&q).unwrap();
        let group = &body["query"]["stats"][0];
        assert_eq!(group["type"], json!("count"));
        assert_eq!(group["value"], json!({ "min": 2 }));
        assert_eq!(group["filters"].as_array().unwrap().len(), 2);
    }

    #[test]
    fn weighted_sum_degrades_to_and() {
        // The official API rejects "weighted" group types (verified live);
        // the builder must not emit them.
        let mut q = base_query();
        q.groups[0].kind = GroupKind::WeightedSum;
        let body = build_search_body(&q).unwrap();
        assert_eq!(body["query"]["stats"][0]["type"], json!("and"));
        let s = serde_json::to_string(&body).unwrap();
        assert!(!s.contains("weighted"));
    }

    #[test]
    fn pseudo_folding_applied_through_builder() {
        let mut q = base_query();
        q.groups[0].filters = vec![
            filter("fire_resonance_%", Some(25.0), None),
            filter("cold_resonance_%", Some(20.0), None),
            filter("lightning_resonance_%", Some(10.0), None),
        ];
        let body = build_search_body(&q).unwrap();
        let filters = body["query"]["stats"][0]["filters"].as_array().unwrap();
        assert_eq!(filters.len(), 1);
        assert_eq!(
            filters[0]["id"],
            json!("pseudo.pseudo_total_elemental_resistance")
        );
        assert_eq!(filters[0]["value"]["min"], json!(55.0));
    }

    #[test]
    fn unknown_stat_is_error() {
        let mut q = base_query();
        q.groups[0].filters = vec![filter("no_such_stat", Some(1.0), None)];
        let err = build_search_body(&q).unwrap_err();
        assert!(matches!(err, TradeError::UnknownStat(_)), "{err:?}");
    }

    #[test]
    fn status_mapping() {
        assert_eq!(status_option(SellerStatus::Any), "any");
        assert_eq!(status_option(SellerStatus::Online), "online");
        assert_eq!(status_option(SellerStatus::InstantBuyout), "securable");
        assert_eq!(status_option(SellerStatus::OnlineInLeague), "securable");
    }

    #[test]
    fn rarity_mapping_drops_unsupported() {
        assert_eq!(rarity_option(Rarity::Rare), Some("rare"));
        assert_eq!(rarity_option(Rarity::Unique), Some("unique"));
        assert_eq!(rarity_option(Rarity::Currency), None);
        assert_eq!(rarity_option(Rarity::Gem), None);
        let mut q = base_query();
        q.rarity = Some(Rarity::Currency);
        let body = build_search_body(&q).unwrap();
        assert!(body["query"]["filters"]["type_filters"]["filters"]
            .get("rarity")
            .is_none());
    }

    #[test]
    fn price_currency_filter_only_for_non_chaos() {
        let mut q = base_query();
        assert!(build_search_body(&q)
            .unwrap()
            .get("query")
            .unwrap()
            .get("filters")
            .unwrap()
            .get("trade_filters")
            .is_none());
        q.price_currency = "divine".into();
        let body = build_search_body(&q).unwrap();
        assert_eq!(
            body["query"]["filters"]["trade_filters"]["filters"]["price"]["option"],
            json!("divine")
        );
    }

    #[test]
    fn empty_groups_emit_empty_and_group() {
        let mut q = base_query();
        q.groups.clear();
        let body = build_search_body(&q).unwrap();
        assert_eq!(body["query"]["stats"], json!([{ "type": "and", "filters": [] }]));
    }

    #[test]
    fn no_sort_when_not_sorting_by_price() {
        let mut q = base_query();
        q.sort_by_price = false;
        let body = build_search_body(&q).unwrap();
        assert!(body.get("sort").is_none());
    }

    #[test]
    fn search_url_encodes_league() {
        assert_eq!(
            search_url("https://www.pathofexile.com/api/trade2", "Conquerors of Wraeclast"),
            "https://www.pathofexile.com/api/trade2/search/poe2/Conquerors%20of%20Wraeclast"
        );
    }

    #[test]
    fn deeplinks() {
        let q = base_query();
        let link = deeplink("https://www.pathofexile.com", &q).unwrap();
        assert!(link.starts_with(
            "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast?q="
        ));
        assert_eq!(
            deeplink_for_query_id("https://www.pathofexile.com", "Conquerors of Wraeclast", "abc123"),
            "https://www.pathofexile.com/trade2/search/poe2/Conquerors%20of%20Wraeclast/abc123"
        );
    }
}