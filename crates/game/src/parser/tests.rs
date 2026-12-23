//! Parser unit tests with realistic PoE2 tooltip fixtures.

use super::*;
use crate::parser::links::{classify_clipboard, parse_clipboard, ClipboardContent};
use crate::parser::sockets::parse_sockets;
use exilium_data::{Rarity, SocketColor};

fn fixture(name: &str) -> String {
    let path = format!(
        "{}/tests/fixtures/{}",
        env!("CARGO_MANIFEST_DIR"),
        name
    );
    std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("missing fixture {path}: {e}"))
}

fn mod_values(item: &Item) -> Vec<f64> {
    item.mods.iter().map(|m| m.value).collect()
}

#[test]
fn rare_belt_structured_ctrlc() {
    let item = parse_tooltip(&fixture("rare_belt_ctrlc.txt")).expect("parse rare belt");
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.base, "ornate_belt");
    assert_eq!(item.ilvl, 80);
    assert_eq!(item.quality, 0);
    assert!(item.sockets.is_empty());
    assert_eq!(item.mods.len(), 4);
    assert_eq!(mod_values(&item), vec![35.0, 28.0, 22.0, 18.0]);
    assert_eq!(item.mods[0].stat, "to_maximum_life");
    assert_eq!(item.mods[1].stat, "to_fire_resistance");
    assert_eq!(item.mods[3].stat, "to_lightning_resistance");
    assert!(item.flags.corrupted);
    assert!(!item.flags.fractured);
    assert!(item.raw_text.is_some());
    // Requirement lines must not leak into mods.
    assert!(item.mods.iter().all(|m| !m.stat.contains("level")));
}

#[test]
fn unique_gloves_structured_ctrlc() {
    let item = parse_tooltip(&fixture("unique_gloves_ctrlc.txt")).expect("parse unique");
    assert_eq!(item.rarity, Rarity::Unique);
    assert_eq!(item.base, "sovereign_gloves");
    assert_eq!(item.ilvl, 76);
    // implicit + 3 unique modifiers
    assert_eq!(item.mods.len(), 4);
    assert_eq!(mod_values(&item), vec![30.0, 45.0, 32.0, 20.0]);
    assert!(item.flags.corrupted);
    // `{ Unique Modifier }` header yields no tier / name.
    assert_eq!(item.mods[1].tier, None);
    assert_eq!(item.mods[1].name, None);
    assert!(!item.mods[1].crafted);
}

#[test]
fn skill_gem_structured_ctrlc() {
    let item = parse_tooltip(&fixture("gem_spark_ctrlc.txt")).expect("parse gem");
    assert_eq!(item.rarity, Rarity::Gem);
    assert_eq!(item.base, "spark");
    assert_eq!(item.ilvl, 0);
    assert!(item.mods.is_empty(), "gem prose must not become mods");
    assert!(item.flags == ItemFlags::default());
}

#[test]
fn currency_exalted_structured_ctrlc() {
    let item = parse_tooltip(&fixture("currency_exalted_ctrlc.txt")).expect("parse currency");
    assert_eq!(item.rarity, Rarity::Currency);
    assert_eq!(item.base, "exalted_orb");
    assert!(item.mods.is_empty(), "currency description prose must not become mods");
    assert_eq!(item.quality, 0);
    assert_eq!(item.ilvl, 0);
}

#[test]
fn corrupted_weapon_quality_sockets_ranges() {
    let item = parse_tooltip(&fixture("corrupted_weapon_ctrlc.txt")).expect("parse weapon");
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.base, "warden_bow");
    assert_eq!(item.quality, 20);
    assert_eq!(item.ilvl, 82);
    assert!(item.flags.corrupted);
    assert!(item.flags.fractured, "(fractured) marker sets the flag");
    // `Sockets: S S` -> two groups of one PoE2 generic socket each.
    assert_eq!(item.sockets.len(), 2);
    assert_eq!(item.sockets[0].len(), 1);
    assert_eq!(item.sockets[0][0].color, SocketColor::White);
    assert_eq!(item.sockets[0][0].meta.as_deref(), Some("socket"));
    // rolled value is outside the parentheses: 45, 10, 28.
    assert_eq!(mod_values(&item), vec![45.0, 10.0, 28.0]);
    assert_eq!(item.mods[1].stat, "adds_to_physical_damage");
    assert!(!item.mods[1].crafted);
    // Weapon property lines (damage, crit, aps) must not appear as mods.
    assert!(item
        .mods
        .iter()
        .all(|m| !m.stat.contains("damage_per") && !m.stat.contains("attacks")));
}

