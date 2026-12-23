//! Facade traits and view structs: the only surface through which `exilium-ui`
//! talks to the rest of the application.
//!
//! `exilium-ui` is deliberately ignorant of `exilium-trade`, `exilium-craft` and `exilium-game`
//! so it compiles and tests standalone. The app crate owns the real backends
//! and maps their domain types onto the serde-friendly `*View` structs here:
//!
//! | Real type (app crate)                 | UI view type           |
//! |---------------------------------------|------------------------|
//! | `exilium_trade::Listing`                   | [`ListingView`]        |
//! | `exilium_trade::history::PricePoint`       | [`HistoryPoint`]       |
//! | `exilium_craft::calculator::CalcOutcome`   | [`CalcView`] / [`CalcResultView`] |
//! | `exilium_craft::emulator::ItemSnapshot`    | [`ItemState`]          |
//! | `exilium_craft::emulator::Change`          | [`ChangeView`]         |
//! | `exilium_craft::simulator::Summary`        | [`SimResultView`]      |
//! | `exilium_game::GameReader`                 | [`GameBackend`]        |
//!
//! [`NullTradeBackend`], [`NullCraftBackend`] and [`NullGameBackend`] are
//! deterministic in-memory stand-ins used by unit tests (and by the demo
//! binary) so the whole view-model layer can be driven headlessly.

use std::collections::BTreeMap;
use std::fmt;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use thiserror::Error;
use exilium_data::{Item, TradeQuery};

use crate::hotkeys::HotkeyAction;

pub type BackendResult<T> = Result<T, UiError>;

/// Errors surfaced to the UI. Nothing here panics in the UI thread; backends
/// convert their own errors into one of these variants.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum UiError {
    /// The feature has no backend wired yet, or the backend cannot serve it.
    #[error("backend unavailable: {0}")]
    Unavailable(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    Invalid(String),
    #[error("backend error: {0}")]
    Backend(String),
}

impl UiError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        UiError::Invalid(msg.into())
    }

    pub fn unavailable(msg: impl Into<String>) -> Self {
        UiError::Unavailable(msg.into())
    }
}

// ---------------------------------------------------------------------------
// Trade views
// ---------------------------------------------------------------------------

/// Seller presence as shown in the results table "status" column.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ListingStatus {
    Online,
    Afk,
    Offline,
    #[default]
    Unknown,
}

impl ListingStatus {
    pub fn label(self) -> &'static str {
        match self {
            ListingStatus::Online => "online",
            ListingStatus::Afk => "afk",
            ListingStatus::Offline => "offline",
            ListingStatus::Unknown => "unknown",
        }
    }

    pub fn is_online(self) -> bool {
        matches!(self, ListingStatus::Online)
    }
}

impl fmt::Display for ListingStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

/// One trade listing as the results table renders it.
///
/// Integration: map `exilium-trade`'s listing type onto this (price in the listing's
/// currency, seller account name, presence, the ready-to-paste whisper text and
/// an optional wiki link for the item name).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ListingView {
    #[serde(default)]
    pub id: String,
    pub price: f64,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub seller: String,
    #[serde(default)]
    pub status: ListingStatus,
    #[serde(default)]
    pub item_name: String,
    #[serde(default)]
    pub ilvl: Option<u16>,
    #[serde(default)]
    pub stock: Option<u32>,
    /// Pre-formatted whisper message; copied to the clipboard by the UI.
    #[serde(default)]
    pub whisper: String,
    /// Optional per-listing wiki URL (falls back to the checked item's URL).
    #[serde(default)]
    pub wiki_url: Option<String>,
    #[serde(default)]
    pub listed_at: Option<String>,
    #[serde(default)]
    pub note: Option<String>,
}

impl ListingView {
    pub fn new(
        id: impl Into<String>,
        price: f64,
        currency: impl Into<String>,
        seller: impl Into<String>,
        status: ListingStatus,
    ) -> Self {
        Self {
            id: id.into(),
            price,
            currency: currency.into(),
            seller: seller.into(),
            status,
            item_name: String::new(),
            ilvl: None,
            stock: None,
            whisper: String::new(),
            wiki_url: None,
            listed_at: None,
            note: None,
        }
    }

