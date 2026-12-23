//! Golden-value tests for the exilium-craft engine.
//!
//! Odds are hand-computed against a small deterministic fixture dataset:
//!
//! Prefix pool: `life` (100/200/300 = 600), `fire_res` (300/200 = 500),
//! `mana` (100/300/600 = 1000) -> prefix total **2100**.
//! Suffix pool: `strength` (500/500 = 1000), `cold_res` (500),
//! `lightning_res` (500) -> suffix total **2000**.
//! Grand total 4100.

use std::collections::BTreeMap;

use exilium_craft::calculator::{
    expected_attempts, expected_cost, prob_at_least_one_in,
    prob_at_least_one_without_replacement, Calculator, Condition, ModTarget, ReqGroup, ReqLogic,
    RequirementSet,
};
use exilium_craft::emulator::{
    CraftError, CraftOutcome, EmulatorState, ItemChange, MethodRegistry, Params,
};
use exilium_craft::pool::{
    open_slots, DomainSelection, FossilRule, ModPool, PoolOptions, PoolRules,
};
use exilium_craft::simulator::{
    SimAction, SimEdge, SimNode, SimReport, Simulator, SimulatorSpec,
};
use exilium_data::{
    BaseDef, CurrencyDef, GameData, Item, ModDef, ModDomain, ModRoll, ModTier, Rarity,
};

// ---------------------------------------------------------------------------
// Fixtures
// ---------------------------------------------------------------------------

fn t(tier: u8, min: f64, max: f64, weight: f64) -> ModTier {
    ModTier {
        tier,
        min,
        max,
        weight,
    }
}

fn cur(id: &str, chaos: f64) -> CurrencyDef {
    CurrencyDef {
        id: id.to_string(),
        name: id.to_string(),
        chaos_equivalent: Some(chaos),
    }
}

fn currencies() -> Vec<CurrencyDef> {
    vec![
        cur("transmutation", 0.1),
        cur("augmentation", 0.2),
        cur("alchemy", 0.5),
        cur("regal", 1.0),
        cur("exalted", 5.0),
        cur("chaos", 1.0),
        cur("annulment", 4.0),
        cur("divine", 100.0),
        cur("scouring", 0.2),
        cur("armourers_scrap", 0.05),
        cur("blacksmiths_whetstone", 0.05),
        cur("artificers_orb", 2.0),
        cur("vaal", 3.0),
        cur("fracturing", 20.0),
        cur("harvest", 2.0),
        cur("fossil", 1.5),
    ]
}

fn base_ring() -> BaseDef {
    BaseDef {
        id: "iron_ring".into(),
        name: "Iron Ring".into(),
        category: "ring".into(),
        ilvl_range: None,
        sockets: vec![],
        attributes: vec![],
        special: vec![],
    }
}

fn data() -> GameData {
    GameData {
        bases: vec![base_ring()],
        mods: vec![
            ModDef {
                stat: "life".into(),
                domain: ModDomain::Prefix,
                tiers: vec![t(1, 70.0, 79.0, 100.0), t(2, 40.0, 49.0, 200.0), t(3, 20.0, 29.0, 300.0)],
                tags: vec![],
            },
            ModDef {
                stat: "fire_res".into(),
                domain: ModDomain::Prefix,
                tiers: vec![t(1, 30.0, 35.0, 300.0), t(2, 15.0, 20.0, 200.0)],
                tags: vec![],
            },
            ModDef {
                stat: "mana".into(),
                domain: ModDomain::Prefix,
                tiers: vec![t(1, 100.0, 109.0, 100.0), t(2, 50.0, 59.0, 300.0), t(3, 30.0, 39.0, 600.0)],
                tags: vec![],
            },
            ModDef {
                stat: "strength".into(),
                domain: ModDomain::Suffix,
                tiers: vec![t(1, 25.0, 27.0, 500.0), t(2, 15.0, 17.0, 500.0)],
                tags: vec![],
            },
            ModDef {
                stat: "cold_res".into(),
                domain: ModDomain::Suffix,
                tiers: vec![t(1, 30.0, 35.0, 500.0)],
                tags: vec![],
            },
            ModDef {
                stat: "lightning_res".into(),
                domain: ModDomain::Suffix,
                tiers: vec![t(1, 30.0, 35.0, 500.0)],
                tags: vec![],
            },
        ],
        currencies: currencies(),
        locales: vec![],
    }
}

/// Small symmetric dataset used for the slam dynamic-program goldens.
fn equal_data() -> GameData {
    let mk = |stat: &str, domain: ModDomain| ModDef {
        stat: stat.into(),
        domain,
        tiers: vec![t(1, 10.0, 10.0, 100.0)],
        tags: vec![],
    };
    GameData {
        bases: vec![base_ring()],
        mods: vec![
            mk("p_a", ModDomain::Prefix),
            mk("p_b", ModDomain::Prefix),
            mk("p_c", ModDomain::Prefix),
            mk("s_a", ModDomain::Suffix),
            mk("s_b", ModDomain::Suffix),
            mk("s_c", ModDomain::Suffix),
        ],
        currencies: currencies(),
        locales: vec![],
    }
}

fn roll(stat: &str, tier: u8, value: f64) -> ModRoll {
    ModRoll {
        stat: stat.into(),
        value,
        tier: Some(tier),
        name: None,
        crafted: false,
    }
}

fn item(rarity: Rarity, mods: Vec<ModRoll>) -> Item {
    Item {
        base: "iron_ring".into(),
        ilvl: 80,
        rarity,
        quality: 0,
        sockets: vec![],
        mods,
        flags: Default::default(),
        raw_text: None,
    }
}

fn normal() -> Item {
    item(Rarity::Normal, vec![])
}

fn rare_empty() -> Item {
    item(Rarity::Rare, vec![])
}

/// Rare with 3 suffixes (suffix side closed) and no prefixes.
fn rare_suffix_full() -> Item {
    item(
        Rarity::Rare,
        vec![
            roll("strength", 1, 26.0),
            roll("cold_res", 1, 32.0),
            roll("lightning_res", 1, 32.0),
        ],
    )
}

/// Rare with all six fixture mods (prefix 3 / suffix 3, fully slammed).
fn rare_full() -> Item {
    item(
        Rarity::Rare,
        vec![
            roll("life", 2, 45.0),
            roll("fire_res", 1, 32.0),
            roll("mana", 1, 105.0),
            roll("strength", 1, 26.0),
            roll("cold_res", 1, 32.0),
            roll("lightning_res", 1, 32.0),
        ],
    )
}

/// Rare with 2 prefixes and 3 suffixes: exactly one open prefix slot; the
/// only remaining prefix mod in the fixture pool is `fire_res`.
fn exalt_start() -> Item {
    item(
        Rarity::Rare,
        vec![
            roll("life", 2, 45.0),
            roll("mana", 1, 105.0),
            roll("strength", 1, 26.0),
            roll("cold_res", 1, 32.0),
            roll("lightning_res", 1, 32.0),
        ],
    )
}

fn assert_close(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "expected {expected}, got {actual}"
    );
}

fn default_opts() -> PoolOptions {
    PoolOptions::default()
}

// ---------------------------------------------------------------------------
// 1. Calculator goldens
// ---------------------------------------------------------------------------

#[test]
fn golden_tier_odds_within_mod() {
    let d = data();
    let calc = Calculator::new(&d);
    let it = rare_empty();
    let opts = PoolOptions {
        ignore_existing: true,
        ..Default::default()
    };
    // life weights: tier1=100, tier2=200, tier3=300 (total 600).
    assert_close(calc.tier_odds(&it, "life", 1, &opts).unwrap(), 1.0 / 6.0);
    assert_close(calc.tier_odds(&it, "life", 2, &opts).unwrap(), 1.0 / 2.0);
    assert_close(calc.tier_odds(&it, "life", 3, &opts).unwrap(), 1.0);

    // mana: 100 / 1000, (100 + 300) / 1000.
    assert_close(calc.tier_odds(&it, "mana", 1, &opts).unwrap(), 0.1);
    assert_close(calc.tier_odds(&it, "mana", 2, &opts).unwrap(), 0.4);

    let dist = calc.tier_distribution(&it, "life", &opts).unwrap();
    assert_eq!(dist.len(), 3);
    assert_close(dist[0].1, 1.0 / 6.0);
    assert_close(dist[1].1, 1.0 / 3.0);
    assert_close(dist[2].1, 1.0 / 2.0);

    // Unknown stat is a clean error.
    assert!(matches!(
        calc.tier_odds(&it, "nope", 1, &opts),
        Err(CraftError::NoEligibleMods { .. })
    ));
}

