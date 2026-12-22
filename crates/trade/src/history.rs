//! Price-history stub (F7 groundwork).
//!
//! The official trade API has no public price-history endpoint, so history
//! comes from external sources (poe.ninja-style). This module defines the
//! [`PriceHistorySource`] trait plus a [`MockSource`] for tests/UI work; a
//! live source (HTTP poller, cache) can be plugged in later without touching
//! callers.

use std::collections::BTreeMap;

use crate::error::TradeError;

/// One observed price point.
#[derive(Debug, Clone, PartialEq)]
pub struct PricePoint {
    /// Unix timestamp (seconds) of the observation.
    pub timestamp: i64,
    /// Observed price value.
    pub price: f64,
    /// Currency the price was quoted in (e.g. `"chaos"`).
    pub currency: String,
}

/// Requested history window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HistoryWindow {
    Day,
    Week,
    Month,
    Year,
}

impl HistoryWindow {
    /// Window length in days.
    pub fn days(&self) -> u32 {
        match self {
            HistoryWindow::Day => 1,
            HistoryWindow::Week => 7,
            HistoryWindow::Month => 30,
            HistoryWindow::Year => 365,
        }
    }
}

/// A source of price history for an arbitrary key (item name, stat, currency
/// pair, …). Implementations must not panic; failures map to [`TradeError`].
pub trait PriceHistorySource: Send + Sync {
    /// History points for `key` within `window`, oldest first.
    /// An empty vec means "no data", not an error.
    fn history(&self, key: &str, window: HistoryWindow) -> Result<Vec<PricePoint>, TradeError>;
}

/// In-memory source for tests and UI development.
#[derive(Debug, Default)]
pub struct MockSource {
    points: BTreeMap<String, Vec<PricePoint>>,
}

impl MockSource {
    pub fn new() -> Self {
        Self::default()
    }

    /// Register history points for a key (replaces any previous entry).
    pub fn insert(&mut self, key: impl Into<String>, points: Vec<PricePoint>) {
        self.points.insert(key.into(), points);
    }

    /// Generate a synthetic series: `count` daily points ending at `end_ts`,
    /// drifting around `base` by `±drift` deterministically.
    pub fn synth(key: impl Into<String>, base: f64, drift: f64, count: usize, end_ts: i64) -> Self {
        let mut src = Self::new();
        let points = (0..count)
            .map(|i| PricePoint {
                timestamp: end_ts - ((count - 1 - i) as i64) * 86_400,
                // deterministic zig-zag in [-drift, +drift]
                price: base + drift * (((i * 37) % 100) as f64 / 50.0 - 1.0),
                currency: "chaos".into(),
            })
            .collect();
        src.insert(key, points);
        src
    }
}

impl PriceHistorySource for MockSource {
    fn history(&self, key: &str, _window: HistoryWindow) -> Result<Vec<PricePoint>, TradeError> {
        // MockSource stores full series and ignores the window; live sources
        // filter by `window.days()`.
        Ok(self.points.get(key).cloned().unwrap_or_default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_source_returns_inserted_points() {
        let mut src = MockSource::new();
        src.insert(
            "divine/chaos",
            vec![
                PricePoint { timestamp: 100, price: 150.0, currency: "chaos".into() },
                PricePoint { timestamp: 200, price: 160.0, currency: "chaos".into() },
            ],
        );
        let pts = src.history("divine/chaos", HistoryWindow::Week).unwrap();
        assert_eq!(pts.len(), 2);
        assert_eq!(pts[1].price, 160.0);
    }

    #[test]
    fn mock_source_unknown_key_is_empty_not_error() {
        let src = MockSource::new();
        assert!(src.history("nope", HistoryWindow::Month).unwrap().is_empty());
    }

    #[test]
    fn synth_series_is_deterministic_and_ordered() {
        let a = MockSource::synth("k", 100.0, 10.0, 30, 1_000_000);
        let b = MockSource::synth("k", 100.0, 10.0, 30, 1_000_000);
        let pa = a.history("k", HistoryWindow::Month).unwrap();
        let pb = b.history("k", HistoryWindow::Month).unwrap();
        assert_eq!(pa, pb);
        assert_eq!(pa.len(), 30);
        assert!(pa.windows(2).all(|w| w[0].timestamp < w[1].timestamp));
        assert!(pa.iter().all(|p| (p.price - 100.0).abs() <= 10.0));
    }

    #[test]
    fn window_days() {
        assert_eq!(HistoryWindow::Day.days(), 1);
        assert_eq!(HistoryWindow::Week.days(), 7);
        assert_eq!(HistoryWindow::Month.days(), 30);
        assert_eq!(HistoryWindow::Year.days(), 365);
    }
}