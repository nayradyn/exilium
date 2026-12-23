//! Mod-pool resolution: which modifiers can roll on an item, with what weight.
//!
//! The pool is built from the shared [`GameData`] tables and respects:
//! - rarity slot caps (magic 1/1, rare 3/3),
//! - existing mods on the item (a stat cannot appear twice),
//! - tier weights and per-tier item-level gates (`tier<N>_ilvl:<n>` tags),
//! - mod-level item-level gates (`ilvl:<n>` tag),
//! - base gating via tags (`base:<tag>` requires, `!<tag>` excludes),
//! - optional harvest-style tag restriction and fossil weight rules.
//!
//! Domain selection (`prefix` vs `suffix`) when both sides have room mirrors
//! PoE/Craft of Exile: 50/50 by default, or weight-proportional with
//! [`DomainSelection::Weighted`].

use serde::{Deserialize, Serialize};
use exilium_data::{GameData, Item, ModDomain, Rarity};

use crate::rng::Pcg32;

pub const RARE_PREFIX_CAP: u8 = 3;
pub const RARE_SUFFIX_CAP: u8 = 3;
pub const MAGIC_PREFIX_CAP: u8 = 1;
pub const MAGIC_SUFFIX_CAP: u8 = 1;

/// Maximum number of prefixes / suffixes for a rarity.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotCaps {
    pub prefix: u8,
    pub suffix: u8,
}

pub fn slot_caps(rarity: Rarity) -> SlotCaps {
    match rarity {
        Rarity::Magic => SlotCaps {
            prefix: MAGIC_PREFIX_CAP,
            suffix: MAGIC_SUFFIX_CAP,
        },
        Rarity::Rare => SlotCaps {
            prefix: RARE_PREFIX_CAP,
            suffix: RARE_SUFFIX_CAP,
        },
        _ => SlotCaps {
            prefix: 0,
            suffix: 0,
        },
    }
}

/// Number of occupied prefix / suffix slots.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SlotCounts {
    pub prefix: u8,
    pub suffix: u8,
}

impl SlotCounts {
    pub fn total(&self) -> u8 {
        self.prefix.saturating_add(self.suffix)
    }
}

/// Domain of a stat id, if the stat is a known mod in `data`.
pub fn mod_domain(data: &GameData, stat: &str) -> Option<ModDomain> {
    data.find_mod(stat).map(|m| m.domain)
}

/// Count occupied slots. Unknown stats (not in `data`) are conservatively
/// counted as suffixes so capacity checks never overflow.
pub fn used_slots(data: &GameData, item: &Item) -> SlotCounts {
    let mut counts = SlotCounts::default();
    for roll in &item.mods {
        match mod_domain(data, &roll.stat) {
            Some(ModDomain::Prefix) => counts.prefix = counts.prefix.saturating_add(1),
            _ => counts.suffix = counts.suffix.saturating_add(1),
        }
    }
    counts
}

/// Free prefix / suffix slots for the item's current rarity and mods.
pub fn open_slots(data: &GameData, item: &Item) -> SlotCounts {
    let caps = slot_caps(item.rarity);
    let used = used_slots(data, item);
    SlotCounts {
        prefix: caps.prefix.saturating_sub(used.prefix),
        suffix: caps.suffix.saturating_sub(used.suffix),
    }
}

/// How the game picks prefix vs suffix when both sides have open slots.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DomainSelection {
    /// 50/50, matching PoE / Craft of Exile behavior.
    EqualSplit,
    /// Probability proportional to each side's total remaining weight.
    Weighted,
}

impl Default for DomainSelection {
    fn default() -> Self {
        DomainSelection::EqualSplit
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoolRules {
    pub domain_selection: DomainSelection,
}

/// A fossil weight rule: multiply (or suppress) mods matching a tag or stat.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FossilRule {
    #[serde(default)]
    pub tag: Option<String>,
    #[serde(default)]
    pub stat: Option<String>,
    #[serde(default = "default_multiplier")]
    pub multiplier: f64,
    #[serde(default)]
    pub suppress: bool,
}

fn default_multiplier() -> f64 {
    1.0
}

impl FossilRule {
    pub fn tag(tag: &str, multiplier: f64) -> Self {
        FossilRule {
            tag: Some(tag.to_string()),
            stat: None,
            multiplier,
            suppress: false,
        }
    }