#[test]
fn legacy_human_tooltip_rare_belt() {
    let item = parse_tooltip(&fixture("legacy_rare_belt.txt")).expect("parse legacy belt");
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.base, "ornate_belt");
    assert_eq!(item.ilvl, 80);
    assert_eq!(mod_values(&item), vec![35.0, 28.0, 22.0]);
    assert!(item.flags.corrupted);
}

#[test]
fn legacy_human_tooltip_magic_ring() {
    let item = parse_tooltip(&fixture("legacy_magic_ring.txt")).expect("parse legacy ring");
    assert_eq!(item.rarity, Rarity::Magic);
    assert_eq!(item.base, "sapphire_ring");
    assert_eq!(item.ilvl, 45);
    assert_eq!(mod_values(&item), vec![18.0]);
    assert_eq!(item.mods[0].stat, "to_fire_resistance");
}

#[test]
fn advanced_mod_headers_tier_name_crafted() {
    let item = parse_tooltip(&fixture("advanced_rare_belt.txt")).expect("parse advanced belt");
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.base, "heavy_belt");
    assert_eq!(item.ilvl, 82);
    assert_eq!(item.mods.len(), 3);

    let life = &item.mods[0];
    assert_eq!(life.stat, "to_maximum_life");
    assert_eq!(life.value, 50.0);
    assert_eq!(life.tier, Some(2));
    assert_eq!(life.name.as_deref(), Some("Rotund"));
    assert!(!life.crafted);

    let fire = &item.mods[1];
    assert_eq!(fire.stat, "to_fire_resistance");
    assert_eq!(fire.value, 35.0);
    assert_eq!(fire.tier, Some(1));
    assert_eq!(fire.name.as_deref(), Some("of the Brute"));

    let crafted = &item.mods[2];
    assert_eq!(crafted.stat, "to_armour");
    assert_eq!(crafted.value, 120.0);
    assert_eq!(crafted.tier, Some(3));
    assert_eq!(crafted.name.as_deref(), Some("of the Armadillo"));
    assert!(crafted.crafted, "Master Crafted header + (crafted) marker");
}

