//! Trade-site stat id catalog.
//!
//! The official PoE2 trade API identifies modifiers by hashed ids like
//! `explicit.stat_3372524247` (see `GET {base}/data/stats` for the full list).
//! Our shared `exilium-data` model uses human-readable `StatId`s (e.g.
//! `"fire_resonance_%"`), so this module maps canonical stat keys and common
//! spellings onto the trade-site ids, and passes through already-qualified
//! GGG ids untouched.
//!
//! The ids below were verified against the live
//! `https://www.pathofexile.com/api/trade2/data/stats` endpoint (2026-12).

/// A stat catalog entry: canonical key + trade-site id + accepted aliases.
pub struct StatMapping {
    pub canonical: &'static str,
    pub trade_id: &'static str,
    pub aliases: &'static [&'static str],
}

/// Canonical key -> trade id mapping table (live-verified ids).
pub const STAT_TABLE: &[StatMapping] = &[
    // --- resistances -------------------------------------------------------
    StatMapping {
        canonical: "fire_res",
        trade_id: "explicit.stat_3372524247",
        aliases: &[
            "fire_resistance",
            "fire_resonance",
            "fire_resonance_%",
            "fire_res_%",
            "fire%",
        ],
    },
    StatMapping {
        canonical: "cold_res",
        trade_id: "explicit.stat_4220027924",
        aliases: &[
            "cold_resistance",
            "cold_resonance",
            "cold_resonance_%",
            "cold_res_%",
        ],
    },
    StatMapping {
        canonical: "lightning_res",
        trade_id: "explicit.stat_1671376347",
        aliases: &[
            "lightning_resistance",
            "lightning_resonance",
            "lightning_resonance_%",
            "lightning_res_%",
        ],
    },
    StatMapping {
        canonical: "chaos_res",
        trade_id: "explicit.stat_2923486259",
        aliases: &["chaos_resistance", "chaos_resonance", "chaos_res_%"],
    },
    StatMapping {
        canonical: "all_elemental_res",
        trade_id: "explicit.stat_2901986750",
        aliases: &[
            "elemental_resistance",
            "elemental_resonance",
            "all_elemental_resistance",
            "elemental_res_%",
        ],
    },
    StatMapping {
        canonical: "fire_cold_res",
        trade_id: "explicit.stat_2915988346",
        aliases: &["fire_and_cold_res", "fire_cold_resonance"],
    },
    StatMapping {
        canonical: "fire_lightning_res",
        trade_id: "explicit.stat_3441501978",
        aliases: &["fire_and_lightning_res", "fire_lightning_resonance"],
    },
    StatMapping {
        canonical: "cold_lightning_res",
        trade_id: "explicit.stat_4277795662",
        aliases: &["cold_and_lightning_res", "cold_lightning_resonance"],
    },
    StatMapping {
        canonical: "fire_chaos_res",
        trade_id: "explicit.stat_378817135",
        aliases: &["fire_and_chaos_res"],
    },
    StatMapping {
        canonical: "cold_chaos_res",
        trade_id: "explicit.stat_3393628375",
        aliases: &["cold_and_chaos_res"],
    },
    StatMapping {
        canonical: "lightning_chaos_res",
        trade_id: "explicit.stat_3465022881",
        aliases: &["lightning_and_chaos_res"],
    },
    // --- core defenses ------------------------------------------------------
    StatMapping {
        canonical: "life",
        trade_id: "explicit.stat_3299347043",
        aliases: &["maximum_life", "max_life", "+life", "to_maximum_life"],
    },
    StatMapping {
        canonical: "mana",
        trade_id: "explicit.stat_1050105434",
        aliases: &["maximum_mana", "max_mana"],
    },
    StatMapping {
        canonical: "energy_shield",
        trade_id: "explicit.stat_3489782002",
        aliases: &["es", "maximum_energy_shield", "max_es"],
    },
    // --- attributes ---------------------------------------------------------
    StatMapping {
        canonical: "strength",
        trade_id: "explicit.stat_4080418644",
        aliases: &["str", "to_strength"],
    },
    StatMapping {
        canonical: "dexterity",
        trade_id: "explicit.stat_3261801346",
        aliases: &["dex", "to_dexterity"],
    },
    StatMapping {
        canonical: "intelligence",
        trade_id: "explicit.stat_328541901",
        aliases: &["int", "to_intelligence"],
    },
    StatMapping {
        canonical: "all_attributes",
        trade_id: "explicit.stat_1379411836",
        aliases: &["attributes", "to_all_attributes", "all_attrs"],
    },
    StatMapping {
        canonical: "str_dex",
        trade_id: "explicit.stat_538848803",
        aliases: &["strength_and_dexterity", "strength_dexterity"],
    },
    StatMapping {
        canonical: "str_int",
        trade_id: "explicit.stat_1535626285",
        aliases: &["strength_and_intelligence", "strength_intelligence"],
    },
    StatMapping {
        canonical: "dex_int",
        trade_id: "explicit.stat_2300185227",
        aliases: &["dexterity_and_intelligence", "dexterity_intelligence"],
    },
    // --- offense / utility --------------------------------------------------
    StatMapping {
        canonical: "attack_speed",
        trade_id: "explicit.stat_681332047",
        aliases: &["increased_attack_speed", "aps"],
    },
    StatMapping {
        canonical: "cast_speed",
        trade_id: "explicit.stat_2891184298",
        aliases: &["increased_cast_speed", "increased_casting_speed"],
    },
    StatMapping {
        canonical: "spell_damage",
        trade_id: "explicit.stat_2974417149",
        aliases: &["increased_spell_damage", "spell_dmg"],
    },
    StatMapping {
        canonical: "rarity",
        trade_id: "explicit.stat_3917489142",
        aliases: &["item_rarity", "increased_rarity", "loot_rarity"],
    },
    StatMapping {
        canonical: "movement_speed",
        trade_id: "explicit.stat_2250533757",
        aliases: &["increased_movement_speed", "ms", "move_speed"],
    },
    // --- pseudo stats (folding targets; see `crate::pseudo`) ----------------
    StatMapping {
        canonical: "total_elemental_res",
        trade_id: "pseudo.pseudo_total_elemental_resistance",
        aliases: &["total_elemental_resistance", "total_elemental_res_%"],
    },
    StatMapping {
        canonical: "total_res",
        trade_id: "pseudo.pseudo_total_resistance",
        aliases: &["total_resistance", "total_res_%"],
    },
    StatMapping {
        canonical: "total_fire_res",
        trade_id: "pseudo.pseudo_total_fire_resistance",
        aliases: &["total_fire_resistance"],
    },
    StatMapping {
        canonical: "total_cold_res",
        trade_id: "pseudo.pseudo_total_cold_resistance",
        aliases: &["total_cold_resistance"],
    },
    StatMapping {
        canonical: "total_lightning_res",
        trade_id: "pseudo.pseudo_total_lightning_resistance",
        aliases: &["total_lightning_resistance"],
    },
    StatMapping {
        canonical: "total_chaos_res",
        trade_id: "pseudo.pseudo_total_chaos_resistance",
        aliases: &["total_chaos_resistance"],
    },
    StatMapping {
        canonical: "total_life",
        trade_id: "pseudo.pseudo_total_life",
        aliases: &["total_maximum_life"],
    },
    StatMapping {
        canonical: "total_mana",
        trade_id: "pseudo.pseudo_total_mana",
        aliases: &["total_maximum_mana"],
    },
    StatMapping {
        canonical: "total_strength",
        trade_id: "pseudo.pseudo_total_strength",
        aliases: &["total_to_strength"],
    },
    StatMapping {
        canonical: "total_dexterity",
        trade_id: "pseudo.pseudo_total_dexterity",
        aliases: &["total_to_dexterity"],
    },
    StatMapping {
        canonical: "total_intelligence",
        trade_id: "pseudo.pseudo_total_intelligence",
        aliases: &["total_to_intelligence"],
    },
    StatMapping {
        canonical: "total_all_attributes",
        trade_id: "pseudo.pseudo_total_all_attributes",
        aliases: &["total_to_all_attributes"],
    },
    StatMapping {
        canonical: "total_energy_shield",
        trade_id: "pseudo.pseudo_total_energy_shield",
        aliases: &["total_maximum_energy_shield"],
    },
];