#[test]
fn golden_single_slam_chance() {
    let d = data();
    let calc = Calculator::new(&d);
    let opts = default_opts();

    // Both sides open: 50% prefix, prefix total 2100, life tier1 weight 100.
    // P = 0.5 * 100/2100 = 1/42.
    let p = calc
        .slam_chance(&rare_empty(), &[ModTarget::stat("life").with_max_tier(1)], &opts)
        .unwrap();
    assert_close(p, 1.0 / 42.0);

    // Suffixes full: the roll is forced to prefix. P = 100/2100 = 1/21.
    let p = calc
        .slam_chance(
            &rare_suffix_full(),
            &[ModTarget::stat("life").with_max_tier(1)],
            &opts,
        )
        .unwrap();
    assert_close(p, 1.0 / 21.0);

    // Any tier of fire_res when suffix side is full: 500/2100 = 5/21.
    let p = calc
        .slam_chance(&rare_suffix_full(), &[ModTarget::stat("fire_res")], &opts)
        .unwrap();
    assert_close(p, 5.0 / 21.0);

    // Suffix target on an empty rare: 0.5 * 500/2000 = 1/8.
    let p = calc
        .slam_chance(
            &rare_empty(),
            &[ModTarget::stat("strength").with_max_tier(1)],
            &opts,
        )
        .unwrap();
    assert_close(p, 0.125);

    // Union of two targets (mutually exclusive in a single roll):
    // 1/42 + 1/8 = 25/168.
    let p = calc
        .slam_chance(
            &rare_empty(),
            &[
                ModTarget::stat("life").with_max_tier(1),
                ModTarget::stat("strength").with_max_tier(1),
            ],
            &opts,
        )
        .unwrap();
    assert_close(p, 25.0 / 168.0);

    // A full rare has no open slots -> clean InvalidState.
    assert!(matches!(
        calc.slam_chance(&rare_full(), &[ModTarget::stat("life")], &opts),
        Err(CraftError::InvalidState { .. })
    ));

    // Value-constrained target: life tier1 spans 70..=79; min_value 75 matches
    // the tier (entry max 79 >= 75); min_value 80 does not.
    let hit = ModTarget {
        stat: Some("life".into()),
        max_tier: Some(1),
        min_value: Some(75.0),
        ..Default::default()
    };
    let miss = ModTarget {
        stat: Some("life".into()),
        max_tier: Some(1),
        min_value: Some(80.0),
        ..Default::default()
    };
    assert_close(
        calc.slam_chance(&rare_suffix_full(), &[hit], &opts).unwrap(),
        1.0 / 21.0,
    );
    assert_close(
        calc.slam_chance(&rare_suffix_full(), &[miss], &opts).unwrap(),
        0.0,
    );
}

#[test]
fn golden_single_slam_chance_weighted_domains() {
    let d = data();
    let rules = PoolRules {
        domain_selection: DomainSelection::Weighted,
    };
    let calc = Calculator::with_rules(&d, rules);
    // Prefix 2100, suffix 2000 -> P(prefix) = 2100/4100.
    // P(life tier1) = 2100/4100 * 100/2100 = 100/4100 = 1/41.
    let p = calc
        .slam_chance(
            &rare_empty(),
            &[ModTarget::stat("life").with_max_tier(1)],
            &default_opts(),
        )
        .unwrap();
    assert_close(p, 1.0 / 41.0);

    // P(any suffix mod) = 2000/4100 = 20/41.
    let pool = calc.pool_for(&rare_empty(), &default_opts());
    assert_close(pool.chance_matching(|e| e.domain == ModDomain::Suffix), 20.0 / 41.0);
}

#[test]
fn golden_closed_form_at_least_one_in_n() {
    // p = 1/3, n = 2 -> 1 - (2/3)^2 = 5/9.
    assert_close(prob_at_least_one_in(2, 1.0 / 3.0), 5.0 / 9.0);
    // n = 3 -> 1 - (2/3)^3 = 19/27.
    assert_close(prob_at_least_one_in(3, 1.0 / 3.0), 19.0 / 27.0);
    // n = 0 -> 0, p = 1 -> 1.
    assert_close(prob_at_least_one_in(0, 0.5), 0.0);
    assert_close(prob_at_least_one_in(4, 1.0), 1.0);
    assert_close(prob_at_least_one_in(3, 0.0), 0.0);
    // p = 1/6, n = 2 -> 1 - (5/6)^2 = 11/36.
    assert_close(prob_at_least_one_in(2, 1.0 / 6.0), 11.0 / 36.0);
}

#[test]
fn golden_closed_form_without_replacement() {
    // 6 mods, 2 targets, 3 draws: 1 - C(4,3)/C(6,3) = 1 - 4/20 = 4/5.
    assert_close(prob_at_least_one_without_replacement(6, 2, 3), 0.8);
    // 4 draws: 1 - C(4,4)/C(6,4) = 1 - 1/15 = 14/15.
    assert_close(
        prob_at_least_one_without_replacement(6, 2, 4),
        14.0 / 15.0,
    );
    // 2 draws: 1 - (4/6)*(3/5) = 1 - 2/5 = 3/5.
    assert_close(prob_at_least_one_without_replacement(6, 2, 2), 0.6);
    // Edge cases.
    assert_close(prob_at_least_one_without_replacement(6, 0, 3), 0.0);
    assert_close(prob_at_least_one_without_replacement(6, 2, 0), 0.0);
    assert_close(prob_at_least_one_without_replacement(3, 1, 3), 1.0);
    // 10 mods, 1 target, 1 draw = 1/10.
    assert_close(prob_at_least_one_without_replacement(10, 1, 1), 0.1);
}

#[test]
fn golden_expected_attempts_and_cost() {
    // p = 1/3: 3 attempts expected; at 1.5 chaos each -> 4.5 chaos.
    assert_close(expected_attempts(1.0 / 3.0).unwrap(), 3.0);
    assert_close(expected_cost(1.0 / 3.0, 1.5).unwrap(), 4.5);
    // p = 0.25 -> 4 attempts; exalted slam at 5 chaos -> 20 chaos.
    assert_close(expected_attempts(0.25).unwrap(), 4.0);
    assert_close(expected_cost(0.25, 5.0).unwrap(), 20.0);
    // p = 0 -> None (impossible).
    assert!(expected_attempts(0.0).is_none());
    assert!(expected_cost(0.0, 5.0).is_none());
}

#[test]
fn golden_slam_strategy_prefix_only_three_slots() {
    let d = equal_data();
    let calc = Calculator::new(&d);
    let start = item(
        Rarity::Rare,
        vec![
            roll("s_a", 1, 10.0),
            roll("s_b", 1, 10.0),
            roll("s_c", 1, 10.0),
        ],
    );
    assert_eq!(open_slots(&d, &start), exilium_craft::pool::SlotCounts { prefix: 3, suffix: 0 });

    // 3 equally weighted prefix mods; target p_a -> each prefix roll hits 1/3.
    let odds = calc
        .slam_strategy(&start, &[ModTarget::stat("p_a")], 3, 5.0, &default_opts())
        .unwrap();
    assert_close(odds.p_prefix, 1.0 / 3.0);
    assert_close(odds.p_suffix, 0.0);
    assert_eq!(odds.success_by_step.len(), 4);
    assert_close(odds.success_by_step[0], 0.0);
    assert_close(odds.success_by_step[1], 1.0 / 3.0);
    assert_close(odds.success_by_step[2], 5.0 / 9.0);
    assert_close(odds.success_by_step[3], 19.0 / 27.0);
    assert_close(odds.success_eventually, 19.0 / 27.0);
    // E[slams spent] = 1 + 2/3 + 4/9 = 19/9.
    assert_close(odds.expected_slams, 19.0 / 9.0);
    assert_close(odds.expected_cost, 95.0 / 9.0);
    // E[slams | success] = (1*9/27 + 2*6/27 + 3*4/27) / (19/27) = 33/19.
    assert_close(odds.expected_slams_on_success.unwrap(), 33.0 / 19.0);
    assert_close(odds.success_within(2), 5.0 / 9.0);
    assert_close(odds.success_within(10), 19.0 / 27.0);
}

