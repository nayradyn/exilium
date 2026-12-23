//! Shared item fixtures for the UI crate's unit tests.
//!
//! Kept tiny and deterministic: the tests only rely on rarity, base id and
//! "has at least one mod" semantics, never on specific rolled values.

use exilium_data::{Item, ItemFlags, ModRoll, Rarity};

fn roll(stat: &str, value: f64, tier: u8) -> ModRoll {
    ModRoll {
        stat: stat.to_owned(),
        value,
        tier: Some(tier),
        name: None,
        crafted: false,
    }
}

fn item(base: &str, rarity: Rarity, mods: Vec<ModRoll>) -> Item {
    Item {
        base: base.to_owned(),
        ilvl: 68,
        rarity,
        quality: 0,
        sockets: Vec::new(),
        mods,
        flags: ItemFlags::default(),
        raw_text: None,
    }
}

/// Rare belt with two explicit mods (1 prefix, 1 suffix). The first mod is
/// the fire-resonance stat the price-check tests assert on.
pub fn rare_item() -> Item {
    item(
        "ornate_belt",
        Rarity::Rare,
        vec![
            roll("fire_resonance_%", 32.0, 2),
            roll("maximum_life", 78.0, 2),
        ],
    )
}

/// Magic belt with two mods.
pub fn magic_item() -> Item {
    item(
        "ornate_belt",
        Rarity::Magic,
        vec![roll("life", 42.0, 4), roll("fire_res", 18.0, 5)],
    )
}

/// Normal (white) belt: no mods.
pub fn normal_item() -> Item {
    item("ornate_belt", Rarity::Normal, Vec::new())
}

/// Unique ring (uniques are never craftable through the crafting tab).
pub fn unique_item() -> Item {
    item(
        "sapphire_ring",
        Rarity::Unique,
        vec![roll("cold_res", 40.0, 1), roll("mana", 60.0, 1)],
    )
}