    pub fn with_item_name(mut self, name: impl Into<String>) -> Self {
        self.item_name = name.into();
        self
    }

    pub fn with_ilvl(mut self, ilvl: u16) -> Self {
        self.ilvl = Some(ilvl);
        self
    }

    pub fn with_whisper(mut self, whisper: impl Into<String>) -> Self {
        self.whisper = whisper.into();
        self
    }

    pub fn with_wiki(mut self, url: impl Into<String>) -> Self {
        self.wiki_url = Some(url.into());
        self
    }

    pub fn with_stock(mut self, stock: u32) -> Self {
        self.stock = Some(stock);
        self
    }

    /// `"12.5 chaos"` style label for tooltips / summaries.
    pub fn price_label(&self) -> String {
        format!("{} {}", format_price(self.price), self.currency)
    }
}

/// Compact human formatting for prices (integers stay integral, small
/// fractions get two decimals).
pub fn format_price(price: f64) -> String {
    if !price.is_finite() {
        return "—".to_owned();
    }
    if price.fract().abs() < 1e-9 {
        format!("{price:.0}")
    } else if price.abs() >= 100.0 {
        format!("{price:.1}")
    } else {
        format!("{price:.2}")
    }
}

/// One point of market history (day bucket). Rendered as a small strip in the
/// price-check window when loaded.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct HistoryPoint {
    #[serde(default)]
    pub day: String,
    pub price: f64,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub listings: u32,
}

// ---------------------------------------------------------------------------
// Craft views (defined unconditionally so the facade compiles without the
// `crafting` feature; the crafting tab UI itself is feature-gated)
// ---------------------------------------------------------------------------

/// Mutable emulator state. Integration: `ItemState` wraps (or is mapped from)
/// `exilium-craft`'s emulator snapshot; `revision` bumps on every applied method and
/// is what the emulator history uses as its change marker.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ItemState {
    pub item: Item,
    #[serde(default)]
    pub revision: u64,
    #[serde(default)]
    pub label: Option<String>,
}

impl ItemState {
    pub fn new(item: Item) -> Self {
        Self {
            item,
            revision: 0,
            label: None,
        }
    }

    pub fn with_label(mut self, label: impl Into<String>) -> Self {
        self.label = Some(label.into());
        self
    }
}

fn default_true() -> bool {
    true
}

/// One editable stat requirement inside a group.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct StatReqView {
    #[serde(default)]
    pub stat: String,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    #[serde(default = "default_true")]
    pub enabled: bool,
}

impl StatReqView {
    pub fn new(stat: impl Into<String>, min: Option<f64>) -> Self {
        Self {
            stat: stat.into(),
            min,
            max: None,
            enabled: true,
        }
    }

    /// True when this requirement is enabled, names a stat, and `value` lies in
    /// its min/max window.
    pub fn matches_value(&self, value: f64) -> bool {
        if !self.enabled || self.stat.is_empty() {
            return false;
        }
        let above = self.min.map_or(true, |m| value >= m);
        let below = self.max.map_or(true, |m| value <= m);
        above && below
    }
}

/// Group combinator, mirroring the calculator's and/or/not rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ReqKind {
    And,
    Or,
    Not,
}

impl ReqKind {
    pub const ALL: [ReqKind; 3] = [ReqKind::And, ReqKind::Or, ReqKind::Not];

    pub fn label(self) -> &'static str {
        match self {
            ReqKind::And => "AND",
            ReqKind::Or => "OR",
            ReqKind::Not => "NOT",
        }
    }
}

/// One requirement group row: a combinator plus its stat filters.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReqGroupView {
    pub kind: ReqKind,
    #[serde(default)]
    pub filters: Vec<StatReqView>,
}

impl ReqGroupView {
    pub fn new(kind: ReqKind) -> Self {
        Self {
            kind,
            filters: Vec::new(),
        }
    }

    /// Filters that actually take part in an odds calculation.
    pub fn active_filters(&self) -> impl Iterator<Item = &StatReqView> {
        self.filters
            .iter()
            .filter(|f| f.enabled && !f.stat.trim().is_empty())
    }

    pub fn active_count(&self) -> usize {
        self.active_filters().count()
    }
}