    pub fn suppress_tag(tag: &str) -> Self {
        FossilRule {
            tag: Some(tag.to_string()),
            stat: None,
            multiplier: 0.0,
            suppress: true,
        }
    }

    fn applies_to(&self, stat: &str, tags: &[String]) -> bool {
        match (&self.tag, &self.stat) {
            (Some(t), _) => tags.iter().any(|x| x == t),
            (None, Some(s)) => s == stat,
            (None, None) => true,
        }
    }
}

/// Options that reshape the pool for a specific roll (harvest tags, fossils,
/// forced stat targeting used by calculator / emulator params).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PoolOptions {
    /// Only mods carrying this tag are eligible (harvest reforge/augment).
    pub required_tag: Option<String>,
    /// Mods carrying any of these tags are dropped.
    pub excluded_tags: Vec<String>,
    /// Fossil weight rules applied on top of tier weights.
    pub fossils: Vec<FossilRule>,
    /// Only this stat id is eligible (targeted roll in emulator params).
    pub forced_stat: Option<String>,
    /// Only tiers with `tier <= max_tier` are eligible.
    pub max_tier: Option<u8>,
    /// Do not exclude stats already present on the item (used for tier odds).
    pub ignore_existing: bool,
    /// Ignore all item-level gates (pool math on a nominal item level).
    pub ignore_ilvl: bool,
}

/// One flatten row of the pool: a single tier of a single mod.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PoolEntry {
    pub stat: String,
    pub domain: ModDomain,
    pub tier: u8,
    pub min: f64,
    pub max: f64,
    pub weight: f64,
    #[serde(default)]
    pub tags: Vec<String>,
}

/// Resolved mod pool for one item state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ModPool {
    pub entries: Vec<PoolEntry>,
    pub open_prefix: u8,
    pub open_suffix: u8,
    pub rules: PoolRules,
}

fn tag_u16(tags: &[String], key: &str) -> Option<u16> {
    tags.iter().find_map(|t| {
        let (k, v) = t.split_once(':')?;
        if k == key {
            v.parse::<u16>().ok()
        } else {
            None
        }
    })
}

fn base_tags(data: &GameData, base_id: &str) -> (bool, Vec<String>) {
    match data.find_base(base_id) {
        Some(base) => {
            let mut tags = vec![base.category.clone()];
            tags.extend(base.attributes.iter().map(|(k, _)| k.clone()));
            tags.extend(base.special.iter().cloned());
            (true, tags)
        }
        None => (false, Vec::new()),
    }
}