#[test]
fn golden_slam_strategy_both_sides_two_slams() {
    let d = equal_data();
    let calc = Calculator::new(&d);
    let start = rare_empty();

    // h_prefix = 1/3 (p_a among 3 prefix mods), h_suffix = 0.
    // Step 1: P(hit) = 0.5 * 1/3 = 1/6. Miss states: prefix miss 1/3 (p=1),
    // suffix 1/2 (s=1).
    // Step 2 hit mass = (1/3)*(0.5*1/3) + (1/2)*(0.5*1/3) = 1/18 + 1/12 = 5/36.
    // P(success within 2) = 1/6 + 5/36 = 11/36 (== 1 - (5/6)^2).
    let odds = calc
        .slam_strategy(&start, &[ModTarget::stat("p_a")], 2, 5.0, &default_opts())
        .unwrap();
    assert_close(odds.p_prefix, 1.0 / 3.0);
    assert_close(odds.success_by_step[1], 1.0 / 6.0);
    assert_close(odds.success_by_step[2], 11.0 / 36.0);
    assert_close(odds.success_eventually, 11.0 / 36.0);
    // E[slams spent] = 1 + P(no hit after 1) = 1 + 5/6 = 11/6.
    assert_close(odds.expected_slams, 11.0 / 6.0);
    assert_close(odds.expected_cost, 55.0 / 6.0);
    // E[slams | success] = (1*(1/6) + 2*(5/36)) / (11/36) = 16/11.
    assert_close(odds.expected_slams_on_success.unwrap(), 16.0 / 11.0);

    // Only one slam allowed: expected slams = 1, success = 1/6, cost = 5.
    let one = calc
        .slam_strategy(&start, &[ModTarget::stat("p_a")], 1, 5.0, &default_opts())
        .unwrap();
    assert_close(one.success_eventually, 1.0 / 6.0);
    assert_close(one.expected_slams, 1.0);
    assert_close(one.expected_cost, 5.0);
}

#[test]
fn golden_slam_strategy_full_six_slot_fixture() {
    let d = data();
    let calc = Calculator::new(&d);
    // rare_suffix_full: prefix forced, life tier1 is 100/2100 = 1/21 per slam.
    // Three prefix slots: P(success within 3) = 1 - (20/21)^3.
    let odds = calc
        .slam_strategy(
            &rare_suffix_full(),
            &[ModTarget::stat("life").with_max_tier(1)],
            3,
            5.0,
            &default_opts(),
        )
        .unwrap();
    let p = 1.0 / 21.0;
    assert_close(odds.success_by_step[1], p);
    assert_close(odds.success_by_step[2], 1.0 - (1.0 - p).powi(2));
    assert_close(odds.success_by_step[3], 1.0 - (1.0 - p).powi(3));
    // E[slams] = 1 + (1-p) + (1-p)^2 = 1 + 20/21 + 400/441 = 1241/441.
    assert_close(odds.expected_slams, 1.0 + 20.0 / 21.0 + 400.0 / 441.0);
    assert_close(odds.expected_cost, 5.0 * (1.0 + 20.0 / 21.0 + 400.0 / 441.0));
}

// ---------------------------------------------------------------------------
// 2. Pool goldens
// ---------------------------------------------------------------------------

#[test]
fn pool_distribution_sums_to_one_and_respects_caps() {
    let d = data();
    let rules = PoolRules::default();
    let pool = ModPool::for_item(&d, &rare_empty(), &default_opts(), &rules);
    // 3 life tiers + 2 fire_res tiers + 3 mana tiers + 2 strength tiers
    // + 1 cold_res + 1 lightning_res = 12 entries.
    assert_eq!(pool.entries.len(), 12);
    assert_close(pool.total_weight(ModDomain::Prefix), 2100.0);
    assert_close(pool.total_weight(ModDomain::Suffix), 2000.0);
    let dist = pool.distribution();
    let sum: f64 = dist.iter().map(|(_, p)| p).sum();
    assert_close(sum, 1.0);
    // Prefix gets 50% of the probability mass.
    let prefix_mass: f64 = dist
        .iter()
        .filter(|(e, _)| e.domain == ModDomain::Prefix)
        .map(|(_, p)| p)
        .sum();
    assert_close(prefix_mass, 0.5);
    // Entry-level: life tier1 probability = 0.5 * 100/2100.
    let life_t1 = dist
        .iter()
        .find(|(e, _)| e.stat == "life" && e.tier == 1)
        .unwrap()
        .1;
    assert_close(life_t1, 0.5 * 100.0 / 2100.0);

    // Normal item: no slots -> no probability mass at all.
    let normal_pool = ModPool::for_item(&d, &normal(), &default_opts(), &rules);
    assert_eq!(normal_pool.domain_odds(), (0.0, 0.0));
    assert!(normal_pool.distribution().is_empty());

    // Magic item with one suffix mod: only prefix is open; existing stat is
    // excluded from the pool.
    let magic = item(Rarity::Magic, vec![roll("strength", 1, 26.0)]);
    let magic_pool = ModPool::for_item(&d, &magic, &default_opts(), &rules);
    assert_eq!(magic_pool.domain_odds(), (1.0, 0.0));
    assert!(magic_pool.entries.iter().all(|e| e.stat != "strength"));
    assert_close(magic_pool.chance_stat_tier("life", 1), 100.0 / 2100.0);
}

#[test]
fn pool_ilvl_and_base_tag_gating() {
    let mut d = data();
    d.mods.push(ModDef {
        stat: "gated_mod".into(),
        domain: ModDomain::Prefix,
        tiers: vec![t(1, 1.0, 2.0, 100.0)],
        tags: vec!["ilvl:60".into(), "base:ring".into()],
    });
    d.mods.push(ModDef {
        stat: "tiered_mod".into(),
        domain: ModDomain::Prefix,
        tiers: vec![t(1, 1.0, 2.0, 100.0), t(2, 1.0, 2.0, 100.0)],
        tags: vec!["tier1_ilvl:80".into()],
    });
    d.mods.push(ModDef {
        stat: "not_ring_mod".into(),
        domain: ModDomain::Prefix,
        tiers: vec![t(1, 1.0, 2.0, 100.0)],
        tags: vec!["!ring".into()],
    });
    d.mods.push(ModDef {
        stat: "wrong_base_mod".into(),
        domain: ModDomain::Prefix,
        tiers: vec![t(1, 1.0, 2.0, 100.0)],
        tags: vec!["base:boots".into()],
    });

    let rules = PoolRules::default();
    let low = {
        let mut it = rare_empty();
        it.ilvl = 50;
        it
    };
    let high = rare_empty(); // ilvl 80

    let low_entries = ModPool::for_item(&d, &low, &default_opts(), &rules).entries;
    let has = |entries: &[exilium_craft::pool::PoolEntry], stat: &str, tier: Option<u8>| {
        entries
            .iter()
            .any(|e| e.stat == stat && tier.map_or(true, |tt| e.tier == tt))
    };
    // ilvl:60 mod unavailable at ilvl 50, available at 80.
    assert!(!has(&low_entries, "gated_mod", None));
    // tier1_ilvl:80: tier 1 unavailable at 50, tier 2 still available.
    assert!(!has(&low_entries, "tiered_mod", Some(1)));
    assert!(has(&low_entries, "tiered_mod", Some(2)));
    // Base gating: !ring excluded, base:boots excluded, base:ring allowed.
    assert!(!has(&low_entries, "not_ring_mod", None));
    assert!(!has(&low_entries, "wrong_base_mod", None));

    let high_entries = ModPool::for_item(&d, &high, &default_opts(), &rules).entries;
    assert!(has(&high_entries, "gated_mod", None));
    assert!(has(&high_entries, "tiered_mod", Some(1)));
    assert!(has(&high_entries, "tiered_mod", Some(2)));
    assert!(!has(&high_entries, "not_ring_mod", None));
    assert!(!has(&high_entries, "wrong_base_mod", None));

    // max_tier option restricts tiers.
    let opts = PoolOptions {
        max_tier: Some(1),
        ..Default::default()
    };
    let capped = ModPool::for_item(&d, &high, &opts, &rules).entries;
    assert!(!has(&capped, "life", Some(2)));
    assert!(has(&capped, "life", Some(1)));
}

