//! Price conversion helpers: chaos ↔ exalted ↔ divine with user-supplied
//! exchange rates, plus cheapest-listing and total-cost helpers.
//!
//! The official trade API prices listings in whatever currency the seller
//! chose (`chaos`, `regal`, `exalted`, `divine`, …). To compare or total
//! listings, convert everything to a common currency (chaos) using rates the
//! user configures (or that a poe.ninja-style source refreshes).

use crate::client::Listing;

/// Exchange rates expressed as chaos equivalents.
///
/// `chaos_per_exalted` / `chaos_per_divine` are league-economy values the
/// caller supplies (e.g. refreshed from poe.ninja); this crate never hardcodes
/// them.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rates {
    /// How many chaos orbs one exalted orb is worth.
    pub chaos_per_exalted: f64,
    /// How many chaos orbs one divine orb is worth.
    pub chaos_per_divine: f64,
}

impl Rates {
    pub fn new(chaos_per_exalted: f64, chaos_per_divine: f64) -> Self {
        Self {
            chaos_per_exalted,
            chaos_per_divine,
        }
    }
}

/// Normalize a trade-API currency name: lowercase, drop "orb"/"of" noise.
fn norm_currency(currency: &str) -> String {
    currency
        .to_lowercase()
        .replace(['-', '_'], " ")
        .split_whitespace()
        .filter(|w| !matches!(*w, "orb" | "of" | "the"))
        .collect::<Vec<_>>()
        .join("")
}

/// Chaos-equivalent of `amount` of `currency`, or `None` for currencies this
/// helper doesn't know (regal, altar, …).
pub fn to_chaos(amount: f64, currency: &str, rates: &Rates) -> Option<f64> {
    match norm_currency(currency).as_str() {
        "chaos" => Some(amount),
        "exalted" => Some(amount * rates.chaos_per_exalted),
        "divine" => Some(amount * rates.chaos_per_divine),
        _ => None,
    }
}

/// Convert `amount` of `from` into `to` using [`Rates`].
pub fn convert(amount: f64, from: &str, to: &str, rates: &Rates) -> Option<f64> {
    let in_chaos = to_chaos(amount, from, rates)?;
    to_chaos(1.0, to, rates).map(|per| in_chaos / per)
}

/// Chaos-equivalent price of a listing, or `None` when unpriced/unknown.
pub fn listing_chaos_price(listing: &Listing, rates: &Rates) -> Option<f64> {
    match (listing.price_amount, listing.price_currency.as_deref()) {
        (Some(amount), Some(currency)) => to_chaos(amount, currency, rates),
        _ => None,
    }
}

/// The cheapest priced listing (by chaos equivalent); `None` when no listing
/// is priced in a convertible currency. Ties resolve to the first listing.
pub fn cheapest<'a>(listings: &'a [Listing], rates: &Rates) -> Option<&'a Listing> {
    listings
        .iter()
        .filter_map(|l| Some((l, listing_chaos_price(l, rates)?)))
        .reduce(|best, cur| if cur.1 < best.1 { cur } else { best })
        .map(|(l, _)| l)
}

/// Total chaos cost of all priced listings (unpriced/unknown-currency
/// listings contribute 0).
pub fn total_cost(listings: &[Listing], rates: &Rates) -> f64 {
    listings
        .iter()
        .filter_map(|l| listing_chaos_price(l, rates))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::client::Listing;

    fn rates() -> Rates {
        Rates::new(80.0, 200.0) // 1 exalted = 80c, 1 divine = 200c
    }

    fn listing(amount: Option<f64>, currency: Option<&str>) -> Listing {
        Listing {
            id: "x".into(),
            price_amount: amount,
            price_currency: currency.map(|c| c.into()),
            seller: "s".into(),
            character_name: None,
            account_online: None,
            account_status: None,
            whisper: None,
            item_name: "i".into(),
            indexed: None,
            is_instant_buyout: false,
            item: None,
        }
    }

    #[test]
    fn chaos_conversions() {
        let r = rates();
        assert_eq!(to_chaos(5.0, "chaos", &r), Some(5.0));
        assert_eq!(to_chaos(2.0, "exalted", &r), Some(160.0));
        assert_eq!(to_chaos(1.5, "divine", &r), Some(300.0));
        assert_eq!(to_chaos(1.0, "Chaos Orb", &r), Some(1.0));
        assert_eq!(to_chaos(1.0, "regal", &r), None);
        assert_eq!(to_chaos(1.0, "mirror", &r), None);
    }

    #[test]
    fn convert_between_currencies() {
        let r = rates();
        // 1 divine = 200c = 2.5 exalted
        assert_eq!(convert(1.0, "divine", "exalted", &r), Some(2.5));
        assert_eq!(convert(160.0, "chaos", "exalted", &r), Some(2.0));
        assert_eq!(convert(1.0, "regal", "chaos", &r), None);
    }

    #[test]
    fn cheapest_picks_lowest_chaos_equivalent() {
        let r = rates();
        let listings = vec![
            listing(Some(2.0), Some("exalted")), // 160c
            listing(Some(300.0), Some("chaos")), // 300c
            listing(Some(1.0), Some("divine")),  // 200c
            listing(None, None),                 // unpriced: ignored
            listing(Some(5.0), Some("regal")),   // unknown currency: ignored
        ];
        let best = cheapest(&listings, &r).expect("cheapest");
        assert_eq!(best.price_amount, Some(2.0));
        assert_eq!(best.price_currency.as_deref(), Some("exalted"));
    }

    #[test]
    fn cheapest_none_when_nothing_convertible() {
        let r = rates();
        let listings = vec![listing(None, None), listing(Some(1.0), Some("regal"))];
        assert!(cheapest(&listings, &r).is_none());
    }

    #[test]
    fn total_cost_sums_priced_listings() {
        let r = rates();
        let listings = vec![
            listing(Some(1.0), Some("chaos")),   // 1c
            listing(Some(1.0), Some("exalted")), // 80c
            listing(Some(1.0), Some("divine")),  // 200c
            listing(None, None),                 // 0c
        ];
        assert_eq!(total_cost(&listings, &r), 281.0);
    }
}