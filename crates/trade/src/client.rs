//! Blocking client for the official PoE2 trade API (trade2).
//!
//! Endpoints (verified live 2026-12 against `Conquerors of Wraeclast`):
//! * `POST {base}/search/poe2/{league}` — submit a search, returns
//!   `{id, total, result: [listingId], complexity}`.
//! * `GET {base}/fetch/{id1,id2,...}?query={searchId}` — fetch listing
//!   details. The official site batches ~10 ids per request; this client
//!   chunks accordingly.
//!
//! Rate limiting: the API returns HTTP 429 with
//! `{"error":{"code":3,"message":"Rate limit exceeded; Please wait 60 seconds before trying again."}}`
//! (observed budget: a handful of requests per minute). The client throttles
//! to a minimum interval between requests and retries 429s with backoff,
//! honouring a `Retry-After` header when present.
//!
//! The HTTP layer sits behind the [`Transport`] trait so tests (and future
//! cached/proxied transports) can run without a network.

use std::cell::RefCell;
use std::time::{Duration, Instant};

use serde::Deserialize;
use serde_json::Value;

use exilium_data::{Item, ModRoll, Rarity, Socket, SocketColor};

use crate::error::TradeError;
use crate::query;

/// Default API base URL.
pub const DEFAULT_BASE_URL: &str = "https://www.pathofexile.com/api/trade2";
/// Default trade-site web base URL (for deep links).
pub const DEFAULT_WEB_BASE_URL: &str = "https://www.pathofexile.com";
/// Listing ids per `fetch` request (the official site batches ~10).
pub const FETCH_BATCH_SIZE: usize = 10;
/// Default minimum interval between requests (~1 req/s).
pub const DEFAULT_THROTTLE: Duration = Duration::from_secs(1);
/// Default number of retries on HTTP 429.
pub const DEFAULT_MAX_RETRIES: u32 = 3;

pub type ListingId = String;

/// Response of `POST /search/poe2/{league}`.
#[derive(Debug, Clone, Deserialize)]
pub struct SearchResponse {
    /// Search id, needed for the `fetch` endpoint and deep links.
    pub id: String,
    /// Total number of matching listings (capped at 10000 by the API).
    pub total: u64,
    /// Listing ids (up to the API's result cap).
    pub result: Vec<ListingId>,
    /// Server-side query complexity score (informational).
    #[serde(default)]
    pub complexity: Option<u64>,
    /// Set when the result set was truncated.
    #[serde(default)]
    pub inexact: Option<bool>,
}

/// A normalized trade listing.
#[derive(Debug, Clone)]
pub struct Listing {
    pub id: ListingId,
    /// Listed price amount (`None` for unpriced listings).
    pub price_amount: Option<f64>,
    /// Listed price currency, e.g. `"chaos"`, `"regal"`, `"divine"`
    /// (`None` for unpriced listings).
    pub price_currency: Option<String>,
    /// Seller account name (e.g. `"Odalric#2402"`).
    pub seller: String,
    /// Seller's last-used character name (for whispers).
    pub character_name: Option<String>,
    /// `Some(true)`/`Some(false)` when the API reports online status,
    /// `None` when unknown.
    pub account_online: Option<bool>,
    /// Online status detail: `"online"` or `"afk"`.
    pub account_status: Option<String>,
    /// Ready-made whisper text from the API.
    pub whisper: Option<String>,
    /// Displayed item name (unique name or base type).
    pub item_name: String,
    /// Indexed timestamp (ISO-8601) if present.
    pub indexed: Option<String>,
    /// True when the listing has an instant-buyout fee.
    pub is_instant_buyout: bool,
    /// Parsed item model, when the payload could be converted.
    pub item: Option<Item>,
}

// ---------------------------------------------------------------------------
// Raw API payload shapes (fetch endpoint)
// ---------------------------------------------------------------------------

#[derive(Debug, Deserialize)]
struct RawFetch {
    #[serde(default)]
    result: Vec<Option<RawListing>>,
}

#[derive(Debug, Deserialize)]
struct RawListing {
    id: ListingId,
    #[serde(default)]
    listing: RawListingInfo,
    #[serde(default)]
    item: Option<RawItem>,
}

