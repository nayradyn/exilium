//! Live smoke check against the official PoE2 trade API (read-only).
//!
//! Run manually (hits the network, not part of `cargo test`):
//!
//! ```sh
//! cargo run --example live_search -- "Conquerors of Wraeclast"
//! ```
//!
//! Submits one search + one batched fetch (3 listings) and prints the results.

use exilium_data::{GroupKind, Rarity, SellerStatus, StatFilter, StatGroup, TradeQuery};
use exilium_trade::{cheapest, Rates};

fn main() -> Result<(), exilium_trade::TradeError> {
    let league = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Conquerors of Wraeclast".into());

    let query = TradeQuery {
        name: None,
        category: Some("armour.chest".into()),
        rarity: Some(Rarity::Rare),
        ilvl_min: Some(60),
        ilvl_max: None,
        quality_min: None,
        groups: vec![StatGroup {
            kind: GroupKind::And,
            target: None,
            filters: vec![StatFilter {
                stat: "life".into(),
                min: Some(70.0),
                max: None,
            }],
        }],
        status: SellerStatus::Online,
        league: league.clone(),
        price_currency: "chaos".into(),
        sort_by_price: true,
    };

    let client = exilium_trade::TradeClient::new(&league)?;
    let search = client.search(&query)?;
    println!(
        "search id={} total={} results={}",
        search.id,
        search.total,
        search.result.len()
    );
    println!("deeplink: {}", client.deeplink_for_query_id(&search.id));

    let listings = client.full_search_top(&query, 3)?;
    for l in &listings {
        println!(
            "- {:?} {:?} {} | {} | online={:?} status={:?} | {}",
            l.price_amount,
            l.price_currency,
            l.item_name,
            l.seller,
            l.account_online,
            l.account_status,
            l.item
                .as_ref()
                .map(|i| format!("ilvl {} mods {}", i.ilvl, i.mods.len()))
                .unwrap_or_default()
        );
    }

    // Rates are league-economy values; these are placeholders for the demo.
    let rates = Rates::new(80.0, 200.0);
    if let Some(best) = cheapest(&listings, &rates) {
        println!(
            "cheapest: {:?} {} (~{:?} chaos equiv)",
            best.price_amount,
            best.price_currency.as_deref().unwrap_or("?"),
            exilium_trade::listing_chaos_price(best, &rates)
        );
    }
    Ok(())
}