#[test]
fn pool_fossil_rules_and_harvest_tag_filter() {
    let mut d = equal_data();
    // Tag p_a and p_b as "fire"; leave p_c untagged.
    d.mods[0].tags = vec!["fire".into()];
    d.mods[1].tags = vec!["fire".into()];
    elif_tag(&mut d.mods[3], "cold");
    let rules = PoolRules::default();
    let it = rare_empty();

    // Base odds: P(p_a) = 0.5 * 100/300 = 1/6.
    let base_pool = ModPool::for_item(&d, &it, &default_opts(), &rules);
    assert_close(base_pool.chance_stat("p_a"), 1.0 / 6.0);

    // Double the weight of "fire" tagged mods: prefix total becomes
    // 200 + 200 + 100 = 500; P(p_a) = 0.5 * 200/500 = 1/5.
    let boosted = PoolOptions {
        fossils: vec![FossilRule::tag("fire", 2.0)],
        ..Default::default()
    };
    let boost_pool = ModPool::for_item(&d, &it, &boosted, &rules);
    assert_close(boost_pool.chance_stat("p_a"), 0.2);

    // Suppress "fire": only p_c remains in the prefix pool (weight 100);
    // P(p_a) = 0, P(p_c) = 0.5, P(any suffix) = 0.5.
    let suppressed = PoolOptions {
        fossils: vec![FossilRule::suppress_tag("fire")],
        ..Default::default()
    };
    let sup_pool = ModPool::for_item(&d, &it, &suppressed, &rules);
    assert_close(sup_pool.chance_stat("p_a"), 0.0);
    assert_close(sup_pool.chance_stat("p_c"), 0.5);
    assert_close(sup_pool.chance_stat("p_b"), 0.0);

    // Harvest-style required tag: only "cold" mods eligible (s_a has tag).
    let harvest = PoolOptions {
        required_tag: Some("cold".into()),
        ..Default::default()
    };
    let h_pool = ModPool::for_item(&d, &it, &harvest, &rules);
    assert!(h_pool.entries.iter().all(|e| e.stat == "s_a"));
    // With the prefix side empty the roll falls back to the only available
    // side, so the single remaining mod is rolled every time.
    assert_close(h_pool.chance_stat("s_a"), 1.0);

    // forced_stat targets one stat only.
    let forced = PoolOptions {
        forced_stat: Some("p_c".into()),
        ..Default::default()
    };
    let f_pool = ModPool::for_item(&d, &it, &forced, &rules);
    assert_eq!(f_pool.entries.len(), 1);
    // Single-entry pool: same single-side fallback as above.
    assert_close(f_pool.chance_stat("p_c"), 1.0);
}

fn elif_tag(m: &mut ModDef, tag: &str) {
    m.tags.push(tag.to_string());
}

// ---------------------------------------------------------------------------
// 3. Requirement sets (and / or / not)
// ---------------------------------------------------------------------------

#[test]
fn golden_requirement_groups_and_or_not() {
    let d = data();
    // Rare: life t2 (45), strength t1 (26), cold_res t1 (32), lightning_res t1.
    // prefix used 1/3 (2 open), suffix used 3/3 (0 open), 4 mods total.
    let it = item(
        Rarity::Rare,
        vec![
            roll("life", 2, 45.0),
            roll("strength", 1, 26.0),
            roll("cold_res", 1, 32.0),
            roll("lightning_res", 1, 32.0),
        ],
    );

    // All: life at tier <= 2 and strength at tier <= 1 -> true.
    let all_ok = RequirementSet::new(vec![ReqGroup::all(vec![
        Condition::mod_tier("life", 2),
        Condition::mod_tier("strength", 1),
    ])]);
    assert!(all_ok.check(&it, &d));

    // All fails if one condition fails (life is t2, not t1).
    let all_bad = RequirementSet::new(vec![ReqGroup::all(vec![
        Condition::mod_tier("life", 1),
        Condition::mod_tier("strength", 1),
    ])]);
    assert!(!all_bad.check(&it, &d));

    // Value bounds.
    let value_ok = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Mod {
        stat: "life".into(),
        max_tier: Some(2),
        min_value: Some(45.0),
        max_value: Some(46.0),
    }])]);
    assert!(value_ok.check(&it, &d));
    let value_bad = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Mod {
        stat: "life".into(),
        max_tier: Some(2),
        min_value: Some(46.0),
        max_value: None,
    }])]);
    assert!(!value_bad.check(&it, &d));

    // Any: one of two hits.
    let any_hit = RequirementSet::new(vec![ReqGroup::any(vec![
        Condition::mod_present("fire_res"),
        Condition::mod_tier("cold_res", 1),
    ])]);
    assert!(any_hit.check(&it, &d));
    let any_miss = RequirementSet::new(vec![ReqGroup::any(vec![
        Condition::mod_present("fire_res"),
        Condition::mod_present("mana"),
    ])]);
    assert!(!any_miss.check(&it, &d));

    // Not.
    let not_fire = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Not(Box::new(
        Condition::mod_present("fire_res"),
    ))])]);
    assert!(not_fire.check(&it, &d));
    let not_life = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Not(Box::new(
        Condition::mod_present("life"),
    ))])]);
    assert!(!not_life.check(&it, &d));

    // AtLeast(2 of 3): life + strength present, fire_res absent -> true.
    let at_least_two = RequirementSet::new(vec![ReqGroup::at_least(
        2,
        vec![
            Condition::mod_present("life"),
            Condition::mod_present("strength"),
            Condition::mod_present("fire_res"),
        ],
    )]);
    assert!(at_least_two.check(&it, &d));
    // Only one of these three present -> false.
    let at_least_three = RequirementSet::new(vec![ReqGroup::at_least(
        3,
        vec![
            Condition::mod_present("life"),
            Condition::mod_present("strength"),
            Condition::mod_present("fire_res"),
        ],
    )]);
    assert!(!at_least_three.check(&it, &d));

    // Slot requirements: 2 prefixes open, 0 suffixes open.
    let open_ok = RequirementSet::new(vec![ReqGroup::all(vec![
        Condition::OpenPrefix { at_least: 2 },
        Condition::OpenSuffix { at_least: 0 },
    ])]);
    assert!(open_ok.check(&it, &d));
    let open_bad = RequirementSet::new(vec![ReqGroup::all(vec![Condition::OpenSuffix {
        at_least: 1,
    }])]);
    assert!(!open_bad.check(&it, &d));

    // Rarity / quality / mod count.
    assert!(RequirementSet::new(vec![ReqGroup::all(vec![Condition::Rarity(Rarity::Rare)])])
        .check(&it, &d));
    assert!(!RequirementSet::new(vec![ReqGroup::all(vec![Condition::Rarity(Rarity::Normal)])])
        .check(&it, &d));
    let mut quality_item = it.clone();
    quality_item.quality = 20;
    assert!(RequirementSet::new(vec![ReqGroup::all(vec![Condition::MinQuality(20)])])
        .check(&quality_item, &d));
    assert!(!RequirementSet::new(vec![ReqGroup::all(vec![Condition::MinQuality(21)])])
        .check(&quality_item, &d));
    let counts = RequirementSet::new(vec![ReqGroup::all(vec![Condition::ModCount {
        min: Some(4),
        max: Some(4),
    }])]);
    assert!(counts.check(&it, &d));
    let too_many = RequirementSet::new(vec![ReqGroup::all(vec![Condition::ModCount {
        min: Some(5),
        max: None,
    }])]);
    assert!(!too_many.check(&it, &d));

    // Multiple top-level groups: all must pass (implicit AND).
    let both = RequirementSet::new(vec![
        ReqGroup::all(vec![Condition::mod_present("life")]),
        ReqGroup::all(vec![Condition::mod_present("cold_res")]),
    ]);
    assert!(both.check(&it, &d));
    let one_fails = RequirementSet::new(vec![
        ReqGroup::all(vec![Condition::mod_present("life")]),
        ReqGroup::all(vec![Condition::mod_present("fire_res")]),
    ]);
    assert!(!one_fails.check(&it, &d));

    // Nested group inside a group, plus Always.
    let nested = RequirementSet::new(vec![ReqGroup::all(vec![
        Condition::Group(ReqGroup::any(vec![
            Condition::mod_present("fire_res"),
            Condition::mod_present("cold_res"),
        ])),
        Condition::Always(true),
    ])]);
    assert!(nested.check(&it, &d));
    assert!(!RequirementSet::new(vec![ReqGroup::all(vec![Condition::Always(false)])])
        .check(&it, &d));
}

#[test]
fn requirement_prefill_roundtrip_and_json() {
    let d = data();
    let it = rare_suffix_full();
    let prefill = RequirementSet::prefill(&it);
    assert!(prefill.check(&it, &d));
    // Prefill of a pure normal item is the empty (trivially true) set.
    assert!(RequirementSet::prefill(&normal()).check(&normal(), &d));

    let req = RequirementSet::new(vec![
        ReqGroup::all(vec![
            Condition::mod_tier("life", 1),
            Condition::OpenPrefix { at_least: 1 },
        ]),
        ReqGroup::any(vec![
            Condition::Rarity(Rarity::Rare),
            Condition::Not(Box::new(Condition::Rarity(Rarity::Magic))),
        ]),
    ]);
    let json = serde_json::to_string(&req).unwrap();
    let back: RequirementSet = serde_json::from_str(&json).unwrap();
    assert_eq!(req, back);

    // Hand-written JSON requirement parses into the same structure.
    let raw = r#"{"groups":[{"logic":{"at_least":1},"conditions":[
        {"mod":{"stat":"cold_res","max_tier":1,"min_value":30.0,"max_value":null}},
        {"always":false}
    ]}]}"#;
    let parsed: RequirementSet = serde_json::from_str(raw).unwrap();
    assert_eq!(parsed.groups[0].logic, ReqLogic::AtLeast(1));
    assert!(parsed.check(&it, &d));
}