/// Result of `CraftBackend::calculator_prefill`: the calculator's starting
/// requirement groups, open affix counts, available methods and initial readout.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CalcView {
    #[serde(default)]
    pub groups: Vec<ReqGroupView>,
    #[serde(default)]
    pub odds: Option<f64>,
    #[serde(default)]
    pub expected_cost: Option<f64>,
    pub currency: String,
    #[serde(default)]
    pub open_prefixes: Option<u8>,
    #[serde(default)]
    pub open_suffixes: Option<u8>,
    /// Method names for the method picker dropdown.
    #[serde(default)]
    pub methods: Vec<String>,
    #[serde(default)]
    pub base_cost: Option<f64>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Default for CalcView {
    fn default() -> Self {
        Self {
            groups: Vec::new(),
            odds: None,
            expected_cost: None,
            currency: "chaos".to_owned(),
            open_prefixes: None,
            open_suffixes: None,
            methods: Vec::new(),
            base_cost: None,
            notes: Vec::new(),
        }
    }
}

/// Request sent back to the calculator after the user edits requirements.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CalcRequest {
    #[serde(default)]
    pub groups: Vec<ReqGroupView>,
    #[serde(default)]
    pub method: Option<String>,
}

/// Recalculated readout. `odds` is a probability in `[0, 1]`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CalcResultView {
    #[serde(default)]
    pub odds: Option<f64>,
    #[serde(default)]
    pub expected_cost: Option<f64>,
    pub currency: String,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl Default for CalcResultView {
    fn default() -> Self {
        Self {
            odds: None,
            expected_cost: None,
            currency: "chaos".to_owned(),
            notes: Vec::new(),
        }
    }
}

/// One item change produced by applying a crafting method (emulator log row).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChangeView {
    #[serde(default)]
    pub field: String,
    #[serde(default)]
    pub before: String,
    #[serde(default)]
    pub after: String,
    #[serde(default)]
    pub summary: String,
}

impl ChangeView {
    pub fn new(
        field: impl Into<String>,
        before: impl Into<String>,
        after: impl Into<String>,
        summary: impl Into<String>,
    ) -> Self {
        Self {
            field: field.into(),
            before: before.into(),
            after: after.into(),
            summary: summary.into(),
        }
    }
}

/// Generic method inputs (e.g. `"quality" -> "20"`). Data-driven so new
/// currencies/params do not require UI changes.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct MethodParams {
    #[serde(default)]
    pub values: BTreeMap<String, String>,
}

impl MethodParams {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.values.insert(key.into(), value.into());
        self
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str)
    }

    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }
}

/// What to simulate: current emulator state, chosen method, the target
/// requirement groups and a step cap.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SimSpec {
    pub state: ItemState,
    pub method: String,
    #[serde(default)]
    pub target: Vec<ReqGroupView>,
    #[serde(default = "default_sim_steps")]
    pub max_steps: u32,
    #[serde(default = "default_true")]
    pub stop_on_success: bool,
}

fn default_sim_steps() -> u32 {
    100
}

impl SimSpec {
    pub fn new(state: ItemState, method: impl Into<String>) -> Self {
        Self {
            state,
            method: method.into(),
            target: Vec::new(),
            max_steps: default_sim_steps(),
            stop_on_success: true,
        }
    }
}

/// One bar of the simulator's outcome/cost distribution.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BucketView {
    #[serde(default)]
    pub label: String,
    #[serde(default)]
    pub count: u32,
}

/// Aggregated simulator output.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SimResultView {
    pub trials: u32,
    #[serde(default)]
    pub successes: u32,
    /// Fraction of trials that reached the target, in `[0, 1]`.
    #[serde(default)]
    pub success_rate: f64,
    #[serde(default)]
    pub avg_cost: f64,
    #[serde(default)]
    pub median_cost: Option<f64>,
    #[serde(default)]
    pub p90_cost: Option<f64>,
    #[serde(default)]
    pub currency: String,
    #[serde(default)]
    pub distribution: Vec<BucketView>,
    #[serde(default)]
    pub notes: Vec<String>,
}

impl SimResultView {
    pub fn currency_or_default(&self) -> &str {
        if self.currency.is_empty() {
            "chaos"
        } else {
            &self.currency
        }
    }
}

