//! Crafting calculator: requirement groups, exact mod-pool odds, and expected
//! attempts / currency cost for slam-style strategies.
//!
//! # Probability model
//!
//! - One "roll" picks a domain (prefix/suffix) among the sides with open slots
//!   (50/50 with [`DomainSelection::EqualSplit`], weight-proportional with
//!   [`DomainSelection::Weighted`]; forced when only one side can roll), then
//!   picks a tier entry weighted by tier weight.
//! - [`Calculator::slam_strategy`] runs an exact dynamic program over
//!   `(prefix slots filled, suffix slots filled, not yet hit)` under the
//!   *with-replacement* model: each roll's odds depend only on which sides
//!   still have room, not on which non-target mods were consumed earlier.
//! - Closed-form helpers ([`prob_at_least_one_in`],
//!   [`prob_at_least_one_without_replacement`], [`expected_attempts`],
//!   [`expected_cost`]) are exact and covered by hand-computed golden tests.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use exilium_data::{GameData, Item, ModDomain, Rarity};

use crate::pool::{open_slots, DomainSelection, ModPool, PoolEntry, PoolOptions, PoolRules};
use crate::CraftError;

// ---------------------------------------------------------------------------
// Requirements
// ---------------------------------------------------------------------------

/// How the conditions inside one [`ReqGroup`] combine.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReqLogic {
    /// Every condition must hold.
    All,
    /// At least one condition must hold.
    Any,
    /// At least `n` conditions must hold.
    AtLeast(usize),
}

/// A group of conditions (Craft of Exile "requirement group").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ReqGroup {
    pub logic: ReqLogic,
    #[serde(default)]
    pub conditions: Vec<Condition>,
}

impl ReqGroup {
    pub fn all(conditions: Vec<Condition>) -> Self {
        ReqGroup {
            logic: ReqLogic::All,
            conditions,
        }
    }
    pub fn any(conditions: Vec<Condition>) -> Self {
        ReqGroup {
            logic: ReqLogic::Any,
            conditions,
        }
    }
    pub fn at_least(n: usize, conditions: Vec<Condition>) -> Self {
        ReqGroup {
            logic: ReqLogic::AtLeast(n),
            conditions,
        }
    }

    pub fn check(&self, item: &Item, data: &GameData) -> bool {
        let satisfied = self
            .conditions
            .iter()
            .filter(|c| c.check(item, data))
            .count();
        match self.logic {
            ReqLogic::All => satisfied == self.conditions.len(),
            ReqLogic::Any => satisfied >= 1,
            ReqLogic::AtLeast(n) => satisfied >= n,
        }
    }
}

/// One requirement predicate over an item.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Condition {
    /// Item has a mod with this stat; `max_tier` is the *worst* acceptable tier
    /// (tier 1 is strongest, so `max_tier: 2` means tier 1 or 2).
    Mod {
        stat: String,
        #[serde(default)]
        max_tier: Option<u8>,
        #[serde(default)]
        min_value: Option<f64>,
        #[serde(default)]
        max_value: Option<f64>,
    },
    OpenPrefix { at_least: u8 },
    OpenSuffix { at_least: u8 },
    Rarity(Rarity),
    MinQuality(u8),
    ModCount {
        #[serde(default)]
        min: Option<usize>,
        #[serde(default)]
        max: Option<usize>,
    },
    Not(Box<Condition>),
    Group(ReqGroup),
    Always(bool),
}

impl Condition {
    pub fn mod_present(stat: &str) -> Self {
        Condition::Mod {
            stat: stat.to_string(),
            max_tier: None,
            min_value: None,
            max_value: None,
        }
    }

    pub fn mod_tier(stat: &str, max_tier: u8) -> Self {
        Condition::Mod {
            stat: stat.to_string(),
            max_tier: Some(max_tier),
            min_value: None,
            max_value: None,
        }
    }

    pub fn check(&self, item: &Item, data: &GameData) -> bool {
        match self {
            Condition::Mod {
                stat,
                max_tier,
                min_value,
                max_value,
            } => item.mods.iter().any(|m| {
                m.stat == *stat
                    && max_tier.map_or(true, |mt| m.tier.map_or(false, |t| t <= mt))
                    && min_value.map_or(true, |v| m.value >= v)
                    && max_value.map_or(true, |v| m.value <= v)
            }),
            Condition::OpenPrefix { at_least } => {
                open_slots(data, item).prefix >= *at_least
            }
            Condition::OpenSuffix { at_least } => {
                open_slots(data, item).suffix >= *at_least
            }
            Condition::Rarity(r) => item.rarity == *r,
            Condition::MinQuality(q) => item.quality >= *q,
            Condition::ModCount { min, max } => {
                let n = item.mods.len();
                min.map_or(true, |v| n >= v) && max.map_or(true, |v| n <= v)
            }
            Condition::Not(inner) => !inner.check(item, data),
            Condition::Group(g) => g.check(item, data),
            Condition::Always(v) => *v,
        }
    }
}

