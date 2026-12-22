//! PoE2 item-text parsers.
//!
//! Two input formats are supported:
//!
//! 1. **Structured `Ctrl+C` clipboard text** (what the official trade site accepts
//!    when you paste an item): starts with `Item Class:` / `Rarity:` lines and
//!    sections separated by `--------` (8+ dashes). Optionally contains
//!    `{ Prefix Modifier "Name" (Tier: N) -- tags }` headers (the `Ctrl+Alt+C`
//!    advanced variant), inline roll ranges like `50(40-59)`, and trailing type
//!    markers `(augmented)`, `(fractured)`, `(crafted)`, `(implicit)`.
//! 2. **Human-readable hover tooltip** text: item name, a rarity line
//!    (`Rare Belt`, `Unique Gloves`, ...), base type, `Item Level: N`,
//!    `Quality: +N%`, `Sockets: ...`, modifier lines and flags (`Corrupted`).
//!
//! Values: a modifier's [`ModRoll::value`] is the **first number outside
//! parentheses** (so `Adds 19(14-21) to 34(32-38) Physical Damage` → `19`, and
//! `+45 to maximum Life` → `45`). Parenthesised roll ranges are used only to
//! disambiguate the rolled value from the range printed next to it; the range
//! itself is not stored in `ModRoll` (it can be recovered from `raw_text`).
//!
//! Stats: each modifier's display text (numbers / operators / parenthetical
//! content removed) is looked up in the caller-supplied [`LocaleMap`]
//! (`displayed stat name -> StatId`, e.g. `"to maximum life" -> "life"`). Both
//! the exact cleaned string and its ASCII-lowercase form are tried. Unmapped
//! text falls back to a deterministic slug (`"to maximum Life" -> "to_maximum_life"`),
//! so trade queries still work before a locale table is loaded.
//!
//! Base / item ids: `Item::base` is the slug of the displayed base type
//! (`"Ornate Belt" -> "ornate_belt"`), matching the seed ids in `x2-data`.
//!
//! Known limitations (documented, deterministic):
//! - Unique flavour-text lines are indistinguishable from numberless modifiers
//!   and will be emitted as `value = 0.0` mods.
//! - Reminder/prose lines wrapped in parentheses (`(Bleeding deals ...)`) are
//!   skipped, and currency / gem prose sections are never turned into mods.

pub mod links;
pub mod sockets;
#[cfg(test)]
mod tests;

use std::collections::HashMap;
use std::sync::OnceLock;

use regex::Regex;
use x2_data::{Item, ItemFlags, ModRoll, Rarity, SocketGroup};

use crate::error::{GameError, Result};
use sockets::parse_sockets;

/// Locale mapping hook: displayed stat text (English template, after values are
/// stripped) → canonical `StatId`. Keys are matched exact-first, then
/// ASCII-lowercased.
pub type LocaleMap = HashMap<String, String>;

/// Parsed modifier header from the `Ctrl+Alt+C` advanced format.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ModHeader {
    pub kind: ModKind,
    pub name: Option<String>,
    pub tier: Option<u8>,
    pub crafted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ModKind {
    Prefix,
    Suffix,
    Implicit,
    Unique,
    Enchant,
    Other,
}

/// Parse PoE2 item text using no locale table.
pub fn parse_tooltip(text: &str) -> Result<Item> {
    parse_tooltip_with_locale(text, &LocaleMap::new())
}