impl ModPool {
    /// Build the pool of modifiers that can currently roll on `item`.
    pub fn for_item(data: &GameData, item: &Item, opts: &PoolOptions, rules: &PoolRules) -> Self {
        let mut entries = Vec::new();
        let (base_known, base_tags) = base_tags(data, &item.base);
        let existing: Vec<&str> = if opts.ignore_existing {
            Vec::new()
        } else {
            item.mods.iter().map(|m| m.stat.as_str()).collect()
        };

        for m in &data.mods {
            if m.domain == ModDomain::Meta {
                continue;
            }
            if existing.iter().any(|s| *s == m.stat.as_str()) {
                continue;
            }
            if let Some(req) = &opts.required_tag {
                if !m.tags.iter().any(|t| t == req) {
                    continue;
                }
            }
            if opts
                .excluded_tags
                .iter()
                .any(|ex| m.tags.iter().any(|t| t == ex))
            {
                continue;
            }
            if let Some(forced) = &opts.forced_stat {
                if forced != &m.stat {
                    continue;
                }
            }

            // Base gating tags: "base:<tag>" requires, "!" / "!base:<tag>" excludes.
            let mut blocked = false;
            let mut base_ok = true;
            for tag in &m.tags {
                if let Some(t) = tag.strip_prefix("base:") {
                    if !base_known || !base_tags.iter().any(|b| b == t) {
                        base_ok = false;
                    }
                } else if let Some(t) = tag.strip_prefix("!base:") {
                    if base_tags.iter().any(|b| b == t) {
                        blocked = true;
                    }
                } else if let Some(t) = tag.strip_prefix('!') {
                    if base_tags.iter().any(|b| b == t) {
                        blocked = true;
                    }
                }
            }
            if blocked || !base_ok {
                continue;
            }
            if !opts.ignore_ilvl {
                if let Some(req) = tag_u16(&m.tags, "ilvl") {
                    if item.ilvl < req {
                        continue;
                    }
                }
            }

            for tier in &m.tiers {
                if let Some(mt) = opts.max_tier {
                    if tier.tier > mt {
                        continue;
                    }
                }
                if !opts.ignore_ilvl {
                    let key = format!("tier{}_ilvl", tier.tier);
                    if let Some(req) = tag_u16(&m.tags, &key) {
                        if item.ilvl < req {
                            continue;
                        }
                    }
                }
                if !(tier.weight > 0.0) || !tier.weight.is_finite() {
                    continue;
                }
                let mut weight = tier.weight;
                for rule in &opts.fossils {
                    if rule.applies_to(&m.stat, &m.tags) {
                        if rule.suppress {
                            weight = 0.0;
                        } else {
                            weight *= rule.multiplier;
                        }
                    }
                }
                if !(weight > 0.0) || !weight.is_finite() {
                    continue;
                }
                entries.push(PoolEntry {
                    stat: m.stat.clone(),
                    domain: m.domain,
                    tier: tier.tier,
                    min: tier.min,
                    max: tier.max,
                    weight,
                    tags: m.tags.clone(),
                });
            }
        }

        let open = open_slots(data, item);
        ModPool {
            entries,
            open_prefix: open.prefix,
            open_suffix: open.suffix,
            rules: rules.clone(),
        }
    }

    pub fn total_weight(&self, domain: ModDomain) -> f64 {
        self.entries
            .iter()
            .filter(|e| e.domain == domain)
            .map(|e| e.weight)
            .sum()
    }

    pub fn total_weight_all(&self) -> f64 {
        self.entries.iter().map(|e| e.weight).sum()
    }

    pub fn available_prefix(&self) -> bool {
        self.open_prefix > 0 && self.total_weight(ModDomain::Prefix) > 0.0
    }

    pub fn available_suffix(&self) -> bool {
        self.open_suffix > 0 && self.total_weight(ModDomain::Suffix) > 0.0
    }

    /// Probability that the next roll targets prefix vs suffix: `(p, s)`.
    pub fn domain_odds(&self) -> (f64, f64) {
        match (self.available_prefix(), self.available_suffix()) {
            (true, true) => match self.rules.domain_selection {
                DomainSelection::EqualSplit => (0.5, 0.5),
                DomainSelection::Weighted => {
                    let wp = self.total_weight(ModDomain::Prefix);
                    let ws = self.total_weight(ModDomain::Suffix);
                    (wp / (wp + ws), ws / (wp + ws))
                }
            },
            (true, false) => (1.0, 0.0),
            (false, true) => (0.0, 1.0),
            (false, false) => (0.0, 0.0),
        }
    }

    /// Full probability distribution over pool entries for the next roll.
    pub fn distribution(&self) -> Vec<(PoolEntry, f64)> {
        let (p_pre, p_suf) = self.domain_odds();
        let tp = self.total_weight(ModDomain::Prefix);
        let ts = self.total_weight(ModDomain::Suffix);
        let mut out = Vec::with_capacity(self.entries.len());
        for e in &self.entries {
            let p = match e.domain {
                ModDomain::Prefix if tp > 0.0 => p_pre * e.weight / tp,
                ModDomain::Suffix if ts > 0.0 => p_suf * e.weight / ts,
                _ => 0.0,
            };
            if p > 0.0 {
                out.push((e.clone(), p));
            }
        }
        out
    }