/// A set of requirement groups. All groups must be satisfied (top-level AND),
/// which together with [`ReqLogic::Any`] and [`Condition::Not`] expresses
/// arbitrary and/or/not trees.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct RequirementSet {
    #[serde(default)]
    pub groups: Vec<ReqGroup>,
}

impl RequirementSet {
    pub fn new(groups: Vec<ReqGroup>) -> Self {
        RequirementSet { groups }
    }

    /// Empty set is trivially satisfied.
    pub fn check(&self, item: &Item, data: &GameData) -> bool {
        self.groups.iter().all(|g| g.check(item, data))
    }

    /// Build a requirement mirroring an item's current mods (the UI "prefill"
    /// used when the crafting tab opens on a hovered item).
    pub fn prefill(item: &Item) -> Self {
        let conditions: Vec<Condition> = item
            .mods
            .iter()
            .map(|m| Condition::Mod {
                stat: m.stat.clone(),
                max_tier: m.tier,
                min_value: Some(m.value.floor()),
                max_value: None,
            })
            .collect();
        if conditions.is_empty() {
            Self::default()
        } else {
            Self::new(vec![ReqGroup::all(conditions)])
        }
    }
}

// ---------------------------------------------------------------------------
// Targets
// ---------------------------------------------------------------------------

/// A per-mod target used by slam odds. `None` fields match anything.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ModTarget {
    pub stat: Option<String>,
    /// Worst acceptable tier (tier <= `max_tier`).
    pub max_tier: Option<u8>,
    pub min_value: Option<f64>,
    pub max_value: Option<f64>,
    pub required_tag: Option<String>,
}

impl ModTarget {
    pub fn any() -> Self {
        Self::default()
    }

    pub fn stat(stat: &str) -> Self {
        ModTarget {
            stat: Some(stat.to_string()),
            ..Self::default()
        }
    }

    pub fn with_max_tier(mut self, max_tier: u8) -> Self {
        self.max_tier = Some(max_tier);
        self
    }

    pub fn matches(&self, e: &PoolEntry) -> bool {
        self.stat
            .as_ref()
            .map_or(true, |s| e.stat == *s)
            && self.max_tier.map_or(true, |t| e.tier <= t)
            && self.min_value.map_or(true, |v| e.max >= v)
            && self.max_value.map_or(true, |v| e.min <= v)
            && self
                .required_tag
                .as_ref()
                .map_or(true, |t| e.tags.iter().any(|x| x == t))
    }
}

// ---------------------------------------------------------------------------
// Closed-form helpers
// ---------------------------------------------------------------------------

/// Probability at least one of `n` independent attempts hits, each with
/// probability `p`: `1 - (1 - p)^n`.
pub fn prob_at_least_one_in(n: u32, p: f64) -> f64 {
    if n == 0 {
        return 0.0;
    }
    let p = p.clamp(0.0, 1.0);
    1.0 - (1.0 - p).powi(n as i32)
}

/// Probability at least one target is drawn when `draws` distinct mods are
/// taken from a pool of `pool_size` containing `target_count` targets:
/// `1 - C(pool_size - target_count, draws) / C(pool_size, draws)`.
pub fn prob_at_least_one_without_replacement(
    pool_size: usize,
    target_count: usize,
    draws: usize,
) -> f64 {
    if draws == 0 || target_count == 0 || pool_size == 0 {
        return 0.0;
    }
    if target_count >= pool_size {
        return 1.0;
    }
    let draws = draws.min(pool_size);
    // P(no target) = prod_{i=0..draws} (pool - targets - i) / (pool - i)
    let non_targets = pool_size - target_count;
    let mut no_hit = 1.0f64;
    for i in 0..draws {
        if i >= non_targets {
            return 1.0;
        }
        no_hit *= (non_targets - i) as f64 / (pool_size - i) as f64;
    }
    (1.0 - no_hit).clamp(0.0, 1.0)
}

/// Expected number of independent attempts until first success: `1 / p`.
/// `None` when `p <= 0`.
pub fn expected_attempts(p: f64) -> Option<f64> {
    if p > 0.0 {
        Some(1.0 / p)
    } else {
        None
    }
}

