//! x2-data — shared game-data models for Exiled Exchange RS.
//!
//! This crate is the single source of truth for item/mod/query types that
//! every other crate (craft, trade, game, ui) codes against. Do not fork
//! these types elsewhere; extend them here.

use serde::{Deserialize, Serialize};

pub mod prelude {
    pub use super::{
        BaseDef, BaseId, CurrencyDef, CurrencyId, GameData, Item, ItemFlags, ModRoll, ModDef,
        Rarity, Socket, SocketGroup, StatId, TradeQuery,
    };
    pub use super::loader::{LoadError, SEEDS_SUBDIR};
}

pub mod loader;

/// Stable string id used across crates (e.g. "life", "fire_resonance_%").
pub type StatId = String;
pub type BaseId = String;
pub type CurrencyId = String;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Rarity {
    Normal,
    Magic,
    Rare,
    Unique,
    Currency,
    Gem,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum SocketColor {
    Red,
    Green,
    Blue,
    White,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Socket {
    pub color: SocketColor,
    /// Glyph/soul-core slots in PoE2 weapon sockets, if any.
    pub meta: Option<String>,
}

/// PoE2 groups sockets; keep ordering significant.
pub type SocketGroup = Vec<Vec<Socket>>;

// NOTE: `Copy` is intentionally not derived here — `influenced` holds an owned
// String. (This derive was a pre-existing compile error in the seed of the
// crate; removing Copy keeps the type usable with Clone + Default.)
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ItemFlags {
    #[serde(default)]
    pub corrupted: bool,
    #[serde(default)]
    pub mirrored: bool,
    #[serde(default)]
    pub synthesized: bool,
    #[serde(default)]
    pub influenced: Option<String>,
    #[serde(default)]
    pub fractured: bool,
}

/// A rolled modifier on an item: which stat, rolled value, and tier bucket.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModRoll {
    pub stat: StatId,
    pub value: f64,
    #[serde(default)]
    pub tier: Option<u8>,
    /// Free-form label like "of the brute" when the game shows one.
    #[serde(default)]
    pub name: Option<String>,
    /// true when this roll is a crafted/prefixed mod rather than a random roll.
    #[serde(default)]
    pub crafted: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Item {
    pub base: BaseId,
    pub ilvl: u16,
    pub rarity: Rarity,
    #[serde(default)]
    pub quality: u8,
    #[serde(default)]
    pub sockets: SocketGroup,
    #[serde(default)]
    pub mods: Vec<ModRoll>,
    #[serde(default)]
    pub flags: ItemFlags,
    /// Original tooltip text if parsed from clipboard (kept for UI display).
    #[serde(default)]
    pub raw_text: Option<String>,
}

impl Item {
    pub fn is_craftable(&self) -> bool {
        matches!(self.rarity, Rarity::Magic | Rarity::Rare)
    }
}

// ---------------------------------------------------------------------------
// Static data definitions (loaded from seed JSON by the data pipeline)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModDef {
    pub stat: StatId,
    pub domain: ModDomain,
    /// Tiers from strongest (1) to weakest; each has inclusive value range + weight.
    pub tiers: Vec<ModTier>,
    #[serde(default)]
    pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ModDomain {
    Prefix,
    Suffix,
    /// Enchantment / meta mod — not part of the normal affix pool.
    Meta,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModTier {
    pub tier: u8,
    pub min: f64,
    pub max: f64,
    /// Relative roll weight inside the pool at the mod's item-level bracket.
    pub weight: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BaseDef {
    pub id: BaseId,
    pub name: String,
    pub category: String,
    #[serde(default)]
    pub ilvl_range: Option<(u16, u16)>,
    #[serde(default)]
    pub sockets: SocketGroup,
    /// Attribute requirements, triple-attribute bases etc.
    #[serde(default)]
    pub attributes: Vec<(String, u16)>,
    #[serde(default)]
    pub special: Vec<String>, // "gloam", "tenebrous", "triple_attribute", ...
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CurrencyDef {
    pub id: CurrencyId,
    pub name: String,
    /// Chaos-equivalent price used for cost breakdowns (user-overridable).
    #[serde(default)]
    pub chaos_equivalent: Option<f64>,
}

/// Aggregated static dataset shipped with the binary.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GameData {
    pub bases: Vec<BaseDef>,
    pub mods: Vec<ModDef>,
    pub currencies: Vec<CurrencyDef>,
    /// stat id -> localized names per language code ("en", "zh", ...).
    #[serde(default)]
    pub locales: Vec<(StatId, Vec<(String, String)>)>,
}

impl GameData {
    pub fn find_base(&self, id: &str) -> Option<&BaseDef> {
        self.bases.iter().find(|b| b.id == id)
    }
    pub fn find_mod(&self, stat: &str) -> Option<&ModDef> {
        self.mods.iter().find(|m| m.stat == stat)
    }
}

// ---------------------------------------------------------------------------
// Trade query model (mirrors the official PoE2 trade site filter schema)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GroupKind {
    /// Every stat filter must match.
    And,
    /// At least N of the filters must match.
    Count(usize),
    /// Values are summed; the sum must reach a target.
    WeightedSum,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatFilter {
    pub stat: StatId,
    pub min: Option<f64>,
    pub max: Option<f64>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct StatGroup {
    pub kind: GroupKind,
    #[serde(default)]
    pub target: Option<f64>,
    pub filters: Vec<StatFilter>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SellerStatus {
    Any,
    Online,
    InstantBuyout,
    OnlineInLeague,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TradeQuery {
    pub name: Option<String>,
    pub category: Option<String>,
    pub rarity: Option<Rarity>,
    pub ilvl_min: Option<u16>,
    pub ilvl_max: Option<u16>,
    pub quality_min: Option<u8>,
    pub groups: Vec<StatGroup>,
    pub status: SellerStatus,
    pub league: String,
    pub price_currency: String,
    pub sort_by_price: bool,
}

impl TradeQuery {
    /// Build a query from a hovered item: same base, its mods as And-group.
    pub fn from_item(item: &Item) -> Self {
        Self {
            name: None,
            category: None,
            rarity: Some(item.rarity),
            ilvl_min: Some(item.ilvl.saturating_sub(2)),
            ilvl_max: Some(item.ilvl + 2),
            quality_min: Some(item.quality),
            groups: vec![StatGroup {
                kind: GroupKind::And,
                target: None,
                filters: item
                    .mods
                    .iter()
                    .map(|m| StatFilter {
                        stat: m.stat.clone(),
                        min: Some(m.value),
                        max: None,
                    })
                    .collect(),
            }],
            status: SellerStatus::Any,
            league: "Affliction".into(),
            price_currency: "chaos".into(),
            sort_by_price: true,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn item_from_query_roundtrip() {
        let item = Item {
            base: "ornate_belt".into(),
            ilvl: 68,
            rarity: Rarity::Rare,
            quality: 0,
            sockets: vec![],
            mods: vec![ModRoll {
                stat: "fire_resonance_%".into(),
                value: 30.0,
                tier: Some(3),
                name: None,
                crafted: false,
            }],
            flags: ItemFlags::default(),
            raw_text: None,
        };
        let q = TradeQuery::from_item(&item);
        assert_eq!(q.groups.len(), 1);
        assert_eq!(q.groups[0].filters[0].stat, "fire_resonance_%");
        let s = serde_json::to_string(&item).unwrap();
        let back: Item = serde_json::from_str(&s).unwrap();
        assert_eq!(back.mods[0].value, 30.0);
    }
}