// ---------------------------------------------------------------------------
// Backend traits
// ---------------------------------------------------------------------------

/// Trade search facade. Integration maps `TradeQuery` onto the exilium-trade query
/// builder and `exilium_trade::Listing` onto [`ListingView`].
pub trait TradeBackend: Send + Sync {
    /// Run a search; may return listings in any order (the UI sorts by price
    /// when `query.sort_by_price` is set).
    fn search(&self, query: &TradeQuery) -> BackendResult<Vec<ListingView>>;

    /// Recent price history for the query (up to `limit` points).
    fn history(&self, query: &TradeQuery, limit: usize) -> BackendResult<Vec<HistoryPoint>>;
}

/// Crafting facade (calculator / emulator / simulator). Integration maps each
/// method onto the corresponding exilium-craft entry point.
pub trait CraftBackend: Send + Sync {
    /// Initial calculator state for an item (groups, open affixes, methods).
    fn calculator_prefill(&self, item: &Item) -> CalcView;

    /// Apply a crafting method to the emulator state, returning the displayable
    /// changes. On `Err` the caller restores its snapshot.
    fn apply_method(
        &self,
        state: &mut ItemState,
        method: &str,
        params: &MethodParams,
    ) -> BackendResult<Vec<ChangeView>>;

    /// Run a seeded mass simulation.
    fn simulate(&self, spec: &SimSpec, seed: u64, trials: u32) -> BackendResult<SimResultView>;

    /// Recalculate odds/expected cost after requirements or method change.
    /// Optional extension to the three core methods; the default reports
    /// "unavailable" so minimal backends still compile.
    fn recalculate(&self, _item: &Item, _request: &CalcRequest) -> BackendResult<CalcResultView> {
        Err(UiError::unavailable("craft calculator"))
    }
}

/// Callback a game backend invokes when a global hotkey fires. The app passes
/// one that forwards into its channel; callbacks must not block.
pub type HotkeyCallback = Box<dyn Fn(HotkeyAction) + Send + Sync + 'static>;

/// Game facade: global hotkeys and "what is under the cursor".
/// Integration wraps `exilium-game`'s hotkey registry and `GameReader`.
pub trait GameBackend: Send + Sync {
    /// Register the UI's hotkey callback. Implementations may call it from any
    /// thread.
    fn on_hotkey(&self, cb: HotkeyCallback);

    /// Read the hovered item from the game (memory or hook). `None` when
    /// nothing is hovered or the reader is unavailable.
    fn hovered_item(&self) -> Option<Item>;

    /// Clipboard fallback for when memory reading is unavailable: parse an item
    /// link/tooltip from the clipboard. Default: no clipboard support.
    fn clipboard_item(&self) -> Option<Item> {
        None
    }

    /// Optional hideout travel (F8 quick action). Default: unavailable.
    fn travel_to_hideout(&self) -> BackendResult<()> {
        Err(UiError::unavailable("hideout travel"))
    }
}

// ---------------------------------------------------------------------------
// Null implementations (tests / demo binary)
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
struct TradeLog {
    queries: Vec<TradeQuery>,
    history_limits: Vec<usize>,
}

/// No-op trade backend: returns the listings it was constructed with (none by
/// default) and records every query for assertions. Cheap to clone (shared
/// log + listings), so tests can keep a handle after handing it to the app.
#[derive(Default)]
pub struct NullTradeBackend {
    listings: Arc<Vec<ListingView>>,
    log: Arc<Mutex<TradeLog>>,
}

impl Clone for NullTradeBackend {
    fn clone(&self) -> Self {
        Self {
            listings: Arc::clone(&self.listings),
            log: Arc::clone(&self.log),
        }
    }
}

impl NullTradeBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn with_listings(listings: Vec<ListingView>) -> Self {
        Self {
            listings: Arc::new(listings),
            log: Arc::new(Mutex::new(TradeLog::default())),
        }
    }

    pub fn last_query(&self) -> Option<TradeQuery> {
        self.log.lock().unwrap().queries.last().cloned()
    }

    pub fn search_calls(&self) -> usize {
        self.log.lock().unwrap().queries.len()
    }

    pub fn last_history_limit(&self) -> Option<usize> {
        self.log.lock().unwrap().history_limits.last().copied()
    }
}