/// Normalize a `StatId` for alias matching: lowercase, strip `%`, convert
/// spaces/hyphens to underscores (so "Fire Resistance" matches the
/// `fire_resistance` alias), trim, drop trailing underscores.
fn normalize(input: &str) -> String {
    input
        .to_lowercase()
        .replace('%', "")
        .replace(['-', ' '], "_")
        .trim()
        .trim_end_matches('_')
        .to_string()
}

/// True when the input already is a qualified GGG trade stat id.
pub fn is_trade_stat_id(input: &str) -> bool {
    input.contains(".stat_") || input.starts_with("pseudo.")
}

/// Map any accepted `StatId` spelling to its canonical key.
///
/// Returns `None` for unknown stats and for already-qualified GGG ids
/// (those are passed through by [`resolve_stat_id`]).
pub fn canonical_stat(input: &str) -> Option<&'static str> {
    if is_trade_stat_id(input) {
        return None;
    }
    let norm = normalize(input);
    STAT_TABLE.iter().find_map(|m| {
        if m.canonical == norm || m.aliases.iter().any(|a| *a == norm) {
            Some(m.canonical)
        } else {
            None
        }
    })
}

/// Resolve a `StatId` (canonical key, alias, or raw GGG id) to the id used in
/// trade-site query JSON.
///
/// * Already-qualified ids (`explicit.stat_*`, `pseudo.*`, ...) pass through.
/// * Canonical keys and aliases are looked up in [`STAT_TABLE`].
/// * Unknown stats return `None`.
pub fn resolve_stat_id(input: &str) -> Option<String> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return None;
    }
    if is_trade_stat_id(trimmed) {
        return Some(trimmed.to_string());
    }
    let norm = normalize(trimmed);
    if let Some(m) = STAT_TABLE
        .iter()
        .find(|m| m.canonical == norm || m.aliases.iter().any(|a| *a == norm))
    {
        return Some(m.trade_id.to_string());
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_canonical_and_aliases() {
        assert_eq!(
            resolve_stat_id("life"),
            Some("explicit.stat_3299347043".into())
        );
        assert_eq!(
            resolve_stat_id("fire_resonance_%"),
            Some("explicit.stat_3372524247".into())
        );
        assert_eq!(
            resolve_stat_id("FIRE Resistance"),
            Some("explicit.stat_3372524247".into())
        );
    }

    #[test]
    fn passes_through_ggg_ids() {
        assert_eq!(
            resolve_stat_id("explicit.stat_3372524247"),
            Some("explicit.stat_3372524247".into())
        );
        assert_eq!(
            resolve_stat_id("pseudo.pseudo_total_life"),
            Some("pseudo.pseudo_total_life".into())
        );
    }

    #[test]
    fn unknown_returns_none() {
        assert_eq!(resolve_stat_id("totally_not_a_stat"), None);
        assert_eq!(resolve_stat_id(""), None);
    }

    #[test]
    fn canonical_keys_match_pseudo_rules() {
        // every pseudo rule target must be resolvable
        for key in [
            "total_elemental_res",
            "total_res",
            "total_life",
            "total_mana",
        ] {
            assert!(resolve_stat_id(key).is_some(), "{key} unresolved");
        }
    }
}