    /// Probability that the next roll produces an entry satisfying `pred`.
    pub fn chance_matching(&self, pred: impl Fn(&PoolEntry) -> bool) -> f64 {
        let (p_pre, p_suf) = self.domain_odds();
        let tp = self.total_weight(ModDomain::Prefix);
        let ts = self.total_weight(ModDomain::Suffix);
        let mut p = 0.0;
        if tp > 0.0 {
            let w: f64 = self
                .entries
                .iter()
                .filter(|e| e.domain == ModDomain::Prefix && pred(e))
                .map(|e| e.weight)
                .sum();
            p += p_pre * w / tp;
        }
        if ts > 0.0 {
            let w: f64 = self
                .entries
                .iter()
                .filter(|e| e.domain == ModDomain::Suffix && pred(e))
                .map(|e| e.weight)
                .sum();
            p += p_suf * w / ts;
        }
        p
    }

    /// Chance to roll `stat` at tier `max_tier` or better in one roll.
    pub fn chance_stat_tier(&self, stat: &str, max_tier: u8) -> f64 {
        self.chance_matching(|e| e.stat == stat && e.tier <= max_tier)
    }

    /// Chance to roll `stat` at any tier in one roll.
    pub fn chance_stat(&self, stat: &str) -> f64 {
        self.chance_matching(|e| e.stat == stat)
    }

    /// Conditional tier distribution for one stat: `(tier, probability | stat rolled)`.
    pub fn tier_distribution(&self, stat: &str) -> Vec<(u8, f64)> {
        let mut totals: std::collections::BTreeMap<u8, f64> = std::collections::BTreeMap::new();
        let mut total = 0.0;
        for e in self.entries.iter().filter(|e| e.stat == stat) {
            *totals.entry(e.tier).or_insert(0.0) += e.weight;
            total += e.weight;
        }
        if total <= 0.0 {
            return Vec::new();
        }
        totals
            .into_iter()
            .map(|(tier, w)| (tier, w / total))
            .collect()
    }

    /// Chance of rolling `stat` at tier `max_tier` or better, conditional on
    /// that stat being rolled at all.
    pub fn tier_odds(&self, stat: &str, max_tier: u8) -> Option<f64> {
        let mut total = 0.0;
        let mut hit = 0.0;
        for e in self.entries.iter().filter(|e| e.stat == stat) {
            total += e.weight;
            if e.tier <= max_tier {
                hit += e.weight;
            }
        }
        if total <= 0.0 {
            None
        } else {
            Some(hit / total)
        }
    }

    /// Sample one entry from the pool following weights and domain odds.
    pub fn sample(&self, rng: &mut Pcg32) -> Option<PoolEntry> {
        if self.entries.is_empty() {
            return None;
        }
        let (p_pre, p_suf) = self.domain_odds();
        let domain = if p_pre <= 0.0 && p_suf <= 0.0 {
            return None;
        } else if p_pre > 0.0 && p_suf > 0.0 {
            if rng.chance(p_pre) {
                ModDomain::Prefix
            } else {
                ModDomain::Suffix
            }
        } else if p_pre > 0.0 {
            ModDomain::Prefix
        } else {
            ModDomain::Suffix
        };
        let candidates: Vec<&PoolEntry> = self
            .entries
            .iter()
            .filter(|e| e.domain == domain)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let weights: Vec<f64> = candidates.iter().map(|e| e.weight).collect();
        let idx = rng.weighted_index(&weights)?;
        Some(candidates[idx].clone())
    }

    /// Build the [`PoolEntry`] view of an existing roll (for matching / display).
    pub fn entry_for_roll(&self, roll: &exilium_data::ModRoll) -> Option<&PoolEntry> {
        self.entries
            .iter()
            .find(|e| e.stat == roll.stat && Some(e.tier) == roll.tier)
    }
}