/// Expected currency spent until success when each attempt costs
/// `cost_per_attempt`: `cost / p`.
pub fn expected_cost(p: f64, cost_per_attempt: f64) -> Option<f64> {
    expected_attempts(p).map(|n| n * cost_per_attempt)
}

// ---------------------------------------------------------------------------
// Slam strategy odds
// ---------------------------------------------------------------------------

/// Exact outcome of a repeated "slam" strategy (e.g. Exalted Orb slams on a
/// rare item): keep slamming until the target appears or no slots remain.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SlamStrategyOdds {
    /// Slams allowed (clamped to available slots when computing).
    pub max_slams: u32,
    /// Chance a slam hits a target *given* the roll goes to prefix.
    pub p_prefix: f64,
    /// Chance a slam hits a target *given* the roll goes to suffix.
    pub p_suffix: f64,
    /// `success_by_step[n]` = P(hit within at most n slams); index 0 is 0.
    pub success_by_step: Vec<f64>,
    /// P(hit before slots are exhausted / slam budget runs out).
    pub success_eventually: f64,
    /// Expected number of slams actually spent (stops on success or when the
    /// item has no open slots left).
    pub expected_slams: f64,
    /// `expected_slams * cost_per_slam`.
    pub expected_cost: f64,
    /// Expected number of slams conditional on eventually succeeding.
    pub expected_slams_on_success: Option<f64>,
}

impl SlamStrategyOdds {
    /// P(hit within `n` slams), saturating at the computed horizon.
    pub fn success_within(&self, n: u32) -> f64 {
        let idx = (n as usize).min(self.success_by_step.len() - 1);
        self.success_by_step[idx]
    }
}

// ---------------------------------------------------------------------------
// Calculator
// ---------------------------------------------------------------------------

/// Odds and pool resolver bound to a [`GameData`] dataset.
#[derive(Debug, Clone)]
pub struct Calculator<'a> {
    pub data: &'a GameData,
    pub rules: PoolRules,
}

impl<'a> Calculator<'a> {
    pub fn new(data: &'a GameData) -> Self {
        Calculator {
            data,
            rules: PoolRules::default(),
        }
    }

    pub fn with_rules(data: &'a GameData, rules: PoolRules) -> Self {
        Calculator { data, rules }
    }

    /// Resolve the mod pool for an item with the given options.
    pub fn pool_for(&self, item: &Item, opts: &PoolOptions) -> ModPool {
        ModPool::for_item(self.data, item, opts, &self.rules)
    }

    /// Chance a single slam adds a mod matching any of `targets`.
    pub fn slam_chance(
        &self,
        item: &Item,
        targets: &[ModTarget],
        opts: &PoolOptions,
    ) -> Result<f64, CraftError> {
        let open = open_slots(self.data, item);
        if open.total() == 0 {
            return Err(CraftError::InvalidState {
                method: "slam".into(),
                reason: "item has no open prefix or suffix slot".into(),
            });
        }
        if targets.is_empty() {
            return Ok(0.0);
        }
        let pool = self.pool_for(item, opts);
        Ok(pool.chance_matching(|e| targets.iter().any(|t| t.matches(e))))
    }

    /// Chance a single roll lands on `stat` at tier `max_tier` or better.
    pub fn chance_stat_tier(
        &self,
        item: &Item,
        stat: &str,
        max_tier: u8,
        opts: &PoolOptions,
    ) -> f64 {
        self.pool_for(item, opts).chance_stat_tier(stat, max_tier)
    }

    /// Conditional tier distribution for a stat (`tier, P(tier | stat)`).
    pub fn tier_distribution(
        &self,
        item: &Item,
        stat: &str,
        opts: &PoolOptions,
    ) -> Result<Vec<(u8, f64)>, CraftError> {
        let dist = self.pool_for(item, opts).tier_distribution(stat);
        if dist.is_empty() {
            return Err(CraftError::NoEligibleMods {
                method: "tier_distribution".into(),
                reason: format!("stat '{stat}' has no eligible tiers"),
            });
        }
        Ok(dist)
    }

    /// Conditional chance to roll `stat` at tier `max_tier` or better.
    pub fn tier_odds(
        &self,
        item: &Item,
        stat: &str,
        max_tier: u8,
        opts: &PoolOptions,
    ) -> Result<f64, CraftError> {
        self.pool_for(item, opts)
            .tier_odds(stat, max_tier)
            .ok_or_else(|| CraftError::NoEligibleMods {
                method: "tier_odds".into(),
                reason: format!("stat '{stat}' has no eligible tiers"),
            })
    }