#[test]
fn advanced_header_applies_to_hybrid_stat_lines() {
    let text = "\
Item Class: Belts
Rarity: Rare
Test Clasp
Ornate Belt
--------
Item Level: 70
--------
{ Prefix Modifier \"Mammoth's\" (Tier: 1) -- Defences }
39(39-42)% increased Armour
16(16-17)% increased Stun and Block Recovery
--------
";
    let item = parse_tooltip(text).expect("parse hybrid");
    assert_eq!(item.mods.len(), 2);
    for m in &item.mods {
        assert_eq!(m.tier, Some(1));
        assert_eq!(m.name.as_deref(), Some("Mammoth's"));
        assert!(!m.crafted);
    }
    assert_eq!(item.mods[0].value, 39.0);
    assert_eq!(item.mods[0].stat, "increased_armour");
    assert_eq!(item.mods[1].value, 16.0);
    assert_eq!(item.mods[1].stat, "increased_stun_and_block_recovery");
}

#[test]
fn locale_map_and_slug_fallback() {
    let text = "\
Item Class: Belts
Rarity: Rare
Locale Belt
Ornate Belt
--------
Item Level: 60
--------
+45 to maximum Life
+30% to Fire Resistance
";
    let mut locale = LocaleMap::new();
    locale.insert("to maximum life".into(), "life".into());
    // Exact-case key also supported.
    locale.insert("to Fire Resistance".into(), "fire_resonance_%".into());

    let item = parse_tooltip_with_locale(text, &locale).expect("parse localized");
    assert_eq!(item.mods[0].stat, "life");
    assert_eq!(item.mods[1].stat, "fire_resonance_%");
    assert_eq!(mod_values(&item), vec![45.0, 30.0]);

    // Without the locale table both fall back to deterministic slugs.
    let bare = parse_tooltip(text).expect("parse bare");
    assert_eq!(bare.mods[0].stat, "to_maximum_life");
    assert_eq!(bare.mods[1].stat, "to_fire_resistance");

    assert_eq!(
        resolve_stat("To Maximum Life", &LocaleMap::new()),
        "to_maximum_life"
    );
    assert_eq!(slugify("Ornate Belt"), "ornate_belt");
    assert_eq!(slugify("  Two-Handed Axe!  "), "two_handed_axe");
}

#[test]
fn modifier_values_ranges_negatives_decimals_markers() {
    let text = "\
Item Class: Rings
Rarity: Rare
Test Loop
Sapphire Ring
--------
Item Level: 50
--------
Adds 19(14-21) to 34(32-38) Physical Damage
-12% to all Elemental Resistances
1.5% of Life Regenerated per Second
Cannot be Frozen (crafted)
--------
";
    let item = parse_tooltip(text).expect("parse inline mods");
    assert_eq!(item.mods.len(), 4);
    assert_eq!(item.mods[0].value, 19.0, "first number outside parens");
    assert_eq!(item.mods[0].stat, "adds_to_physical_damage");
    assert_eq!(item.mods[1].value, -12.0);
    assert_eq!(item.mods[1].stat, "to_all_elemental_resistances");
    assert_eq!(item.mods[2].value, 1.5);
    assert_eq!(item.mods[3].value, 0.0, "numberless mod keeps 0.0");
    assert!(item.mods[3].crafted, "(crafted) marker");
    assert!(!item.flags.fractured);
}

#[test]
fn chat_prefixed_item_text_is_sliced_from_item_class() {
    let text = format!(
        "[Trade] SomeSeller: here is the belt\n{}",
        fixture("rare_belt_ctrlc.txt")
    );
    let item = parse_tooltip(&text).expect("parse chat-prefixed item");
    assert_eq!(item.rarity, Rarity::Rare);
    assert_eq!(item.base, "ornate_belt");
    assert_eq!(item.mods.len(), 4);
}

#[test]
fn sockets_poe1_and_poe2_formats() {
    let groups = parse_sockets("R-G-B R");
    assert_eq!(groups.len(), 2);
    assert_eq!(groups[0].len(), 3);
    assert_eq!(groups[0][0].color, SocketColor::Red);
    assert_eq!(groups[0][1].color, SocketColor::Green);
    assert_eq!(groups[0][2].color, SocketColor::Blue);
    assert_eq!(groups[1].len(), 1);
    assert_eq!(groups[1][0].color, SocketColor::Red);

    let poe2 = parse_sockets("S S");
    assert_eq!(poe2.len(), 2);
    assert_eq!(poe2[0][0].meta.as_deref(), Some("socket"));
    assert!(parse_sockets("").is_empty());
}

#[test]
fn rejects_unrecognized_and_empty_text() {
    assert!(matches!(parse_tooltip(""), Err(GameError::Parse(_))));
    assert!(matches!(
        parse_tooltip("wtb 10 divine for exalted orb"),
        Err(GameError::Parse(_))
    ));
    assert!(matches!(
        parse_tooltip("Item Class: Belts\nRarity: Rare\n"),
        Err(GameError::Parse(_))
    ));
}

#[test]
fn clipboard_classification_trade_url_and_chat_link_stub() {
    let url = "https://www.pathofexile.com/trade2/search/poe2/Standard/abc123XYZ";
    match classify_clipboard(url) {
        ClipboardContent::TradeUrl(link) => {
            assert_eq!(link.game, "poe2");
            assert_eq!(link.league, "Standard");
            assert_eq!(link.query_id, "abc123XYZ");
        }
        other => panic!("expected trade url, got {other:?}"),
    }
    let err = parse_clipboard(url, &LocaleMap::new()).unwrap_err();
    assert!(matches!(err, GameError::Unsupported(_)));
    assert!(err.to_string().contains("trade search URL"));

    // Raw chat item-link tokens are an undocumented format -> explicit TODO stub.
    let token = "|item|Rare|Doom Clasp|Ornate Belt|abc";
    assert!(matches!(
        classify_clipboard(token),
        ClipboardContent::ChatItemLink(_)
    ));
    let err = parse_clipboard(token, &LocaleMap::new()).unwrap_err();
    assert!(matches!(err, GameError::Unsupported(_)));
    assert!(err.to_string().contains("TODO"));

    assert!(matches!(
        classify_clipboard(&fixture("rare_belt_ctrlc.txt")),
        ClipboardContent::ItemText(_)
    ));
    assert!(matches!(
        classify_clipboard(&fixture("legacy_rare_belt.txt")),
        ClipboardContent::ItemText(_)
    ));
    assert!(matches!(classify_clipboard("just chatting"), ClipboardContent::Unknown));
    assert!(matches!(classify_clipboard("   "), ClipboardContent::Unknown));
}