#[derive(Debug, Default, Deserialize)]
struct RawListingInfo {
    #[serde(default)]
    indexed: Option<String>,
    #[serde(default)]
    fee: Option<f64>,
    #[serde(default)]
    price: Option<RawPrice>,
    #[serde(default)]
    account: Option<RawAccount>,
    #[serde(default)]
    whisper: Option<String>,
    #[serde(default)]
    #[allow(dead_code)] // deserialized for completeness (in-demand flag is UI-only)
    in_demand: Option<bool>,
}

#[derive(Debug, Deserialize)]
struct RawPrice {
    amount: f64,
    currency: String,
}

#[derive(Debug, Deserialize)]
struct RawAccount {
    name: String,
    #[serde(default, rename = "lastCharacterName")]
    last_character_name: Option<String>,
    #[serde(default)]
    online: Option<RawOnline>,
}

#[derive(Debug, Deserialize)]
struct RawOnline {
    #[serde(default)]
    status: Option<String>,
    #[serde(default)]
    #[allow(dead_code)] // league of the online session; not currently surfaced
    league: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawItem {
    #[serde(default)]
    name: Option<String>,
    #[serde(default, rename = "baseType")]
    base_type: Option<String>,
    #[serde(default)]
    rarity: Option<String>,
    #[serde(default)]
    ilvl: Option<u16>,
    #[serde(default)]
    #[allow(dead_code)] // item identified flag; PoE2 nearly always true
    identified: Option<bool>,
    #[serde(default)]
    corrupted: Option<bool>,
    #[serde(default)]
    properties: Option<Vec<Value>>,
    #[serde(default)]
    sockets: Option<Vec<RawSocket>>,
    #[serde(default, rename = "explicitMods")]
    explicit_mods: Option<Vec<RawMod>>,
    #[serde(default, rename = "implicitMods")]
    implicit_mods: Option<Vec<RawMod>>,
    #[serde(default, rename = "craftedMods")]
    crafted_mods: Option<Vec<RawMod>>,
}

#[derive(Debug, Deserialize)]
struct RawSocket {
    #[serde(default)]
    group: u8,
    #[serde(default, rename = "type")]
    socket_type: String,
    /// Inserted currency/gem/etc in the socket ("rune", "soulcore", ...).
    #[serde(default)]
    item: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawMod {
    #[serde(default)]
    #[allow(dead_code)] // human-readable mod text, kept for future display use
    description: Option<String>,
    #[serde(default)]
    hash: Option<String>,
    #[serde(default)]
    mods: Option<Vec<RawModMeta>>,
}

#[derive(Debug, Deserialize)]
struct RawModMeta {
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    tier: Option<String>,
    #[serde(default)]
    magnitudes: Option<Vec<RawMagnitude>>,
}

#[derive(Debug, Deserialize)]
struct RawMagnitude {
    #[serde(default)]
    min: Option<String>,
    #[serde(default)]
    max: Option<String>,
}

fn parse_f64(s: &Option<String>) -> Option<f64> {
    s.as_deref().and_then(|v| v.trim().parse().ok())
}

fn parse_tier(s: &Option<String>) -> Option<u8> {
    s.as_deref()
        .and_then(|t| t.chars().find_map(|c| c.to_digit(10)).map(|d| d as u8))
}

fn socket_color(t: &str) -> SocketColor {
    match t.trim().to_ascii_lowercase().as_str() {
        "s-r" | "red" => SocketColor::Red,
        "s-g" | "green" => SocketColor::Green,
        "s-b" | "blue" => SocketColor::Blue,
        _ => SocketColor::White,
    }
}

fn raw_rarity(s: &Option<String>) -> Rarity {
    match s.as_deref().map(|v| v.to_ascii_lowercase()).as_deref() {
        Some("magic") => Rarity::Magic,
        Some("rare") => Rarity::Rare,
        Some("unique") => Rarity::Unique,
        _ => Rarity::Normal,
    }
}

/// Extract item quality from the trade payload's `properties` rich lines
/// (e.g. `{"name": "Quality", "values": [["+20%", ...]]}`).
fn quality_from_properties(properties: &Option<Vec<Value>>) -> u8 {
    let Some(props) = properties else {
        return 0;
    };
    for prop in props {
        let Some(name) = prop.get("name").and_then(Value::as_str) else {
            continue;
        };
        if !name.to_ascii_lowercase().contains("quality") {
            continue;
        }
        if let Some(values) = prop.get("values").and_then(Value::as_array) {
            for v in values {
                let text = match v {
                    Value::Array(parts) => parts
                        .first()
                        .and_then(Value::as_str)
                        .unwrap_or_default()
                        .to_string(),
                    Value::String(s) => s.clone(),
                    _ => continue,
                };
                if let Ok(n) = text
                    .chars()
                    .skip_while(|c| !c.is_ascii_digit())
                    .take_while(|c| c.is_ascii_digit())
                    .collect::<String>()
                    .parse::<u8>()
                {
                    return n;
                }
            }
        }
    }
    0
}

fn raw_mods_to_rolls(mods: &Option<Vec<RawMod>>, crafted: bool) -> Vec<ModRoll> {
    let Some(mods) = mods else {
        return Vec::new();
    };
    mods.iter()
        .filter_map(|m| {
            // Trade hashes look like "stat.explicit.stat_124859000"; the query
            // side uses "explicit.stat_...".
            let stat = m.hash.as_deref().map(|h| h.trim_start_matches("stat."))?;
            let meta = m.mods.as_ref().and_then(|v| v.first());
            let magnitude = meta.and_then(|mm| mm.magnitudes.as_ref()).and_then(|v| v.first());
            let value = magnitude
                .and_then(|mag| parse_f64(&mag.min).or_else(|| parse_f64(&mag.max)))
                .unwrap_or(0.0);
            Some(ModRoll {
                stat: stat.to_string(),
                value,
                tier: meta.and_then(|mm| parse_tier(&mm.tier)),
                name: meta.and_then(|mm| mm.name.clone()),
                crafted,
            })
        })
        .collect()
}

/// Convert a raw fetch payload item into the shared [`exilium_data::Item`] model.
fn raw_item_to_exilium_item(raw: &RawItem) -> Option<Item> {
    let sockets = raw
        .sockets
        .as_ref()
        .map(|sockets| {
            let mut groups: Vec<(u8, Vec<Socket>)> = Vec::new();
            for s in sockets {
                let socket = Socket {
                    color: socket_color(&s.socket_type),
                    meta: s.item.clone(),
                };
                match groups.iter_mut().find(|(g, _)| *g == s.group) {
                    Some((_, list)) => list.push(socket),
                    None => groups.push((s.group, vec![socket])),
                }
            }
            groups.sort_by_key(|(g, _)| *g);
            groups.into_iter().map(|(_, list)| list).collect()
        })
        .unwrap_or_default();

    let mut mods = raw_mods_to_rolls(&raw.explicit_mods, false);
    mods.extend(raw_mods_to_rolls(&raw.implicit_mods, false));
    mods.extend(raw_mods_to_rolls(&raw.crafted_mods, true));

    Some(Item {
        base: raw.base_type.clone().or_else(|| raw.name.clone()).unwrap_or_default(),
        ilvl: raw.ilvl.unwrap_or(0),
        rarity: raw_rarity(&raw.rarity),
        quality: quality_from_properties(&raw.properties),
        sockets,
        mods,
        flags: exilium_data::ItemFlags {
            corrupted: raw.corrupted.unwrap_or(false),
            ..Default::default()
        },
        raw_text: None,
    })
}

/// Convert a raw fetch listing into a [`Listing`].
fn raw_listing_to_listing(raw: RawListing) -> Listing {
    let info = raw.listing;
    let price = info.price;
    let account = info.account;
    let (seller, character_name, account_online, account_status) = match account {
        Some(a) => (
            a.name,
            a.last_character_name,
            Some(a.online.is_some()),
            a.online.and_then(|o| o.status),
        ),
        None => (String::new(), None, None, None),
    };
    let item_name = raw
        .item
        .as_ref()
        .and_then(|i| i.name.clone().or_else(|| i.base_type.clone()))
        .unwrap_or_default();
    Listing {
        id: raw.id,
        price_amount: price.as_ref().map(|p| p.amount),
        price_currency: price.map(|p| p.currency),
        seller,
        character_name,
        account_online,
        account_status,
        whisper: info.whisper,
        item_name,
        indexed: info.indexed,
        is_instant_buyout: info.fee.is_some(),
        item: raw.item.as_ref().and_then(raw_item_to_exilium_item),
    }
}

// ---------------------------------------------------------------------------
// Transport abstraction
// ---------------------------------------------------------------------------

/// A request to hand to a [`Transport`].
#[derive(Debug, Clone)]
pub struct TransportRequest {
    pub method: &'static str,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<String>,
}

/// A response from a [`Transport`].
#[derive(Debug, Clone)]
pub struct TransportResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: String,
}

impl TransportResponse {
    fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find_map(|(k, v)| {
            if k.eq_ignore_ascii_case(name) {
                Some(v.as_str())
            } else {
                None
            }
        })
    }
}

