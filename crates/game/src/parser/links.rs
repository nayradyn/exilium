//! Clipboard / chat-link classification and parsing.
//!
//! Research summary (see `docs/links.md` for details and sources):
//! - The **item text** copied with `Ctrl+C` / `Ctrl+Alt+C` inside PoE2 is publicly
//!   documented and is what the official trade site accepts when you paste an
//!   item (`Item Class:` / `Rarity:` headers, `--------` sections). We fully parse
//!   that via the tooltip parser, including when it is embedded after chat
//!   prefixes.
//! - **Official trade search URLs** (`https://www.pathofexile.com/trade2/search/...`)
//!   are publicly documented and are parsed into [`TradeLink`].
//! - The **proprietary raw chat item-link token** (what the client stores inside
//!   a clickable chat hyperlink) is *not* publicly documented for PoE2. We detect
//!   obvious candidates and return a clear [`GameError::Unsupported`] with a
//!   `TODO` instead of guessing. Capture for chat links is expected to come from
//!   the memory reader (F2) or from the player pressing `Ctrl+C` on the item.

use std::sync::OnceLock;

use regex::Regex;
use exilium_data::Item;

use super::{parse_tooltip_with_locale, LocaleMap};
use crate::error::{GameError, Result};

/// Parsed official trade search URL.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TradeLink {
    /// Original URL text.
    pub raw: String,
    /// `"poe2"` for `/trade2/search/poe2/<league>/<id>`, `"poe1"` for `/trade/search/...`.
    pub game: String,
    pub league: String,
    pub query_id: String,
}

/// What a clipboard payload looks like.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClipboardContent {
    /// Structured `Ctrl+C` item text or a human-readable hover tooltip.
    ItemText(String),
    /// Official trade-site search URL.
    TradeUrl(TradeLink),
    /// Raw chat item-link token (undocumented wire format — stubbed, see docs/links.md).
    ChatItemLink(String),
    Unknown,
}

/// Classify clipboard text without parsing the item.
pub fn classify_clipboard(text: &str) -> ClipboardContent {
    let t = text.trim();
    if t.is_empty() {
        return ClipboardContent::Unknown;
    }
    if let Some(link) = find_trade_link(t) {
        return ClipboardContent::TradeUrl(link);
    }
    if looks_like_chat_item_link(t) {
        return ClipboardContent::ChatItemLink(t.to_string());
    }
    if t.contains("Item Class:") || looks_like_item_text(t) {
        return ClipboardContent::ItemText(text.to_string());
    }
    ClipboardContent::Unknown
}

/// End-to-end clipboard → [`Item`] parse with graceful rejection of non-item text.
///
/// - Item text (structured or legacy tooltip, optionally chat-prefixed) → `Ok(Item)`
/// - Trade search URL → `Err(GameError::Unsupported("... trade search URL ..."))`
/// - Raw chat link token → `Err(GameError::Unsupported("... TODO ..."))`
/// - Anything else → `Err(GameError::Parse(...))`
pub fn parse_clipboard(text: &str, locale: &LocaleMap) -> Result<Item> {
    match classify_clipboard(text) {
        ClipboardContent::ItemText(raw) => parse_tooltip_with_locale(&raw, locale),
        ClipboardContent::TradeUrl(link) => Err(GameError::Unsupported(format!(
            "clipboard holds a trade search URL ({} / league {}), not item text; route it to exilium-trade",
            link.query_id, link.league
        ))),
        ClipboardContent::ChatItemLink(_) => Err(GameError::Unsupported(
            "raw chat item-link tokens are an undocumented client wire format (TODO: capture via \
             the memory reader or let the user Ctrl+C the item); see docs/links.md"
                .to_string(),
        )),
        ClipboardContent::Unknown => Err(GameError::Parse(
            "clipboard does not contain recognizable PoE2 item text".into(),
        )),
    }
}

/// Parse a trade URL or delegated item text via a single entry point.
///
/// Chat links / URLs are *not* items; this helper exists for callers that want
/// one function for both: trade URLs are returned as `Err(Unsupported)` (route
/// them to `exilium-trade`), item text is parsed.
pub fn parse_item_link(text: &str, locale: &LocaleMap) -> Result<Item> {
    parse_clipboard(text, locale)
}

fn trade_link_regex() -> &'static Regex {
    static RX: OnceLock<Regex> = OnceLock::new();
    RX.get_or_init(|| {
        Regex::new(r"https?://(?:www\.)?pathofexile\.com/(trade2|trade)/search/([^\s]+)").unwrap()
    })
}

/// Extract the first official trade search URL found anywhere in `text`.
pub fn find_trade_link(text: &str) -> Option<TradeLink> {
    let caps = trade_link_regex().captures(text)?;
    let kind = caps.get(1)?.as_str();
    let mut rest = caps.get(2)?.as_str().to_string();
    // Trim trailing punctuation / query / fragment.
    if let Some(pos) = rest.find(['?', '#']) {
        rest.truncate(pos);
    }
    while rest.ends_with(['.', ',', ')', ']', '"', '\'']) {
        rest.pop();
    }
    let segments: Vec<&str> = rest.split('/').filter(|s| !s.is_empty()).collect();
    let (game, league, query_id) = match kind {
        "trade2" => {
            if segments.first() == Some(&"poe2") {
                (
                    "poe2",
                    *segments.get(1)?,
                    *segments.get(2)?,
                )
            } else {
                ("poe2", *segments.first()?, *segments.get(1)?)
            }
        }
        _ => ("poe1", *segments.first()?, *segments.get(1)?),
    };
    Some(TradeLink {
        raw: caps.get(0)?.as_str().to_string(),
        game: game.to_string(),
        league: league.to_string(),
        query_id: query_id.to_string(),
    })
}

/// Heuristic detection of raw chat item-link tokens.
///
/// PoE1/2 clients render item links as styled hyperlinks; the underlying token
/// is internal and undocumented, but community dumps show `|item|`-prefixed or
/// control-character payloads. We only flag obvious shapes — anything we are not
/// sure about falls through to the tooltip parser.
fn looks_like_chat_item_link(text: &str) -> bool {
    if text.starts_with("|item|") || text.contains("|item|") {
        return true;
    }
    // Control bytes (chat hyperlink markers) below 0x09 excluding \t \n \r.
    text.chars()
        .any(|c| (c as u32) < 0x09 || (c as u32) > 0x7e && (c as u32) < 0xa0 && !c.is_whitespace())
        && !text.contains("Item Class:")
}

/// Loose check for human-readable tooltip text (no structured header).
fn looks_like_item_text(text: &str) -> bool {
    let lines: Vec<&str> = text.lines().map(|l| l.trim()).collect();
    if lines
        .iter()
        .any(|l| l.starts_with("Item Level:") || l.starts_with("Rarity:") || l.starts_with("Stack Size:"))
    {
        return true;
    }
    // Legacy tooltip: name, rarity line (e.g. "Rare Belt"), base type...
    lines.iter().take(4).any(|l| {
        let first = l.split_whitespace().next().unwrap_or("");
        matches!(
            first,
            "Normal" | "Magic" | "Rare" | "Unique" | "Currency" | "Gem"
        )
    })
}