impl TradeBackend for NullTradeBackend {
    fn search(&self, query: &TradeQuery) -> BackendResult<Vec<ListingView>> {
        self.log.lock().unwrap().queries.push(query.clone());
        Ok(self.listings.as_ref().clone())
    }

    fn history(&self, query: &TradeQuery, limit: usize) -> BackendResult<Vec<HistoryPoint>> {
        let mut log = self.log.lock().unwrap();
        log.queries.push(query.clone());
        log.history_limits.push(limit);
        Ok(Vec::new())
    }
}

#[derive(Debug, Default)]
struct CraftLog {
    prefill_calls: usize,
    recalc_calls: usize,
    apply_calls: usize,
    simulate_calls: usize,
    last_calc_request: Option<CalcRequest>,
    last_applied_method: Option<String>,
    last_sim_method: Option<String>,
    last_sim_seed: Option<u64>,
    last_sim_trials: Option<u32>,
}

/// Placeholder craft backend for tests and the demo binary.
///
/// It performs **no game math**: prefill copies the item's mods into one AND
/// group, recalculation returns a deterministic placeholder estimate
/// (`1/(1+n)` odds, `100*(1+n)` cost, flagged in `notes`), `apply_method` only
/// bumps [`ItemState::revision`] and records a synthetic change, and
/// `simulate` returns a fixed 50% success distribution. Real odds/costs come
/// from the `exilium-craft` backend wired in the app crate.
pub struct NullCraftBackend {
    methods: Vec<String>,
    log: Mutex<CraftLog>,
}

impl Default for NullCraftBackend {
    fn default() -> Self {
        Self::new()
    }
}

impl NullCraftBackend {
    pub fn new() -> Self {
        Self {
            methods: Vec::new(),
            log: Mutex::new(CraftLog::default()),
        }
    }

    /// Configure the method names offered by the method picker.
    pub fn with_methods(methods: Vec<String>) -> Self {
        Self {
            methods,
            log: Mutex::new(CraftLog::default()),
        }
    }

    pub fn prefill_calls(&self) -> usize {
        self.log.lock().unwrap().prefill_calls
    }

    pub fn recalc_calls(&self) -> usize {
        self.log.lock().unwrap().recalc_calls
    }

    pub fn apply_calls(&self) -> usize {
        self.log.lock().unwrap().apply_calls
    }

    pub fn simulate_calls(&self) -> usize {
        self.log.lock().unwrap().simulate_calls
    }

    pub fn last_calc_request(&self) -> Option<CalcRequest> {
        self.log.lock().unwrap().last_calc_request.clone()
    }

    pub fn last_applied_method(&self) -> Option<String> {
        self.log.lock().unwrap().last_applied_method.clone()
    }

    pub fn last_sim_method(&self) -> Option<String> {
        self.log.lock().unwrap().last_sim_method.clone()
    }

    pub fn last_sim_seed(&self) -> Option<u64> {
        self.log.lock().unwrap().last_sim_seed
    }

    pub fn last_sim_trials(&self) -> Option<u32> {
        self.log.lock().unwrap().last_sim_trials
    }
}

impl CraftBackend for NullCraftBackend {
    fn calculator_prefill(&self, item: &Item) -> CalcView {
        self.log.lock().unwrap().prefill_calls += 1;
        let filters: Vec<StatReqView> = item
            .mods
            .iter()
            .map(|m| StatReqView::new(m.stat.clone(), Some(m.value)))
            .collect();
        let groups = if filters.is_empty() {
            Vec::new()
        } else {
            vec![ReqGroupView {
                kind: ReqKind::And,
                filters,
            }]
        };
        CalcView {
            groups,
            odds: None,
            expected_cost: None,
            currency: "chaos".to_owned(),
            open_prefixes: None,
            open_suffixes: None,
            methods: self.methods.clone(),
            base_cost: None,
            notes: vec!["null craft backend: prefill from item mods only".to_owned()],
        }
    }