/// Pluggable HTTP layer (real reqwest client in production, mocks in tests).
pub trait Transport: Send + Sync {
    fn send(&self, req: TransportRequest) -> Result<TransportResponse, TradeError>;
}

/// Real transport: blocking reqwest with the crate's TLS setup.
pub struct ReqwestTransport {
    client: reqwest::blocking::Client,
}

impl ReqwestTransport {
    pub fn new(user_agent: &str) -> Result<Self, TradeError> {
        let client = reqwest::blocking::Client::builder()
            .user_agent(user_agent)
            .build()
            .map_err(|e| TradeError::Http(e.to_string()))?;
        Ok(Self { client })
    }
}

impl Transport for ReqwestTransport {
    fn send(&self, req: TransportRequest) -> Result<TransportResponse, TradeError> {
        let mut builder = match req.method {
            "POST" => self.client.post(&req.url),
            "GET" => self.client.get(&req.url),
            m => return Err(TradeError::Http(format!("unsupported method {m}"))),
        };
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        if let Some(body) = &req.body {
            builder = builder.body(body.clone());
        }
        let resp = builder.send().map_err(|e| TradeError::Transport(e.to_string()))?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), v.to_str().unwrap_or_default().to_string()))
            .collect();
        let body = resp.text().map_err(|e| TradeError::Transport(e.to_string()))?;
        Ok(TransportResponse {
            status,
            headers,
            body,
        })
    }
}