/// Parse PoE2 item text (structured `Ctrl+C` clipboard text or human tooltip).
pub fn parse_tooltip_with_locale(text: &str, locale: &LocaleMap) -> Result<Item> {
    let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
    let normalized = normalized.strip_prefix('\u{feff}').unwrap_or(&normalized);
    let all_lines: Vec<&str> = normalized.lines().map(|l| l.trim()).collect();

    // Tolerate chat prefixes around pasted item text: slice from the first
    // `Item Class:` line when present.
    let start = all_lines
        .iter()
        .position(|l| l.starts_with("Item Class:"))
        .unwrap_or(0);
    let lines = &all_lines[start..];

    if lines.iter().all(|l| l.is_empty()) {
        return Err(GameError::Parse("empty item text".into()));
    }

    let structured = lines[0].starts_with("Item Class:");

    let mut item_class: Option<String> = None;
    let mut rarity: Option<Rarity> = None;
    let mut rarity_line_seen = false;
    let mut rarity_header_seen = false;
    let mut name: Option<String> = None;
    let mut base: Option<String> = None;
    let mut consumed_upto = 0usize;

    if structured {
        item_class = Some(
            lines[0]
                .trim_start_matches("Item Class:")
                .trim()
                .to_string(),
        );
        let mut idx = 1;
        while idx < lines.len() {
            if let Some(r) = parse_rarity_header(lines[idx]) {
                rarity = Some(r);
                rarity_header_seen = true;
                idx += 1;
                break;
            }
            idx += 1;
        }
        // Header text lines live between `Rarity:` and the first separator.
        let mut header_text: Vec<&str> = Vec::new();
        while idx < lines.len() && !is_separator(lines[idx]) {
            let l = lines[idx];
            if l.is_empty() {
                idx += 1;
                continue;
            }
            if parse_rarity_header(l).is_some() {
                idx += 1;
                continue;
            }
            if is_header_property(l) {
                break;
            }
            header_text.push(l);
            idx += 1;
        }
        consumed_upto = idx;

        // Item class can override / fill in rarity (gems are `Rarity: Normal`
        // in the structured format; currencies may omit the Rarity line).
        if let Some(cls) = &item_class {
            let cl = cls.to_ascii_lowercase();
            if cl.contains("gem") {
                rarity = Some(Rarity::Gem);
            } else if cl.contains("currency") && rarity.is_none() {
                rarity = Some(Rarity::Currency);
            }
        }
        let eff = rarity.unwrap_or(Rarity::Normal);
        match eff {
            Rarity::Normal => {
                base = header_text.first().map(|s| s.to_string());
            }
            Rarity::Currency | Rarity::Gem => {
                name = header_text.first().map(|s| s.to_string());
                base = name.clone();
            }
            Rarity::Magic | Rarity::Rare | Rarity::Unique => {
                if let Some(n) = header_text.first() {
                    name = Some(n.to_string());
                }
                if let Some(b) = header_text.get(1) {
                    base = Some(b.to_string());
                } else {
                    base = name.clone();
                }
            }
        }
        rarity = Some(eff);
    } else {
        // Legacy human-readable hover tooltip.
        let mut rarity_idx = None;
        for (i, l) in lines.iter().enumerate().take(6) {
            if let Some(r) = parse_legacy_rarity_line(l) {
                rarity = Some(r);
                rarity_line_seen = true;
                rarity_idx = Some(i);
                break;
            }
        }
        match rarity_idx {
            Some(ri) => {
                if ri == 0 {
                    base = lines.first().map(|s| s.to_string());
                } else {
                    name = lines.first().map(|s| s.to_string());
                }
                // Base type is the next non-empty, non-metadata line after the
                // rarity line (e.g. `Rare Belt` → `Ornate Belt`).
                let mut j = ri + 1;
                while j < lines.len() {
                    let l = lines[j];
                    if l.is_empty() || is_separator(l) {
                        j += 1;
                        continue;
                    }
                    if is_header_property(l) {
                        break;
                    }
                    if base.is_none() {
                        base = Some(l.to_string());
                        j += 1;
                    }
                    break;
                }
                consumed_upto = j;
            }
            None => {
                name = lines[0].to_string();
                base = name.clone();
                consumed_upto = 1;
            }
        }
    }

    // Infer rarity when the tooltip had neither a `Rarity:` header nor a rarity
    // line (currency / gem / plain normal tooltips).
    if rarity.is_none() {
        let has_stack = lines.iter().any(|l| l.starts_with("Stack Size:"));
        let has_gem_marker = lines.iter().any(|l| {
            l.starts_with("Cast Time:")
                || l.starts_with("Mana Cost:")
                || l.starts_with("Mana Reserved:")
                || l.starts_with("Cooldown Time:")
        }) && lines
            .iter()
            .any(|l| l.starts_with("Level:") && !l.starts_with("Item Level:"));
        let inferred = if has_stack {
            Rarity::Currency
        } else if has_gem_marker {
            Rarity::Gem
        } else {
            Rarity::Normal
        };
        rarity = Some(inferred);
        if matches!(inferred, Rarity::Currency | Rarity::Gem) {
            if name.is_none() {
                name = lines.first().map(|s| s.to_string());
            }
            base = name.clone();
        }
    }

    let eff_rarity = rarity.unwrap_or(Rarity::Normal);
    let collect_mods = !matches!(eff_rarity, Rarity::Currency | Rarity::Gem);

    let mut ilvl: u16 = 0;
    let mut quality: u8 = 0;
    let mut sockets: SocketGroup = Vec::new();
    let mut mods: Vec<ModRoll> = Vec::new();
    let mut flags = ItemFlags::default();
    let mut current_header: Option<ModHeader> = None;
    let mut anchor = item_class.is_some() || rarity_line_seen || rarity_header_seen;

    for line in lines.iter().skip(consumed_upto) {
        let line = *line;
        if line.is_empty() || is_separator(line) {
            continue;
        }

        // Standalone flag lines.
        match line {
            "Corrupted" => {
                flags.corrupted = true;
                anchor = true;
                continue;
            }
            "Mirrored" => {
                flags.mirrored = true;
                anchor = true;
                continue;
            }
            "Synthesized Item" | "Synthesised Item" => {
                flags.synthesized = true;
                anchor = true;
                continue;
            }
            "Fractured Item" => {
                flags.fractured = true;
                anchor = true;
                continue;
            }
            "Split" | "Unmodifiable" | "Relic Unique" => continue,
            _ => {}
        }
        if let Some(inf) = parse_influence_line(line) {
            flags.influenced = Some(inf);
            anchor = true;
            continue;
        }

        if let Some(cls) = line.strip_prefix("Item Class:") {
            if item_class.is_none() {
                item_class = Some(cls.trim().to_string());
            }
            anchor = true;
            continue;
        }
        if let Some(r) = parse_rarity_header(line) {
            rarity = Some(r);
            anchor = true;
            continue;
        }

        if let Some(rest) = line.strip_prefix("Item Level:") {
            if let Ok(v) = rest.trim().parse::<u16>() {
                ilvl = v;
                anchor = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("Quality:") {
            if let Some(q) = parse_leading_uint(rest) {
                quality = q.min(u8::MAX as u32) as u8;
                anchor = true;
            }
            continue;
        }
        if let Some(rest) = line.strip_prefix("Sockets:") {
            sockets = parse_sockets(rest);
            anchor = true;
            continue;
        }

        // Advanced-format modifier header: `{ Suffix Modifier "of X" (Tier: 2) -- tags }`
        if line.starts_with('{') && line.ends_with('}') {
            current_header = parse_mod_header(line);
            continue;
        }

        if is_metadata_line(line) {
            continue;
        }
        if !collect_mods {
            continue;
        }
        // Reminder / tooltip prose lines start with '('.
        if line.starts_with('(') {
            continue;
        }

        if let Some(roll) = parse_mod_line(line, current_header.as_ref(), locale, &mut flags) {
            mods.push(roll);
        }
    }

    if !anchor {
        return Err(GameError::Parse(
            "unrecognized item text: no Item Class, Rarity line, or Item Level found".into(),
        ));
    }

    let base_raw =
        base.ok_or_else(|| GameError::Parse("missing base type in item text".into()))?;
    let base_id = slugify(&base_raw);
    if base_id.is_empty() {
        return Err(GameError::Parse("empty base type in item text".into()));
    }

    Ok(Item {
        base: base_id,
        ilvl,
        rarity: eff_rarity,
        quality,
        sockets,
        mods,
        flags,
        raw_text: Some(normalized.to_string()),
    })
}

// ---------------------------------------------------------------------------
// Line classification helpers
// ---------------------------------------------------------------------------

fn is_separator(line: &str) -> bool {
    line.len() >= 3 && line.chars().all(|c| c == '-')
}

fn parse_rarity_header(line: &str) -> Option<Rarity> {
    let rest = line.strip_prefix("Rarity:")?.trim();
    rarity_from_word(rest.split_whitespace().next()?)
}

fn parse_legacy_rarity_line(line: &str) -> Option<Rarity> {
    // Case-sensitive: rarity words are capitalised in tooltips.
    rarity_from_word(line.split_whitespace().next()?)
}

fn rarity_from_word(word: &str) -> Option<Rarity> {
    match word {
        "Normal" => Some(Rarity::Normal),
        "Magic" => Some(Rarity::Magic),
        "Rare" => Some(Rarity::Rare),
        "Unique" => Some(Rarity::Unique),
        "Currency" => Some(Rarity::Currency),
        "Gem" => Some(Rarity::Gem),
        _ => None,
    }
}

fn parse_influence_line(line: &str) -> Option<String> {
    let prefix = line.strip_suffix(" Item")?;
    let known = [
        "Shaper",
        "Elder",
        "Warlord",
        "Hunter",
        "Redeemer",
        "Crusader",
    ];
    if known.iter().any(|k| k.eq_ignore_ascii_case(prefix)) {
        Some(prefix.to_ascii_lowercase())
    } else {
        None
    }
}

fn parse_leading_uint(rest: &str) -> Option<u32> {
    let t = rest.trim_start().trim_start_matches('+');
    let digits: String = t.chars().take_while(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Property lines that appear inside the header block (before the first
/// `--------` separator) and therefore terminate the name/base scan.
fn is_header_property(line: &str) -> bool {
    is_metadata_line(line)
        || matches!(
            line,
            "Corrupted" | "Mirrored" | "Synthesized Item" | "Synthesised Item" | "Fractured Item"
        )
}

/// Known tooltip property lines (`Key: value`) that are metadata rather than
/// modifiers. Keys are compared ASCII-lowercased.
const METADATA_KEYS: &[&str] = &[
    "requirements",
    "requires",
    "level",
    "str",
    "dex",
    "int",
    "strength",
    "dexterity",
    "intelligence",
    "physical damage",
    "elemental damage",
    "chaos damage",
    "fire damage",
    "cold damage",
    "lightning damage",
    "armour",
    "evasion rating",
    "energy shield",
    "critical strike chance",
    "attacks per second",
    "weapon range",
    "block",
    "chance to block",
    "spirit",
    "mana",
    "cast time",
    "mana cost",
    "mana reserved",
    "cooldown time",
    "reservation",
    "item quantity",
    "item rarity",
    "monster pack size",
    "map tier",
    "waystone tier",
    "talisman tier",
    "stack size",
    "limited to",
    "radius",
    "limit",
    "reload time",
    "experience",
    "gem level",
    "class",
    "tags",
    "cost",
    "projectile speed",
    "area of effect",
    "stored experience",
    "charges",
    "item level",
    "quality",
    "sockets",
    "requirements level",
    "rank",
    "tier",
];

/// `true` for property lines such as `Requirements:`, `Level: 65`,
/// `Evasion Rating: 1234 (augmented)`, `Stack Size: 10/20`.
/// Modifiers never start with one of the known metadata keys followed by `:`.
fn is_metadata_line(line: &str) -> bool {
    let Some((key, _)) = line.split_once(':') else {
        return false;
    };
    let key = key.trim().to_ascii_lowercase();
    if key.is_empty() || key.len() > 32 {
        return false;
    }
    METADATA_KEYS.contains(&key.as_str())
}

// ---------------------------------------------------------------------------
// Modifier parsing
// ---------------------------------------------------------------------------

struct Regexes {
    number: Regex,
    quoted: Regex,
    tier: Regex,
}

fn regexes() -> &'static Regexes {
    static RX: OnceLock<Regexes> = OnceLock::new();
    RX.get_or_init(|| Regexes {
        number: Regex::new(r"[-+]?\d+(?:\.\d+)?").unwrap(),
        quoted: Regex::new(r#""([^"]+)""#).unwrap(),
        tier: Regex::new(r"(?:Tier|Rank):\s*(\d+)").unwrap(),
    })
}

fn parse_mod_header(line: &str) -> Option<ModHeader> {
    let inner = line.strip_prefix('{')?.strip_suffix('}')?.trim();
    let lower = inner.to_ascii_lowercase();
    let crafted = lower.contains("master crafted");
    let kind = if lower.contains("prefix") {
        ModKind::Prefix
    } else if lower.contains("suffix") {
        ModKind::Suffix
    } else if lower.contains("implicit") {
        ModKind::Implicit
    } else if lower.contains("unique") {
        ModKind::Unique
    } else if lower.contains("enchant") {
        ModKind::Enchant
    } else {
        ModKind::Other
    };
    let rx = regexes();
    let name = rx.quoted.captures(inner).map(|c| c[1].to_string());
    let tier = rx
        .tier
        .captures(inner)
        .and_then(|c| c[1].parse::<u8>().ok());
    Some(ModHeader {
        kind,
        name,
        tier,
        crafted,
    })
}

fn parse_mod_line(
    line: &str,
    header: Option<&ModHeader>,
    locale: &LocaleMap,
    flags: &mut ItemFlags,
) -> Option<ModRoll> {
    let mut text = line.trim();
    let mut crafted = header.map(|h| h.crafted).unwrap_or(false);
    let mut fractured = false;

    // Strip trailing type markers (possibly several, e.g. `... (crafted)` after
    // `-- Unscalable Value`).
    const MARKERS: &[(&str, u8)] = &[
        ("(augmented)", 0),
        ("(crafted)", 1),
        ("(fractured)", 2),
        ("(implicit)", 0),
        ("(enchant)", 0),
        ("(scourge)", 0),
        ("-- unscalable value", 3),
    ];
    loop {
        let lower = text.to_ascii_lowercase();
        let mut stripped = false;
        for (marker, kind) in MARKERS {
            if lower.ends_with(marker) {
                match kind {
                    1 => crafted = true,
                    2 => fractured = true,
                    _ => {}
                }
                text = text[..text.len() - marker.len()].trim_end();
                stripped = true;
                break;
            }
        }
        if !stripped {
            break;
        }
    }
    if text.is_empty() || text.starts_with('(') {
        return None;
    }

    // Ranges and reminder fragments live inside parentheses; the rolled value is
    // the first number outside them.
    let without_parens = strip_parentheses(text);
    let numbers: Vec<f64> = regexes()
        .number
        .find_iter(&without_parens)
        .filter_map(|m| m.as_str().parse::<f64>().ok())
        .collect();
    let value = numbers.first().copied().unwrap_or(0.0);
    let cleaned = clean_stat_text(&without_parens);
    if cleaned.is_empty() && numbers.is_empty() {
        return None;
    }
    let stat = resolve_stat(&cleaned, locale);
    if stat.is_empty() {
        return None;
    }
    if fractured {
        flags.fractured = true;
    }
    Some(ModRoll {
        stat,
        value,
        tier: header.and_then(|h| h.tier),
        name: header.and_then(|h| h.name.clone()),
        crafted,
    })
}

fn strip_parentheses(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut depth: i32 = 0;
    for ch in s.chars() {
        match ch {
            '(' => depth += 1,
            ')' => {
                if depth > 0 {
                    depth -= 1;
                }
            }
            _ if depth == 0 => out.push(ch),
            _ => {}
        }
    }
    out
}

/// Strip numbers, operators and punctuation from a modifier line, collapse
/// whitespace: `"+45 to maximum Life"` → `"to maximum Life"`.
fn clean_stat_text(s: &str) -> String {
    let rx = regexes();
    let no_numbers = rx.number.replace_all(s, " ");
    let mut out = String::with_capacity(no_numbers.len());
    let mut last_space = true;
    for ch in no_numbers.chars() {
        if ch.is_alphanumeric() || ch == '_' {
            out.push(ch);
            last_space = false;
        } else if !last_space {
            out.push(' ');
            last_space = true;
        }
    }
    out.trim().to_string()
}

/// Locale-aware stat lookup with deterministic slug fallback.
pub fn resolve_stat(cleaned: &str, locale: &LocaleMap) -> String {
    if let Some(id) = locale.get(cleaned) {
        return id.clone();
    }
    let lower = cleaned.to_ascii_lowercase();
    if let Some(id) = locale.get(&lower) {
        return id.clone();
    }
    slugify(cleaned)
}

/// Lowercase identifier slug: non-alphanumeric runs become `_`, trimmed.
pub fn slugify(input: &str) -> String {
    let mut out = String::new();
    let mut last_sep = true;
    for ch in input.chars() {
        if ch.is_alphanumeric() {
            for lc in ch.to_lowercase() {
                out.push(lc);
            }
            last_sep = false;
        } else if !last_sep {
            out.push('_');
            last_sep = true;
        }
    }
    while out.ends_with('_') {
        out.pop();
    }
    out
}