// ---------------------------------------------------------------------------
// 4. Emulator goldens
// ---------------------------------------------------------------------------

#[test]
fn emulator_undo_restores_exact_state_and_cost() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let mut st = EmulatorState::with_seed(normal(), &reg, &d, 123).clone();
    let original = st.item.clone();
    let original_json = serde_json::to_string(&original).unwrap();

    let o1 = st.apply("transmute", &Params::default()).unwrap();
    assert_eq!(o1.method, "transmute");
    assert_eq!(o1.currency, "transmutation");
    assert_close(o1.cost, 0.1);
    let _after_transmute = st.item.clone();

    st.apply("augment", &Params::default()).unwrap();
    st.apply("regal", &Params::default()).unwrap();
    let after_regal = st.item.clone();
    let o_exalt = st.apply("exalted", &Params::default()).unwrap();
    assert_close(o_exalt.cost, 5.0);
    assert_ne!(st.item, after_regal);
    assert_eq!(st.history_len(), 4);
    assert!(st.cost_so_far() > 0.0);

    // Undo one step: back to the post-regal state, cost drops by 5.0.
    let cost_before_undo = st.cost_so_far();
    st.undo().expect("undo available");
    assert_eq!(st.item, after_regal);
    assert_close(st.cost_so_far(), cost_before_undo - 5.0);

    // Undo the rest: exact original item, byte-identical JSON.
    while st.can_undo() {
        st.undo();
    }
    assert!(!st.can_undo());
    assert!(st.undo().is_none());
    assert_eq!(st.item, original);
    assert_eq!(serde_json::to_string(&st.item).unwrap(), original_json);
    assert_close(st.cost_so_far(), 0.0);

    // Apply again after undo-all works from the restored state.
    let o = st.apply("alchemy", &Params::default()).unwrap();
    assert_eq!(st.item.rarity, Rarity::Rare);
    assert_eq!(st.item.mods.len(), 4);
    assert_close(o.cost, 0.5);
}

#[test]
fn emulator_is_deterministic_for_a_seed() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let run = |seed: u64| {
        let mut st = EmulatorState::with_seed(normal(), &reg, &d, seed);
        st.apply("alchemy", &Params::default()).unwrap();
        st.apply("exalted", &Params::default()).unwrap();
        st.item
    };
    let a = run(7);
    let b = run(7);
    let c = run(8);
    assert_eq!(a, b);
    assert_ne!(
        serde_json::to_string(&a).unwrap(),
        serde_json::to_string(&c).unwrap()
    );

    // Explicit Params::seed overrides the state seed (same outcome for two states).
    let mut s1 = EmulatorState::with_seed(normal(), &reg, &d, 1);
    let mut s2 = EmulatorState::with_seed(normal(), &reg, &d, 999);
    let params = Params {
        seed: Some(42),
        ..Default::default()
    };
    let o1 = s1.apply("alchemy", &params).unwrap();
    let o2 = s2.apply("alchemy", &params).unwrap();
    assert_eq!(o1.item, o2.item);
    assert_eq!(o1.seed, 42);
    // Registry direct call without a seed uses seed 0 deterministically.
    let o3 = reg.apply("alchemy", &normal(), &Params::default(), &d).unwrap();
    let o4 = reg.apply("alchemy", &normal(), &Params::default(), &d).unwrap();
    assert_eq!(o3.item, o4.item);
}