// ---------------------------------------------------------------------------
// Client
// ---------------------------------------------------------------------------

/// Rate-limited, retrying client for the official PoE2 trade API.
pub struct TradeClient {
    base_url: String,
    web_base_url: String,
    league: String,
    user_agent: String,
    throttle: Duration,
    max_retries: u32,
    transport: Box<dyn Transport>,
    sleeper: Box<dyn Fn(Duration) + Send + Sync>,
    last_request: RefCell<Option<Instant>>,
}

impl TradeClient {
    /// Client with defaults (official base URL, 1 req/s throttle, 3 retries).
    ///
    /// Builds the real reqwest transport; use [`TradeClient::with_transport`]
    /// to inject a custom one (tests, caches, proxies).
    pub fn new(league: impl Into<String>) -> Result<Self, TradeError> {
        let league = league.into();
        // GGG's API guidelines ask for a User-Agent with a way to contact the
        // author; the repo URL doubles as that contact.
        let user_agent = format!(
            "exilium/0.1 (exilium-trade; +https://github.com/nayradyn/exilium; league={league})"
        );
        let transport = ReqwestTransport::new(&user_agent)?;
        Ok(Self::with_transport(
            league,
            user_agent,
            Box::new(transport),
        ))
    }

    /// Client with an injected transport (and default throttle/retries).
    pub fn with_transport(
        league: impl Into<String>,
        user_agent: impl Into<String>,
        transport: Box<dyn Transport>,
    ) -> Self {
        Self {
            base_url: DEFAULT_BASE_URL.into(),
            web_base_url: DEFAULT_WEB_BASE_URL.into(),
            league: league.into(),
            user_agent: user_agent.into(),
            throttle: DEFAULT_THROTTLE,
            max_retries: DEFAULT_MAX_RETRIES,
            transport,
            sleeper: Box::new(std::thread::sleep),
            last_request: RefCell::new(None),
        }
    }

    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        let base_url = base_url.into();
        self.base_url = base_url.clone();
        self.web_base_url = base_url;
        self
    }

    pub fn with_web_base_url(mut self, web_base_url: impl Into<String>) -> Self {
        self.web_base_url = web_base_url.into();
        self
    }

    pub fn with_throttle(mut self, throttle: Duration) -> Self {
        self.throttle = throttle;
        self
    }

    pub fn with_max_retries(mut self, max_retries: u32) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Override the sleep function (tests use a no-op recorder).
    pub fn with_sleeper(mut self, sleeper: Box<dyn Fn(Duration) + Send + Sync>) -> Self {
        self.sleeper = sleeper;
        self
    }

    pub fn league(&self) -> &str {
        &self.league
    }

    pub fn user_agent(&self) -> &str {
        &self.user_agent
    }

    /// Minimum interval enforced between requests.
    pub fn throttle(&self) -> Duration {
        self.throttle
    }

    fn sleep(&self, d: Duration) {
        (self.sleeper)(d)
    }

    /// Enforce the minimum inter-request interval.
    fn throttle_wait(&self) {
        let now = Instant::now();
        if let Some(last) = *self.last_request.borrow() {
            let elapsed = now.saturating_duration_since(last);
            if elapsed < self.throttle {
                self.sleep(self.throttle - elapsed);
            }
        }
        *self.last_request.borrow_mut() = Some(Instant::now());
    }

    /// Backoff for a 429: `Retry-After` header when present, else
    /// exponential `2^attempt` seconds capped at 30s.
    fn retry_delay(&self, resp: &TransportResponse, attempt: u32) -> Duration {
        if let Some(secs) = resp
            .header("retry-after")
            .and_then(|v| v.trim().parse::<u64>().ok())
        {
            return Duration::from_secs(secs.min(120));
        }
        Duration::from_secs(2u64.saturating_pow(attempt).min(30))
    }

    /// Send a request with throttling + 429 retry/backoff.
    fn send_with_retry(&self, req: TransportRequest) -> Result<TransportResponse, TradeError> {
        let mut attempt = 0u32;
        loop {
            self.throttle_wait();
            let resp = self.transport.send(req.clone())?;
            if resp.status == 429 && attempt < self.max_retries {
                let delay = self.retry_delay(&resp, attempt);
                self.sleep(delay);
                attempt += 1;
                continue;
            }
            return Ok(resp);
        }
    }

    /// Parse a transport response into a JSON value, mapping HTTP/API errors
    /// (including 429 → [`TradeError::RateLimited`]).
    fn parse_response(resp: TransportResponse) -> Result<Value, TradeError> {
        if resp.status == 429 {
            return Err(TradeError::RateLimited {
                retry_after_secs: resp
                    .header("retry-after")
                    .and_then(|v| v.trim().parse::<u64>().ok()),
            });
        }
        if !(200..300).contains(&resp.status) {
            let snippet: String = resp.body.chars().take(200).collect();
            return Err(TradeError::Http(format!(
                "HTTP {}: {snippet}",
                resp.status
            )));
        }
        let value: Value = serde_json::from_str(&resp.body)?;
        if let Some(err) = value.get("error") {
            let code = err.get("code").and_then(Value::as_i64).unwrap_or(-1);
            let message = err
                .get("message")
                .and_then(Value::as_str)
                .unwrap_or("unknown error")
                .to_string();
            return Err(TradeError::Api { code, message });
        }
        Ok(value)
    }

    fn request_json(
        &self,
        method: &'static str,
        url: String,
        body: Option<Value>,
    ) -> Result<Value, TradeError> {
        let req = TransportRequest {
            method,
            url,
            headers: vec![
                ("Accept".into(), "application/json".into()),
                ("User-Agent".into(), self.user_agent.clone()),
                ("Content-Type".into(), "application/json".into()),
            ],
            body: body.map(|b| serde_json::to_string(&b).unwrap_or_default()),
        };
        let resp = self.send_with_retry(req)?;
        Self::parse_response(resp)
    }

    /// Submit a search; returns the search id + listing ids.
    pub fn search(&self, query: &exilium_data::TradeQuery) -> Result<SearchResponse, TradeError> {
        let body = query::build_search_body(query)?;
        let url = query::search_url(&self.base_url, &self.league);
        let value = self.request_json("POST", url, Some(body))?;
        Ok(serde_json::from_value(value)?)
    }

    /// Fetch listing details for the given ids, batched (10 per request).
    ///
    /// `query_id` is the search id from [`TradeClient::search`]; the official
    /// API expects it as the `query` parameter.
    pub fn fetch_listings(
        &self,
        ids: &[ListingId],
        query_id: Option<&str>,
    ) -> Result<Vec<Listing>, TradeError> {
        let mut out = Vec::with_capacity(ids.len());
        for batch in ids.chunks(FETCH_BATCH_SIZE) {
            let mut url = format!(
                "{}/fetch/{}",
                self.base_url.trim_end_matches('/'),
                batch.join(",")
            );
            if let Some(qid) = query_id {
                url.push_str("?query=");
                url.push_str(&query::url_encode_segment(qid));
            }
            let value = self.request_json("GET", url, None)?;
            let fetched: RawFetch = serde_json::from_value(value)?;
            out.extend(fetched.result.into_iter().filter_map(|r| r.map(raw_listing_to_listing)));
        }
        Ok(out)
    }

    /// Search + fetch all returned listings.
    ///
    /// Warning: a broad search can return up to 10 000 listing ids (1000 fetch
    /// requests); prefer [`TradeClient::full_search_top`] for bounded calls.
    pub fn full_search(&self, query: &exilium_data::TradeQuery) -> Result<Vec<Listing>, TradeError> {
        let search = self.search(query)?;
        self.fetch_listings(&search.result, Some(&search.id))
    }

    /// Search + fetch at most `limit` listings (cheapest first when the query
    /// sorts by price).
    pub fn full_search_top(
        &self,
        query: &exilium_data::TradeQuery,
        limit: usize,
    ) -> Result<Vec<Listing>, TradeError> {
        let search = self.search(query)?;
        let ids: Vec<ListingId> = search.result.iter().take(limit).cloned().collect();
        self.fetch_listings(&ids, Some(&search.id))
    }

    /// Trade-site deep link for this client's league + a query.
    pub fn deeplink(&self, query: &exilium_data::TradeQuery) -> Result<String, TradeError> {
        query::deeplink(&self.web_base_url, query)
    }

    /// Trade-site deep link for an existing search id.
    pub fn deeplink_for_query_id(&self, query_id: &str) -> String {
        query::deeplink_for_query_id(&self.web_base_url, &self.league, query_id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// Mock transport: queued responses + recorded requests.
    struct MockTransport {
        responses: Mutex<VecDeque<Result<TransportResponse, TradeError>>>,
        requests: Mutex<Vec<TransportRequest>>,
    }

    impl MockTransport {
        fn new(responses: Vec<Result<TransportResponse, TradeError>>) -> Self {
            Self {
                responses: Mutex::new(VecDeque::from(responses)),
                requests: Mutex::new(Vec::new()),
            }
        }
        #[allow(dead_code)] // used by future transport-level assertions
        fn request_count(&self) -> usize {
            self.requests.lock().unwrap().len()
        }
        #[allow(dead_code)]
        fn request(&self, i: usize) -> TransportRequest {
            self.requests.lock().unwrap()[i].clone()
        }
    }

    impl Transport for MockTransport {
        fn send(&self, req: TransportRequest) -> Result<TransportResponse, TradeError> {
            self.requests.lock().unwrap().push(req);
            self.responses
                .lock()
                .unwrap()
                .pop_front()
                .unwrap_or_else(|| {
                    Err(TradeError::Transport("mock: no queued response".into()))
                })
        }
    }

    fn ok(body: &str) -> Result<TransportResponse, TradeError> {
        Ok(TransportResponse {
            status: 200,
            headers: vec![],
            body: body.into(),
        })
    }

    fn test_client(mock: MockTransport) -> (TradeClient, std::sync::Arc<Mutex<Vec<Duration>>>) {
        let sleeps = std::sync::Arc::new(Mutex::new(Vec::new()));
        let sleeps2 = sleeps.clone();
        let client = TradeClient::with_transport(
            "Conquerors of Wraeclast",
            "test-agent",
            Box::new(mock),
        )
        .with_throttle(Duration::ZERO)
        .with_sleeper(Box::new(move |d| sleeps2.lock().unwrap().push(d)));
        (client, sleeps)
    }

    // Golden fixtures captured from the live API (trimmed), see docs/API.md.
    const SEARCH_FIXTURE: &str = include_str!("../golden/search_response.json");
    const FETCH_FIXTURE: &str = include_str!("../golden/fetch_response.json");

    #[test]
    fn search_parses_live_shaped_response() {
        let mock = MockTransport::new(vec![ok(SEARCH_FIXTURE)]);
        let (client, _) = test_client(mock);
        let q = exilium_data::TradeQuery {
            name: None,
            category: None,
            rarity: None,
            ilvl_min: None,
            ilvl_max: None,
            quality_min: None,
            groups: vec![],
            status: exilium_data::SellerStatus::Online,
            league: "Conquerors of Wraeclast".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let resp = client.search(&q).unwrap();
        assert!(!resp.id.is_empty());
        assert_eq!(resp.total, 10000);
        assert!(!resp.result.is_empty());
        assert_eq!(resp.complexity, Some(10));
    }

    #[test]
    fn fetch_listings_parses_live_shaped_response() {
        let mock = MockTransport::new(vec![ok(FETCH_FIXTURE)]);
        let (client, _) = test_client(mock);
        let ids: Vec<ListingId> = vec!["a".into(), "b".into()];
        let listings = client.fetch_listings(&ids, Some("qid123")).unwrap();
        assert_eq!(listings.len(), 2);
        let l = &listings[0];
        assert_eq!(l.price_amount, Some(1.0));
        assert_eq!(l.price_currency.as_deref(), Some("regal"));
        assert_eq!(l.seller, "Odalric#2402");
        assert_eq!(l.character_name.as_deref(), Some("UlrichDaggerP"));
        assert_eq!(l.account_online, Some(true));
        assert_eq!(l.account_status.as_deref(), Some("afk"));
        assert!(l.whisper.as_ref().unwrap().contains("Kraken Veil"));
        assert_eq!(l.item_name, "Kraken Veil");
        assert!(!l.is_instant_buyout);
        let item = l.item.as_ref().expect("item model");
        assert_eq!(item.base, "Hardleather Coat");
        assert_eq!(item.ilvl, 65);
        assert_eq!(item.rarity, Rarity::Rare);
        // explicit mods parsed with trade ids and values
        assert!(item.mods.iter().any(|m| m.stat.starts_with("explicit.stat_")));
        assert!(item.mods.iter().any(|m| m.value > 0.0));
    }

    #[test]
    fn fetch_request_urls_are_batched() {
        let fixture: Value = serde_json::from_str(FETCH_FIXTURE).unwrap();
        let batch_body = serde_json::json!({ "result": fixture["result"] });
        let batch_json = serde_json::to_string(&batch_body).unwrap();
        let batch = || ok(&batch_json);
        let mock = std::sync::Arc::new(MockTransport::new(vec![
            batch(),
            batch(),
            batch(),
        ]));
        let client = TradeClient::with_transport(
            "League",
            "test",
            Box::new(MockTransportRef {
                mock: mock.clone(),
            }),
        )
        .with_throttle(Duration::ZERO);
        let ids: Vec<ListingId> = (0..25).map(|i| format!("id{i}")).collect();
        let _ = client.fetch_listings(&ids, Some("qid")).unwrap();
        let reqs = mock.requests.lock().unwrap();
        assert_eq!(reqs.len(), 3);
        assert!(reqs[0].url.contains("id0,id1,id2,id3,id4,id5,id6,id7,id8,id9"));
        assert!(reqs[1].url.contains("id10"));
        assert!(reqs[2].url.contains("id20,id21"));
        assert!(reqs[0].url.ends_with("?query=qid"));
    }

    struct MockTransportRef {
        mock: std::sync::Arc<MockTransport>,
    }
    impl Transport for MockTransportRef {
        fn send(&self, req: TransportRequest) -> Result<TransportResponse, TradeError> {
            self.mock.send(req)
        }
    }

    #[test]
    fn retries_on_429_then_succeeds() {
        let too_many = Ok(TransportResponse {
            status: 429,
            headers: vec![("retry-after".into(), "7".into())],
            body: r#"{"error":{"code":3,"message":"Rate limit exceeded"}}"#.into(),
        });
        let mock = MockTransport::new(vec![too_many, ok(SEARCH_FIXTURE)]);
        let (client, sleeps) = test_client(mock);
        let q = exilium_data::TradeQuery {
            name: None,
            category: None,
            rarity: None,
            ilvl_min: None,
            ilvl_max: None,
            quality_min: None,
            groups: vec![],
            status: exilium_data::SellerStatus::Any,
            league: "L".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let resp = client.search(&q).unwrap();
        assert!(!resp.result.is_empty());
        let slept = sleeps.lock().unwrap().clone();
        assert_eq!(slept, vec![Duration::from_secs(7)]);
    }

    #[test]
    fn exhausted_retries_map_to_rate_limited() {
        let too_many = || Ok(TransportResponse {
            status: 429,
            headers: vec![],
            body: r#"{"error":{"code":3,"message":"Rate limit exceeded"}}"#.into(),
        });
        let mock = MockTransport::new(vec![too_many(), too_many(), too_many(), too_many()]);
        let (client, sleeps) = test_client(mock);
        let q = exilium_data::TradeQuery {
            name: None,
            category: None,
            rarity: None,
            ilvl_min: None,
            ilvl_max: None,
            quality_min: None,
            groups: vec![],
            status: exilium_data::SellerStatus::Any,
            league: "L".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let err = client.search(&q).unwrap_err();
        assert!(err.is_rate_limited());
        // max_retries=3 default -> 4 attempts, 3 sleeps with exponential backoff
        let slept = sleeps.lock().unwrap().clone();
        assert_eq!(slept.len(), 3);
        assert_eq!(slept[0], Duration::from_secs(1));
        assert_eq!(slept[1], Duration::from_secs(2));
        assert_eq!(slept[2], Duration::from_secs(4));
    }

    #[test]
    fn api_error_body_maps_to_api_error() {
        let mock = MockTransport::new(vec![ok(
            r#"{"error":{"code":2,"message":"Invalid query"}}"#,
        )]);
        let (client, _) = test_client(mock);
        let q = exilium_data::TradeQuery {
            name: None,
            category: None,
            rarity: None,
            ilvl_min: None,
            ilvl_max: None,
            quality_min: None,
            groups: vec![],
            status: exilium_data::SellerStatus::Any,
            league: "L".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let err = client.search(&q).unwrap_err();
        match err {
            TradeError::Api { code, message } => {
                assert_eq!(code, 2);
                assert_eq!(message, "Invalid query");
            }
            other => panic!("unexpected: {other:?}"),
        }
    }

    #[test]
    fn http_error_maps_to_http_error() {
        let mock = MockTransport::new(vec![Ok(TransportResponse {
            status: 500,
            headers: vec![],
            body: "boom".into(),
        })]);
        let (client, _) = test_client(mock);
        let q = exilium_data::TradeQuery {
            name: None,
            category: None,
            rarity: None,
            ilvl_min: None,
            ilvl_max: None,
            quality_min: None,
            groups: vec![],
            status: exilium_data::SellerStatus::Any,
            league: "L".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        };
        let err = client.search(&q).unwrap_err();
        assert!(matches!(err, TradeError::Http(_)), "{err:?}");
    }

    #[test]
    fn deeplink_builder() {
        let mock = MockTransport::new(vec![]);
        let client = TradeClient::with_transport("Conquerors of Wraeclast", "t", Box::new(mock));
        let link = client
            .deeplink_for_query_id("H4sIAAAAAAAAA6tWKi5J")
            .to_string();
        assert!(link.starts_with("https://www.pathofexile.com/trade2/search/poe2/"));
        assert!(link.ends_with("/H4sIAAAAAAAAA6tWKi5J"));
    }
}