    fn apply_method(
        &self,
        state: &mut ItemState,
        method: &str,
        _params: &MethodParams,
    ) -> BackendResult<Vec<ChangeView>> {
        {
            let mut log = self.log.lock().unwrap();
            log.apply_calls += 1;
            log.last_applied_method = Some(method.to_owned());
        }
        let before = state.revision;
        state.revision += 1;
        Ok(vec![ChangeView::new(
            "revision",
            before.to_string(),
            state.revision.to_string(),
            format!("applied {method} (null backend)"),
        )])
    }

    fn simulate(&self, spec: &SimSpec, seed: u64, trials: u32) -> BackendResult<SimResultView> {
        {
            let mut log = self.log.lock().unwrap();
            log.simulate_calls += 1;
            log.last_sim_method = Some(spec.method.clone());
            log.last_sim_seed = Some(seed);
            log.last_sim_trials = Some(trials);
        }
        // Deterministic placeholder distribution (not game math).
        let low = trials / 4;
        let mid = trials / 2;
        let high = trials - low - mid;
        Ok(SimResultView {
            trials,
            successes: trials / 2,
            success_rate: 0.5,
            avg_cost: 10.0,
            median_cost: Some(10.0),
            p90_cost: Some(20.0),
            currency: "chaos".to_owned(),
            distribution: vec![
                BucketView {
                    label: "≤10".to_owned(),
                    count: low,
                },
                BucketView {
                    label: "11–20".to_owned(),
                    count: mid,
                },
                BucketView {
                    label: ">20".to_owned(),
                    count: high,
                },
            ],
            notes: vec!["null craft backend: placeholder simulation".to_owned()],
        })
    }

    fn recalculate(&self, _item: &Item, request: &CalcRequest) -> BackendResult<CalcResultView> {
        {
            let mut log = self.log.lock().unwrap();
            log.recalc_calls += 1;
            log.last_calc_request = Some(request.clone());
        }
        let active: usize = request.groups.iter().map(ReqGroupView::active_count).sum();
        let n = active as f64;
        Ok(CalcResultView {
            odds: Some(1.0 / (1.0 + n)),
            expected_cost: Some(100.0 * (1.0 + n)),
            currency: "chaos".to_owned(),
            notes: vec!["null craft backend: placeholder odds (not game math)".to_owned()],
        })
    }
}

#[derive(Default)]
struct GameStub {
    callbacks: Vec<Arc<dyn Fn(HotkeyAction) + Send + Sync>>,
    hovered: Option<Item>,
    clipboard: Option<Item>,
    on_hotkey_calls: usize,
    hideout_calls: usize,
}

/// In-memory game backend double: store a fake hovered item, trigger hotkeys
/// manually and inspect how many callbacks were registered.
#[derive(Clone, Default)]
pub struct NullGameBackend {
    inner: Arc<Mutex<GameStub>>,
}

impl NullGameBackend {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_hovered_item(&self, item: Option<Item>) {
        self.inner.lock().unwrap().hovered = item;
    }

    pub fn set_clipboard_item(&self, item: Option<Item>) {
        self.inner.lock().unwrap().clipboard = item;
    }

    /// Simulate a global hotkey press (invokes every registered callback).
    pub fn trigger_hotkey(&self, action: HotkeyAction) {
        let callbacks: Vec<Arc<dyn Fn(HotkeyAction) + Send + Sync>> = {
            let stub = self.inner.lock().unwrap();
            stub.callbacks.clone()
        };
        for cb in callbacks {
            cb(action);
        }
    }

    pub fn on_hotkey_calls(&self) -> usize {
        self.inner.lock().unwrap().on_hotkey_calls
    }

    pub fn callback_count(&self) -> usize {
        self.inner.lock().unwrap().callbacks.len()
    }

    pub fn hideout_calls(&self) -> usize {
        self.inner.lock().unwrap().hideout_calls
    }
}

impl GameBackend for NullGameBackend {
    fn on_hotkey(&self, cb: HotkeyCallback) {
        let mut stub = self.inner.lock().unwrap();
        stub.on_hotkey_calls += 1;
        stub.callbacks.push(Arc::from(cb));
    }

    fn hovered_item(&self) -> Option<Item> {
        self.inner.lock().unwrap().hovered.clone()
    }

    fn clipboard_item(&self) -> Option<Item> {
        self.inner.lock().unwrap().clipboard.clone()
    }