    /// Exact odds for a repeated slam strategy using a dynamic program over
    /// filled prefix/suffix slots (see module docs for the model).
    pub fn slam_strategy(
        &self,
        item: &Item,
        targets: &[ModTarget],
        max_slams: u32,
        cost_per_slam: f64,
        opts: &PoolOptions,
    ) -> Result<SlamStrategyOdds, CraftError> {
        let open = open_slots(self.data, item);
        if open.total() == 0 {
            return Err(CraftError::InvalidState {
                method: "slam".into(),
                reason: "item has no open prefix or suffix slot".into(),
            });
        }
        let pool = self.pool_for(item, opts);
        self.slam_strategy_with_pool(&pool, targets, max_slams, cost_per_slam)
    }

    /// DP over a pre-resolved pool (slots open encoded in `pool`).
    pub fn slam_strategy_with_pool(
        &self,
        pool: &ModPool,
        targets: &[ModTarget],
        max_slams: u32,
        cost_per_slam: f64,
    ) -> Result<SlamStrategyOdds, CraftError> {
        let wp = pool.total_weight(ModDomain::Prefix);
        let ws = pool.total_weight(ModDomain::Suffix);
        let tw_p: f64 = pool
            .entries
            .iter()
            .filter(|e| e.domain == ModDomain::Prefix && targets.iter().any(|t| t.matches(e)))
            .map(|e| e.weight)
            .sum();
        let tw_s: f64 = pool
            .entries
            .iter()
            .filter(|e| e.domain == ModDomain::Suffix && targets.iter().any(|t| t.matches(e)))
            .map(|e| e.weight)
            .sum();
        let h_p = if wp > 0.0 { tw_p / wp } else { 0.0 };
        let h_s = if ws > 0.0 { tw_s / ws } else { 0.0 };

        let open_p = pool.open_prefix;
        let open_s = pool.open_suffix;
        let horizon = max_slams.min(open_p as u32 + open_s as u32);

        let mut dist: BTreeMap<(u8, u8), f64> = BTreeMap::new();
        dist.insert((0, 0), 1.0);
        let mut first_hits: Vec<f64> = Vec::new();
        let mut success_by_step: Vec<f64> = vec![0.0];
        let mut cumulative_success = 0.0;
        let mut expected_slams = 0.0;

        for _ in 0..horizon {
            let mut next: BTreeMap<(u8, u8), f64> = BTreeMap::new();
            let mut hit_mass = 0.0;
            let mut active_mass = 0.0;
            for (&(pf, sf), &mass) in &dist {
                let p_ok = pf < open_p && wp > 0.0;
                let s_ok = sf < open_s && ws > 0.0;
                if !p_ok && !s_ok {
                    continue;
                }
                active_mass += mass;
                let (qp, qs) = match (p_ok, s_ok) {
                    (true, true) => match pool.rules.domain_selection {
                        DomainSelection::EqualSplit => (0.5, 0.5),
                        DomainSelection::Weighted => (wp / (wp + ws), ws / (wp + ws)),
                    },
                    (true, false) => (1.0, 0.0),
                    (false, true) => (0.0, 1.0),
                    _ => (0.0, 0.0),
                };
                hit_mass += mass * (qp * h_p + qs * h_s);
                let miss_p = mass * qp * (1.0 - h_p);
                if miss_p > 0.0 {
                    *next.entry((pf + 1, sf)).or_insert(0.0) += miss_p;
                }
                let miss_s = mass * qs * (1.0 - h_s);
                if miss_s > 0.0 {
                    *next.entry((pf, sf + 1)).or_insert(0.0) += miss_s;
                }
            }
            expected_slams += active_mass;
            cumulative_success += hit_mass;
            first_hits.push(hit_mass);
            success_by_step.push(cumulative_success);
            dist = next;
        }

        let weighted_first_hits: f64 = first_hits
            .iter()
            .enumerate()
            .map(|(i, p)| (i as f64 + 1.0) * p)
            .sum();
        let expected_slams_on_success = if cumulative_success > 0.0 {
            Some(weighted_first_hits / cumulative_success)
        } else {
            None
        };

        Ok(SlamStrategyOdds {
            max_slams,
            p_prefix: h_p,
            p_suffix: h_s,
            success_by_step,
            success_eventually: cumulative_success.clamp(0.0, 1.0),
            expected_slams,
            expected_cost: expected_slams * cost_per_slam,
            expected_slams_on_success,
        })
    }
}