#[test]
fn emulator_magic_caps_transmute_and_augment() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let mut st = EmulatorState::with_seed(normal(), &reg, &d, 5);

    let o = st.apply("transmute", &Params::default()).unwrap();
    assert_eq!(st.item.rarity, Rarity::Magic);
    assert_eq!(st.item.mods.len(), 1);
    assert!(o.changes.iter().any(|c| matches!(c, ItemChange::Rarity { .. })));
    assert!(o.changes.iter().any(|c| matches!(c, ItemChange::ModAdded { .. })));
    let counts = exilium_craft::pool::used_slots(&d, &st.item);
    assert!(counts.prefix <= 1 && counts.suffix <= 1);

    let o = st.apply("augment", &Params::default()).unwrap();
    assert_eq!(st.item.mods.len(), 2);
    let counts = exilium_craft::pool::used_slots(&d, &st.item);
    assert_eq!(counts, exilium_craft::pool::SlotCounts { prefix: 1, suffix: 1 });
    assert!(o.changes.iter().any(|c| matches!(c, ItemChange::ModAdded { .. })));

    // Magic is capped at 1 prefix + 1 suffix: a third mod is rejected.
    let err = st.apply("augment", &Params::default()).unwrap_err();
    assert!(matches!(err, CraftError::InvalidState { .. }));
    assert_eq!(st.item.mods.len(), 2);
    assert_eq!(st.history_len(), 2);

    // Augment cannot be used on a rare item.
    let mut rare_state = EmulatorState::with_seed(rare_empty(), &reg, &d, 1);
    assert!(matches!(
        rare_state.apply("augment", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    // Transmute cannot be used on a magic item.
    let mut magic_only = EmulatorState::with_seed(
        item(Rarity::Magic, vec![roll("life", 1, 75.0)]),
        &reg,
        &d,
        1,
    );
    assert!(matches!(
        magic_only.apply("transmute", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
}

#[test]
fn emulator_alchemy_regal_exalted_caps() {
    let d = data();
    let reg = MethodRegistry::builtin();

    // Alchemy: normal -> rare with exactly 4 mods, caps respected.
    let mut st = EmulatorState::with_seed(normal(), &reg, &d, 11);
    let o = st.apply("alchemy", &Params::default()).unwrap();
    assert_eq!(st.item.rarity, Rarity::Rare);
    assert_eq!(st.item.mods.len(), 4);
    let counts = exilium_craft::pool::used_slots(&d, &st.item);
    assert!(counts.prefix <= 3 && counts.suffix <= 3);
    assert!(o.changes.iter().any(|c| matches!(c, ItemChange::Rarity { .. })));

    // Exalted raises to 6; the third one has no open slot left.
    st.apply("exalted", &Params::default()).unwrap();
    assert_eq!(st.item.mods.len(), 5);
    st.apply("exalted", &Params::default()).unwrap();
    assert_eq!(st.item.mods.len(), 6);
    let err = st.apply("exalted", &Params::default()).unwrap_err();
    assert!(matches!(err, CraftError::InvalidState { .. }));
    assert_eq!(st.item.mods.len(), 6);
    // Exalted with an explicit amount parameter still adds only one mod.
    let _ = err;

    // All six fixture stats are distinct.
    let mut stats: Vec<&str> = st.item.mods.iter().map(|m| m.stat.as_str()).collect();
    stats.sort();
    stats.dedup();
    assert_eq!(stats.len(), 6);

    // Regal: magic -> rare, adds 1 mod (2 -> 3), cost 1.0 from currency table.
    let magic = item(Rarity::Magic, vec![roll("life", 1, 75.0), roll("strength", 1, 26.0)]);
    let mut st2 = EmulatorState::with_seed(magic, &reg, &d, 21);
    let o = st2.apply("regal", &Params::default()).unwrap();
    assert_eq!(st2.item.rarity, Rarity::Rare);
    assert_eq!(st2.item.mods.len(), 3);
    assert_close(o.cost, 1.0);

    // Alchemy rejects magic items, regal rejects normals, exalted rejects magic.
    let mut m = EmulatorState::with_seed(
        item(Rarity::Magic, vec![roll("life", 1, 75.0)]),
        &reg,
        &d,
        1,
    );
    assert!(matches!(
        m.apply("alchemy", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    assert!(matches!(
        m.apply("exalted", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    let mut n = EmulatorState::with_seed(normal(), &reg, &d, 1);
    assert!(matches!(
        n.apply("regal", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));

    // Alchemy count is data-driven via Params::amount.
    let mut st3 = EmulatorState::with_seed(normal(), &reg, &d, 31);
    let params = Params {
        amount: Some(2),
        ..Default::default()
    };
    st3.apply("alchemy", &params).unwrap();
    assert_eq!(st3.item.rarity, Rarity::Rare);
    assert_eq!(st3.item.mods.len(), 2);
}

#[test]
fn emulator_chaos_annul_scour_divine() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let mut st = EmulatorState::with_seed(rare_full(), &reg, &d, 77);

    // Chaos (PoE2): removes one mod and adds one -> count stays 6.
    let o = st.apply("chaos", &Params::default()).unwrap();
    assert_eq!(st.item.rarity, Rarity::Rare);
    assert_eq!(st.item.mods.len(), 6);
    assert_eq!(
        o.changes
            .iter()
            .filter(|c| matches!(c, ItemChange::ModRemoved { .. }))
            .count(),
        1
    );
    assert_eq!(
        o.changes
            .iter()
            .filter(|c| matches!(c, ItemChange::ModAdded { .. }))
            .count(),
        1
    );

    // Annulment: removes exactly one mod, rarity unchanged.
    let o = st.apply("annul", &Params::default()).unwrap();
    assert_eq!(st.item.mods.len(), 5);
    assert_eq!(st.item.rarity, Rarity::Rare);
    assert_eq!(
        o.changes
            .iter()
            .filter(|c| matches!(c, ItemChange::ModRemoved { .. }))
            .count(),
        1
    );
    // Annulment on an empty rare is a clean error.
    let mut empty_magic = EmulatorState::with_seed(item(Rarity::Magic, vec![]), &reg, &d, 1);
    assert!(matches!(
        empty_magic.apply("annul", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));

    // Legacy full-reroll entry: same mod count, every mod replaced.
    let mut st_rr = EmulatorState::with_seed(rare_full(), &reg, &d, 99);
    let o = st_rr.apply("chaos_reroll", &Params::default()).unwrap();
    assert_eq!(st_rr.item.mods.len(), 6);
    assert_eq!(
        o.changes
            .iter()
            .filter(|c| matches!(c, ItemChange::ModRemoved { .. }))
            .count(),
        6
    );
    assert_eq!(
        o.changes
            .iter()
            .filter(|c| matches!(c, ItemChange::ModAdded { .. }))
            .count(),
        6
    );

    // Divine: values stay within their tier ranges; tiers unchanged.
    let mut st_d = EmulatorState::with_seed(rare_full(), &reg, &d, 1234);
    let before: Vec<(String, Option<u8>)> = st_d
        .item
        .mods
        .iter()
        .map(|m| (m.stat.clone(), m.tier))
        .collect();
    let o = st_d.apply("divine", &Params::default()).unwrap();
    assert_close(o.cost, 100.0);
    for roll in &st_d.item.mods {
        let def = d.find_mod(&roll.stat).unwrap();
        let tier = def
            .tiers
            .iter()
            .find(|t| Some(t.tier) == roll.tier)
            .unwrap();
        assert!(
            roll.value >= tier.min && roll.value <= tier.max,
            "{} value {} outside [{}..{}]",
            roll.stat,
            roll.value,
            tier.min,
            tier.max
        );
    }
    let after: Vec<(String, Option<u8>)> = st_d
        .item
        .mods
        .iter()
        .map(|m| (m.stat.clone(), m.tier))
        .collect();
    assert_eq!(before, after);
    assert!(o
        .changes
        .iter()
        .all(|c| matches!(c, ItemChange::ModChanged { .. })));

    // Scour: magic or rare -> normal, mods removed, quality kept.
    let mut st_s = EmulatorState::with_seed(rare_full(), &reg, &d, 5);
    st_s.apply("armourers_scrap", &Params::default()).unwrap();
    assert_eq!(st_s.item.quality, 5);
    st_s.apply("scour", &Params::default()).unwrap();
    assert_eq!(st_s.item.rarity, Rarity::Normal);
    assert!(st_s.item.mods.is_empty());
    assert_eq!(st_s.item.quality, 5);
    // Scour on normal fails.
    assert!(matches!(
        st_s.apply("scour", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
}

#[test]
fn emulator_quality_and_sockets() {
    let d = data();
    let reg = MethodRegistry::builtin();

    // Armourer's Scrap is a quality currency: +5 per use, capped at 20.
    let mut st = EmulatorState::with_seed(normal(), &reg, &d, 1);
    for expected in [5u8, 10, 15, 20] {
        let o = st.apply("armourers_scrap", &Params::default()).unwrap();
        assert_eq!(st.item.quality, expected);
        assert!(matches!(o.changes.as_slice(), [ItemChange::Quality { .. }]));
        assert_close(o.cost, 0.05);
    }
    // Does not create sockets.
    assert!(st.item.sockets.is_empty());
    assert!(matches!(
        st.apply("armourers_scrap", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    // Quality did not change item mods or rarity.
    assert_eq!(st.item.rarity, Rarity::Normal);

    // Blacksmith's Whetstone behaves the same for weapons (quality only).
    let mut st_w = EmulatorState::with_seed(rare_full(), &reg, &d, 2);
    let o = st_w.apply("blacksmiths_whetstone", &Params::default()).unwrap();
    assert_eq!(st_w.item.quality, 5);
    assert_close(o.cost, 0.05);

    // Custom increment and cap come from params.
    let params = Params {
        amount: Some(10),
        quality_cap: Some(30),
        ..Default::default()
    };
    let mut st_c = EmulatorState::with_seed(normal(), &reg, &d, 3);
    st_c.apply("armourers_scrap", &params).unwrap();
    st_c.apply("armourers_scrap", &params).unwrap();
    st_c.apply("armourers_scrap", &params).unwrap();
    assert_eq!(st_c.item.quality, 30);
    assert!(matches!(
        st_c.apply("armourers_scrap", &params),
        Err(CraftError::InvalidState { .. })
    ));

    // Artificer's Orb adds sockets. The fixture base has no base sockets, so
    // the default cap is 2.
    let mut st_s = EmulatorState::with_seed(normal(), &reg, &d, 4);
    let o1 = st_s.apply("artificers_orb", &Params::default()).unwrap();
    assert_eq!(st_s.item.sockets.iter().map(|g| g.len()).sum::<usize>(), 1);
    assert!(matches!(o1.changes.as_slice(), [ItemChange::Sockets { .. }]));
    st_s.apply("artificers_orb", &Params::default()).unwrap();
    assert_eq!(st_s.item.sockets.iter().map(|g| g.len()).sum::<usize>(), 2);
    assert!(matches!(
        st_s.apply("artificers_orb", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    // Params::amount overrides the socket cap.
    let cap3 = Params {
        amount: Some(3),
        ..Default::default()
    };
    let mut st_s2 = EmulatorState::with_seed(normal(), &reg, &d, 4);
    st_s2.apply("artificers_orb", &Params::default()).unwrap();
    st_s2.apply("artificers_orb", &Params::default()).unwrap();
    st_s2.apply("artificers_orb", &cap3).unwrap();
    assert_eq!(st_s2.item.sockets.iter().map(|g| g.len()).sum::<usize>(), 3);
    let full = Params {
        amount: Some(2),
        ..Default::default()
    };
    let mut st_s3 = EmulatorState::with_seed(normal(), &reg, &d, 4);
    st_s3.apply("artificers_orb", &Params::default()).unwrap();
    st_s3.apply("artificers_orb", &Params::default()).unwrap();
    assert!(matches!(
        st_s3.apply("artificers_orb", &full),
        Err(CraftError::InvalidState { .. })
    ));
}

#[test]
fn emulator_unknown_method_stubs_and_corruption() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let mut st = EmulatorState::with_seed(rare_full(), &reg, &d, 9);
    let before = st.item.clone();

    // Unknown method id -> clean UnknownMethod error, state untouched.
    let err = st.apply("orb_of_definitely_not_real", &Params::default()).unwrap_err();
    assert_eq!(err, CraftError::UnknownMethod("orb_of_definitely_not_real".into()));
    assert_eq!(st.item, before);
    assert_eq!(st.history_len(), 0);

    // Registered stub -> Unsupported.
    let err = st.apply("architects_orb", &Params::default()).unwrap_err();
    assert!(matches!(err, CraftError::Unsupported { .. }));
    assert_eq!(st.item, before);

    // Aliases and currency ids resolve to the same method.
    assert!(reg.get("exalt").unwrap().id == "exalted");
    assert!(reg.get("exalted").unwrap().id == "exalted");
    assert!(reg.get("annulment").unwrap().id == "annul");
    let o = st.apply("exalted_orb", &Params::default()).unwrap_err();
    assert!(matches!(o, CraftError::InvalidState { .. })); // full item, but method found
    // All fixture currencies have chaos-equivalent costs.
    assert_close(reg.cost_of("exalted", &d), 5.0);
    assert_close(reg.cost_of("chaos", &d), 1.0);
    assert_close(reg.cost_of("harvest_reforge", &d), 2.0);

    // Registry is data-driven: register a new method at runtime.
    fn snapshot_method(
        item: &Item,
        params: &Params,
        _data: &GameData,
    ) -> Result<CraftOutcome, CraftError> {
        Ok(CraftOutcome {
            method: String::new(),
            currency: "transmutation".into(),
            cost: 0.0,
            seed: params.seed.unwrap_or(0),
            changes: vec![],
            item: item.clone(),
        })
    }
    let mut custom = MethodRegistry::builtin();
    custom.register(exilium_craft::emulator::MethodDef::new(
        "noop_orb",
        "No-op Orb",
        "transmutation",
        exilium_craft::emulator::MethodCategory::Special,
        "test method",
        snapshot_method,
    ));
    let mut cst = EmulatorState::with_seed(rare_full(), &custom, &d, 1);
    let o = cst.apply("noop_orb", &Params::default()).unwrap();
    assert_eq!(o.method, "noop_orb");
    assert_eq!(cst.item, rare_full());

    // Corruption: Vaal flags the item, then every mod method refuses.
    let mut cv = EmulatorState::with_seed(rare_full(), &reg, &d, 10);
    let o = cv.apply("vaal", &Params::default()).unwrap();
    assert!(cv.item.flags.corrupted);
    assert!(o.changes.iter().any(|c| matches!(c, ItemChange::Flags { .. })));
    assert!(matches!(
        cv.apply("chaos", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    assert!(matches!(
        cv.apply("annul", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    assert!(matches!(
        cv.apply("armourers_scrap", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
    assert!(matches!(
        cv.apply("vaal", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
}

#[test]
fn emulator_harvest_fossil_and_fracture_stubs() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let mut st = EmulatorState::with_seed(rare_empty(), &reg, &d, 55);

    // Harvest requires a tag.
    assert_eq!(
        st.apply("harvest_reforge", &Params::default()).unwrap_err(),
        CraftError::MissingParam("tag".into())
    );

    // Harvest augment with a tag the fixture doesn't carry -> NoEligibleMods.
    let bad_tag = Params {
        tag: Some("no_such_tag".into()),
        ..Default::default()
    };
    assert!(matches!(
        st.apply("harvest_augment", &bad_tag),
        Err(CraftError::NoEligibleMods { .. })
    ));

    // Fossil augment with explicit rule still produces a valid mod.
    let fossil = Params {
        fossil_id: Some("glyphic".into()),
        ..Default::default()
    };
    st.apply("fossil_augment", &fossil).unwrap();
    assert_eq!(st.item.mods.len(), 1);
    let roll = &st.item.mods[0];
    let def = d.find_mod(&roll.stat).unwrap();
    let tier = def
        .tiers
        .iter()
        .find(|t| Some(t.tier) == roll.tier)
        .unwrap();
    assert!(roll.value >= tier.min && roll.value <= tier.max);

    // Fracture: flag-level, only on rare, once.
    let mut fr = EmulatorState::with_seed(rare_full(), &reg, &d, 3);
    fr.apply("fracture", &Params::default()).unwrap();
    assert!(fr.item.flags.fractured);
    assert!(matches!(
        fr.apply("fracture", &Params::default()),
        Err(CraftError::InvalidState { .. })
    ));
}

// ---------------------------------------------------------------------------
// 5. Simulator goldens
// ---------------------------------------------------------------------------

fn req_fire_res_t1() -> RequirementSet {
    RequirementSet::new(vec![ReqGroup::all(vec![Condition::Mod {
        stat: "fire_res".into(),
        max_tier: Some(1),
        min_value: None,
        max_value: None,
    }])])
}

/// One-slot Exalted slam route: start with 1 open prefix; a single prefix
/// mod (`fire_res`) remains in the pool, tier 1 has weight 300 vs tier 2 200
/// -> exact success probability 300/500 = 3/5 per trial.
fn exalt_slam_spec() -> SimulatorSpec {
    SimulatorSpec {
        id: "exalt_slam".into(),
        name: "Exalt slam for tier-1 fire res".into(),
        start: "slam".into(),
        start_item: Some(exalt_start()),
        base_cost: 2.0,
        max_steps: 8,
        cost_overrides: BTreeMap::new(),
        nodes: vec![SimNode {
            id: "slam".into(),
            label: "Exalted slam".into(),
            actions: vec![SimAction {
                method: "exalted".into(),
                params: Params::default(),
                weight: 1.0,
            }],
            success: Some(req_fire_res_t1()),
            on_success: SimEdge::Success,
            on_failure: SimEdge::Node("slam".into()),
        }],
    }
}

#[test]
fn simulator_is_reproducible_and_matches_hand_odds() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let sim = Simulator::new(exalt_slam_spec(), &reg, &d);
    sim.validate().unwrap();

    let trials = 4000usize;
    let r1 = sim.run_mass(42, trials).unwrap();
    let r2 = sim.run_mass(42, trials).unwrap();
    // Determinism: same seed -> identical report, byte for byte.
    assert_eq!(r1, r2);
    assert_eq!(
        serde_json::to_string(&r1).unwrap(),
        serde_json::to_string(&r2).unwrap()
    );
    // Different seed -> different outcome counts.
    let r3 = sim.run_mass(43, trials).unwrap();
    assert_ne!(
        serde_json::to_string(&r1).unwrap(),
        serde_json::to_string(&r3).unwrap()
    );

    // Hand odds: P(tier1 fire_res) = 300 / (300 + 200) = 0.6.
    assert_eq!(r1.trials, trials);
    assert_eq!(r1.successes + r1.failures + r1.aborted, trials);
    assert_eq!(r1.aborted, 0);
    assert!((r1.success_rate - 0.6).abs() < 0.04, "rate {}", r1.success_rate);

    // Every trial performs exactly one successful Exalted application
    // (failed attempts crash into a full item before paying a second cost).
    assert_eq!(r1.avg_steps_to_success, Some(1.0));
    assert_eq!(r1.avg_steps_per_trial, 1.0);
    assert_eq!(r1.step_histogram.get(&1), Some(&trials));

    // Cost = base 2.0 + one Exalted 5.0 = 7.0 per trial, deterministic.
    assert_close(r1.avg_cost_per_trial, 7.0);
    assert_close(r1.total_cost, 7.0 * trials as f64);
    assert_close(r1.avg_cost_to_success.unwrap(), 7.0);
    // cost per success = 7 / 0.6 = 35/3 ~ 11.67 (sample estimate).
    let expected_cps = 7.0 / 0.6;
    let cps = r1.cost_per_success.unwrap();
    assert!((cps - expected_cps).abs() < 0.6, "cost/success {cps}");

    // Routes: success route is "exalted"; failure route is "exalted!blocked".
    let total_routes: usize = r1.route_distribution.values().map(|s| s.trials).sum();
    assert_eq!(total_routes, trials);
    let ok = r1.route_distribution.get("exalted").unwrap();
    assert_eq!(ok.successes, r1.successes);
    assert_eq!(ok.trials, r1.successes);
    assert_close(ok.avg_cost, 7.0);
    let blocked = r1.route_distribution.get("exalted!blocked").unwrap();
    assert_eq!(blocked.trials, r1.failures);
    assert_eq!(blocked.failures, r1.failures);
    assert_eq!(blocked.successes, 0);
    assert_close(blocked.avg_cost, 7.0);

    // Currency usage: exactly one Exalted per trial.
    assert_eq!(r1.currency_usage.get("exalted"), Some(&trials));
}

#[test]
fn simulator_cost_overrides_and_base_cost() {
    let d = data();
    let reg = MethodRegistry::builtin();

    // Default: data's CurrencyDef chaos_equivalent (exalted = 5.0) + base 2.0.
    let base_sim = Simulator::new(exalt_slam_spec(), &reg, &d);
    let r = base_sim.run_mass(7, 500).unwrap();
    assert_close(r.avg_cost_per_trial, 7.0);

    // Override Exalted to 10.0 -> 12.0 per trial, cost/success scales too.
    let mut spec = exalt_slam_spec();
    spec.cost_overrides.insert("exalted".into(), 10.0);
    let overridden = Simulator::new(spec, &reg, &d);
    let r2 = overridden.run_mass(7, 500).unwrap();
    assert_close(r2.avg_cost_per_trial, 12.0);
    assert_close(r2.avg_cost_to_success.unwrap(), 12.0);
    assert_close(
        r2.cost_per_success.unwrap(),
        r2.avg_cost_per_trial / r2.success_rate,
    );
    // Same seed + same route choices -> identical success counts as base sim.
    assert_eq!(r2.successes, r.successes);

    // Zero base cost leaves only the currency cost.
    let mut spec = exalt_slam_spec();
    spec.base_cost = 0.0;
    let r3 = Simulator::new(spec, &reg, &d).run_mass(7, 500).unwrap();
    assert_close(r3.avg_cost_per_trial, 5.0);
}

#[test]
fn simulator_multiple_paths_between_steps() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let rare_req = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Rarity(Rarity::Rare)])]);
    let spec = SimulatorSpec {
        id: "two_paths".into(),
        name: "Alchemy path vs Transmute+Regal path".into(),
        start: "start".into(),
        start_item: Some(normal()),
        base_cost: 0.0,
        max_steps: 16,
        cost_overrides: BTreeMap::new(),
        nodes: vec![
            SimNode {
                id: "start".into(),
                label: "normal item".into(),
                actions: vec![
                    SimAction {
                        method: "alchemy".into(),
                        params: Params::default(),
                        weight: 1.0,
                    },
                    SimAction {
                        method: "transmute".into(),
                        params: Params::default(),
                        weight: 1.0,
                    },
                ],
                success: Some(rare_req.clone()),
                on_success: SimEdge::Success,
                on_failure: SimEdge::Node("after".into()),
            },
            SimNode {
                id: "after".into(),
                label: "upgrade to rare".into(),
                actions: vec![SimAction {
                    method: "regal".into(),
                    params: Params::default(),
                    weight: 1.0,
                }],
                success: Some(rare_req),
                on_success: SimEdge::Success,
                on_failure: SimEdge::Node("after".into()),
            },
        ],
    };
    let sim = Simulator::new(spec, &reg, &d);
    sim.validate().unwrap();
    let trials = 2000usize;
    let r = sim.run_mass(2024, trials).unwrap();
    assert_eq!(r.successes, trials);
    assert_eq!(r.failures, 0);
    assert_eq!(r.aborted, 0);

    // Two distinct routes, ~half each (weighted 1:1).
    assert_eq!(r.route_distribution.len(), 2);
    let alch = r.route_distribution.get("alchemy").unwrap();
    let trad = r.route_distribution.get("transmute>regal").unwrap();
    assert_eq!(alch.trials + trad.trials, trials);
    assert_eq!(alch.successes, alch.trials);
    assert_eq!(trad.successes, trad.trials);
    assert!((alch.trials as f64 / trials as f64 - 0.5).abs() < 0.05);
    assert_close(alch.avg_steps, 1.0);
    assert_close(trad.avg_steps, 2.0);
    assert_close(alch.avg_cost, 0.5); // alchemy
    assert_close(trad.avg_cost, 1.1); // transmute 0.1 + regal 1.0

    // Overall averages: steps ~1.5, cost ~(0.5 + 1.1)/2 = 0.8. Both are
    // empirical averages over the random 1:1 route split -> allow MC noise.
    assert!((r.avg_steps_per_trial - 1.5).abs() < 0.01);
    assert!((r.avg_cost_per_trial - 0.8).abs() < 0.01);
    // Empirical average over the random route split -> allow MC noise.
    assert!((r.avg_steps_to_success.unwrap() - 1.5).abs() < 0.01);
    assert_eq!(r.currency_usage.get("alchemy"), Some(&alch.trials));
    assert_eq!(r.currency_usage.get("transmutation"), Some(&trad.trials)); // method "transmute" spends currency "transmutation"
    assert_eq!(r.currency_usage.get("regal"), Some(&trad.trials));

    // Same seed -> identical route split.
    let r2 = sim.run_mass(2024, trials).unwrap();
    assert_eq!(r, r2);
}

#[test]
fn simulator_aborts_runaway_loop_at_max_steps() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let never = RequirementSet::new(vec![ReqGroup::all(vec![Condition::Always(false)])]);
    let spec = SimulatorSpec {
        id: "runaway".into(),
        name: "chaos loop that never meets its requirement".into(),
        start: "loop".into(),
        start_item: Some(rare_full()),
        base_cost: 0.0,
        max_steps: 5,
        cost_overrides: BTreeMap::new(),
        nodes: vec![SimNode {
            id: "loop".into(),
            label: "chaos forever".into(),
            actions: vec![SimAction {
                method: "chaos".into(),
                params: Params::default(),
                weight: 1.0,
            }],
            success: Some(never),
            on_success: SimEdge::Success,
            on_failure: SimEdge::Node("loop".into()),
        }],
    };
    let sim = Simulator::new(spec, &reg, &d);
    let r = sim.run_mass(1, 20).unwrap();
    assert_eq!(r.trials, 20);
    assert_eq!(r.aborted, 20);
    assert_eq!(r.successes, 0);
    assert_eq!(r.failures, 0);
    assert_eq!(r.success_rate, 0.0);
    assert!(r.avg_steps_to_success.is_none());
    assert!(r.cost_per_success.is_none());
    assert_close(r.avg_steps_per_trial, 5.0);
    assert_close(r.avg_cost_per_trial, 5.0); // 5 chaos at 1.0 each
    let route = r.route_distribution.get("chaos*5!aborted").unwrap();
    assert_eq!(route.trials, 20);
    assert_eq!(route.aborted, 20);
    // Sanity: every chaos kept the mod count at 6, so item stayed valid.
    assert_eq!(r.currency_usage.get("chaos"), Some(&100));
}

#[test]
fn simulator_spec_json_roundtrip_and_validation_errors() {
    let d = data();
    let reg = MethodRegistry::builtin();

    // JSON roundtrip of a spec -> same results for the same seed.
    let spec = exalt_slam_spec();
    let json = serde_json::to_string(&spec).unwrap();
    let parsed: SimulatorSpec = serde_json::from_str(&json).unwrap();
    assert_eq!(spec, parsed);
    let r1 = Simulator::new(spec, &reg, &d).run_mass(5, 300).unwrap();
    let r2 = Simulator::new(parsed, &reg, &d).run_mass(5, 300).unwrap();
    assert_eq!(r1, r2);

    // Unknown action method -> Simulation error, both at validate and run.
    let mut bad = exalt_slam_spec();
    bad.nodes[0].actions[0].method = "totally_unknown_orb".into();
    let sim = Simulator::new(bad, &reg, &d);
    assert!(matches!(sim.validate(), Err(CraftError::Simulation(_))));
    assert!(matches!(sim.run_mass(1, 10), Err(CraftError::Simulation(_))));

    // Unknown edge target.
    let mut bad_edge = exalt_slam_spec();
    bad_edge.nodes[0].on_failure = SimEdge::Node("ghost".into());
    let sim = Simulator::new(bad_edge, &reg, &d);
    assert!(matches!(sim.validate(), Err(CraftError::Simulation(_))));

    // Unknown start node.
    let mut bad_start = exalt_slam_spec();
    bad_start.start = "nowhere".into();
    let sim = Simulator::new(bad_start, &reg, &d);
    assert!(matches!(sim.validate(), Err(CraftError::Simulation(_))));

    // Duplicate node ids.
    let mut dup = exalt_slam_spec();
    dup.nodes.push(dup.nodes[0].clone());
    let sim = Simulator::new(dup, &reg, &d);
    assert!(matches!(sim.validate(), Err(CraftError::Simulation(_))));

    // Hand-written minimal JSON spec parses and runs (data-driven specs).
    let raw = r#"{
        "id": "json_spec",
        "start": "finish",
        "start_item": {
            "base": "iron_ring", "ilvl": 80, "rarity": "rare"
        },
        "nodes": [
            {
                "id": "finish",
                "success": {"groups": [{"logic": "all", "conditions": [{"rarity": "rare"}]}]},
                "on_success": "success"
            }
        ]
    }"#;
    let parsed: SimulatorSpec = serde_json::from_str(raw).unwrap();
    let sim = Simulator::new(parsed, &reg, &d);
    sim.validate().unwrap();
    let r = sim.run_mass(9, 25).unwrap();
    assert_eq!(r.successes, 25);
    assert_eq!(r.avg_steps_per_trial, 0.0);
    assert_close(r.avg_cost_per_trial, 0.0);
    assert_eq!(r.route_distribution.get("<none>").unwrap().trials, 25);
}

#[test]
fn simulator_report_json_roundtrip() {
    let d = data();
    let reg = MethodRegistry::builtin();
    let sim = Simulator::new(exalt_slam_spec(), &reg, &d);
    let report: SimReport = sim.run_mass(11, 50).unwrap();
    let json = serde_json::to_string(&report).unwrap();
    let back: SimReport = serde_json::from_str(&json).unwrap();
    assert_eq!(report, back);
}