    fn travel_to_hideout(&self) -> BackendResult<()> {
        self.inner.lock().unwrap().hideout_calls += 1;
        Err(UiError::unavailable("hideout travel"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_support;

    #[test]
    fn listing_view_serde_roundtrip() {
        let listing = ListingView::new("l1", 12.5, "chaos", "seller_one", ListingStatus::Online)
            .with_item_name("Ornate Belt")
            .with_ilvl(68)
            .with_whisper("hi, I would like to buy your Ornate Belt")
            .with_stock(3);
        let json = serde_json::to_string(&listing).unwrap();
        let back: ListingView = serde_json::from_str(&json).unwrap();
        assert_eq!(back, listing);
        assert_eq!(listing.price_label(), "12.50 chaos");
        assert!(!listing.whisper.is_empty());
    }

    #[test]
    fn listing_view_deserializes_minimal_json_with_defaults() {
        let back: ListingView =
            serde_json::from_str(r#"{"price": 5.0, "currency": "divine"}"#).unwrap();
        assert_eq!(back.status, ListingStatus::Unknown);
        assert_eq!(back.seller, "");
        assert_eq!(back.stock, None);
        assert_eq!(back.price_label(), "5 divine");
    }

    #[test]
    fn format_price_is_compact() {
        assert_eq!(format_price(10.0), "10");
        assert_eq!(format_price(12.5), "12.50");
        assert_eq!(format_price(123.456), "123.5");
        assert_eq!(format_price(f64::NAN), "—");
    }

    #[test]
    fn null_trade_backend_records_query_and_returns_configured_listings() {
        let listings = vec![
            ListingView::new("b", 20.0, "chaos", "s2", ListingStatus::Online),
            ListingView::new("a", 10.0, "chaos", "s1", ListingStatus::Afk),
        ];
        let backend = NullTradeBackend::with_listings(listings.clone());
        let item = test_support::rare_item();
        let query = TradeQuery::from_item(&item);
        let found = backend.search(&query).unwrap();
        assert_eq!(found, listings);
        assert_eq!(backend.search_calls(), 1);
        assert_eq!(backend.last_query().unwrap().rarity, Some(exilium_data::Rarity::Rare));
        assert!(backend.history(&query, 30).unwrap().is_empty());
        assert_eq!(backend.last_history_limit(), Some(30));
    }

    #[test]
    fn stat_requirements_match_values_and_skip_disabled() {
        let req = StatReqView::new("life", Some(50.0));
        assert!(req.matches_value(50.0));
        assert!(!req.matches_value(49.0));

        let mut ranged = req.clone();
        ranged.max = Some(80.0);
        assert!(ranged.matches_value(70.0));
        assert!(!ranged.matches_value(90.0));

        let mut off = req.clone();
        off.enabled = false;
        assert!(!off.matches_value(60.0));
        assert!(!StatReqView::new("", Some(1.0)).matches_value(2.0));
    }

    #[test]
    fn req_group_counts_active_filters_only() {
        let mut group = ReqGroupView::new(ReqKind::Or);
        group.filters.push(StatReqView::new("life", Some(10.0)));
        let mut disabled = StatReqView::new("mana", None);
        disabled.enabled = false;
        group.filters.push(disabled);
        group.filters.push(StatReqView::new("   ", None));
        assert_eq!(group.active_count(), 1);
        assert_eq!(ReqKind::ALL.len(), 3);
        assert_eq!(ReqKind::Not.label(), "NOT");
    }

    #[test]
    fn method_params_store_key_values() {
        let params = MethodParams::new().with("quality", "20");
        assert_eq!(params.get("quality"), Some("20"));
        assert_eq!(params.get("missing"), None);
        assert!(!params.is_empty());

        let json = serde_json::to_string(&params).unwrap();
        let back: MethodParams = serde_json::from_str(&json).unwrap();
        assert_eq!(back, params);
    }

    #[test]
    fn calc_view_default_currency_is_chaos() {
        let view = CalcView::default();
        assert_eq!(view.currency, "chaos");
        assert!(view.groups.is_empty());
        assert_eq!(SimResultView::default().currency_or_default(), "chaos");
    }

    #[test]
    fn null_craft_backend_is_deterministic() {
        let backend = NullCraftBackend::with_methods(vec!["alchemy".into(), "chaos".into()]);
        let item = test_support::rare_item();

        let prefill = backend.calculator_prefill(&item);
        assert_eq!(backend.prefill_calls(), 1);
        assert_eq!(prefill.methods, vec!["alchemy".to_owned(), "chaos".to_owned()]);
        assert_eq!(prefill.groups.len(), 1);
        assert_eq!(prefill.groups[0].kind, ReqKind::And);
        assert_eq!(prefill.groups[0].filters.len(), item.mods.len());
        assert_eq!(prefill.groups[0].filters[0].min, Some(item.mods[0].value));

        let request = CalcRequest {
            groups: prefill.groups.clone(),
            method: Some("alchemy".into()),
        };
        let result = backend.recalculate(&item, &request).unwrap();
        assert_eq!(backend.recalc_calls(), 1);
        assert_eq!(backend.last_calc_request().unwrap(), request);
        assert_eq!(result.odds, Some(1.0 / (1.0 + item.mods.len() as f64)));

        let mut state = ItemState::new(item.clone());
        let changes = backend
            .apply_method(&mut state, "alchemy", &MethodParams::new())
            .unwrap();
        assert_eq!(backend.apply_calls(), 1);
        assert_eq!(backend.last_applied_method().as_deref(), Some("alchemy"));
        assert_eq!(state.revision, 1);
        assert_eq!(changes[0].field, "revision");
        assert_eq!(changes[0].after, "1");

        let spec = SimSpec::new(state, "alchemy");
        let sim = backend.simulate(&spec, 7, 100).unwrap();
        assert_eq!(backend.simulate_calls(), 1);
        assert_eq!(backend.last_sim_seed(), Some(7));
        assert_eq!(backend.last_sim_trials(), Some(100));
        assert_eq!(sim.trials, 100);
        let total: u32 = sim.distribution.iter().map(|b| b.count).sum();
        assert_eq!(total, 100);
    }

    #[test]
    fn craft_trait_default_recalculate_is_unavailable() {
        struct MinimalCraft;
        impl CraftBackend for MinimalCraft {
            fn calculator_prefill(&self, _item: &Item) -> CalcView {
                CalcView::default()
            }
            fn apply_method(
                &self,
                _state: &mut ItemState,
                _method: &str,
                _params: &MethodParams,
            ) -> BackendResult<Vec<ChangeView>> {
                Ok(Vec::new())
            }
            fn simulate(
                &self,
                _spec: &SimSpec,
                _seed: u64,
                _trials: u32,
            ) -> BackendResult<SimResultView> {
                Ok(SimResultView::default())
            }
        }
        let err = MinimalCraft
            .recalculate(&test_support::rare_item(), &CalcRequest::default())
            .unwrap_err();
        assert!(matches!(err, UiError::Unavailable(_)));
    }

    #[test]
    fn null_game_backend_invokes_registered_hotkey_callbacks() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        use std::sync::Arc as StdArc;

        let backend = NullGameBackend::new();
        let hits = StdArc::new(AtomicUsize::new(0));
        let hits_for_cb = hits.clone();
        backend.on_hotkey(Box::new(move |action| {
            if action == HotkeyAction::PriceCheck {
                hits_for_cb.fetch_add(1, Ordering::SeqCst);
            }
        }));
        assert_eq!(backend.on_hotkey_calls(), 1);
        assert_eq!(backend.callback_count(), 1);

        backend.set_hovered_item(Some(test_support::rare_item()));
        assert!(backend.hovered_item().is_some());
        assert!(backend.clipboard_item().is_none());

        backend.trigger_hotkey(HotkeyAction::PriceCheck);
        backend.trigger_hotkey(HotkeyAction::OpenSettings);
        assert_eq!(hits.load(Ordering::SeqCst), 1);

        assert!(backend.travel_to_hideout().is_err());
        assert_eq!(backend.hideout_calls(), 1);

        // Cloning shares the same stub state.
        let clone = backend.clone();
        clone.set_clipboard_item(Some(test_support::magic_item()));
        assert!(backend.clipboard_item().is_some());
        assert_eq!(clone.callback_count(), 1);
    }
}
