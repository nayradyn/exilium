//! Pseudo-stat folding, mirroring Exiled Exchange 2's pseudo-stats layer.
//!
//! Related modifiers (e.g. fire/cold/lightning resistance) are folded into a
//! single "total" stat filter before serialization. A fold replaces the
//! contributing filters with one pseudo-stat filter whose bounds are the
//! weighted sum of the contributors' bounds, so e.g. +25% fire, +20% cold,
//! +10% lightning become `total_elemental_res >= 55`.
//!
//! The fold only fires when enough contributors are present (`min_matches`)
//! and, for rules with a `required` base stat, when that stat is present too.
//! Multi-element mods carry a weight: "+3% to all Elemental Resistances"
//! contributes 3 points to the elemental total (mirroring EE2).

use exilium_data::StatFilter;

use crate::stats;

/// One contributing stat and its weight inside a pseudo total.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PseudoContributor {
    /// Canonical stat key (see [`stats::STAT_TABLE`]).
    pub stat: &'static str,
    /// How many points of the pseudo stat one point of this stat counts as.
    pub weight: f64,
}

/// A folding rule: contributors -> one pseudo stat.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PseudoRule {
    /// Canonical pseudo key (folds to its trade id via the stat catalog).
    pub pseudo: &'static str,
    /// Base stat that must be present for the fold to fire (if any).
    pub required: Option<&'static str>,
    /// How many contributor filters must be present to fold.
    pub min_matches: usize,
    pub contributors: &'static [PseudoContributor],
}

/// Elemental resistance contributors (multi-element mods count per element).
const ELEMENTAL: &[PseudoContributor] = &[
    PseudoContributor { stat: "fire_res", weight: 1.0 },
    PseudoContributor { stat: "cold_res", weight: 1.0 },
    PseudoContributor { stat: "lightning_res", weight: 1.0 },
    PseudoContributor { stat: "all_elemental_res", weight: 3.0 },
    PseudoContributor { stat: "fire_cold_res", weight: 2.0 },
    PseudoContributor { stat: "fire_lightning_res", weight: 2.0 },
    PseudoContributor { stat: "cold_lightning_res", weight: 2.0 },
];

/// Elemental + chaos contributors.
const ALL_RES: &[PseudoContributor] = &[
    PseudoContributor { stat: "fire_res", weight: 1.0 },
    PseudoContributor { stat: "cold_res", weight: 1.0 },
    PseudoContributor { stat: "lightning_res", weight: 1.0 },
    PseudoContributor { stat: "chaos_res", weight: 1.0 },
    PseudoContributor { stat: "all_elemental_res", weight: 3.0 },
    PseudoContributor { stat: "fire_cold_res", weight: 2.0 },
    PseudoContributor { stat: "fire_lightning_res", weight: 2.0 },
    PseudoContributor { stat: "cold_lightning_res", weight: 2.0 },
    PseudoContributor { stat: "fire_chaos_res", weight: 2.0 },
    PseudoContributor { stat: "cold_chaos_res", weight: 2.0 },
    PseudoContributor { stat: "lightning_chaos_res", weight: 2.0 },
];

/// Per-attribute contributors (each attribute stat counts toward its total;
/// strength feeds life, intelligence feeds mana, at 2 points per attribute
/// point — the game's own conversion).
const STRENGTH: &[PseudoContributor] = &[
    PseudoContributor { stat: "strength", weight: 1.0 },
    PseudoContributor { stat: "str_dex", weight: 1.0 },
    PseudoContributor { stat: "str_int", weight: 1.0 },
    PseudoContributor { stat: "all_attributes", weight: 1.0 },
];

/// Default ruleset: elemental total res, all res, life/mana/attributes totals.
pub const DEFAULT_RULES: &[PseudoRule] = &[
    PseudoRule {
        pseudo: "total_elemental_res",
        required: None,
        min_matches: 2,
        contributors: ELEMENTAL,
    },
    PseudoRule {
        pseudo: "total_res",
        required: None,
        min_matches: 2,
        contributors: ALL_RES,
    },
    PseudoRule {
        pseudo: "total_life",
        required: Some("life"),
        min_matches: 1,
        contributors: &[
            PseudoContributor {
                stat: "strength",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "str_dex",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "str_int",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "all_attributes",
                weight: 2.0,
            },
        ],
    },
    PseudoRule {
        pseudo: "total_mana",
        required: Some("mana"),
        min_matches: 1,
        contributors: &[
            PseudoContributor {
                stat: "intelligence",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "dex_int",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "str_int",
                weight: 2.0,
            },
            PseudoContributor {
                stat: "all_attributes",
                weight: 2.0,
            },
        ],
    },
    PseudoRule {
        pseudo: "total_strength",
        required: None,
        min_matches: 2,
        contributors: STRENGTH,
    },
    PseudoRule {
        pseudo: "total_dexterity",
        required: None,
        min_matches: 2,
        contributors: &[
            PseudoContributor {
                stat: "dexterity",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "str_dex",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "dex_int",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "all_attributes",
                weight: 1.0,
            },
        ],
    },
    PseudoRule {
        pseudo: "total_intelligence",
        required: None,
        min_matches: 2,
        contributors: &[
            PseudoContributor {
                stat: "intelligence",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "str_int",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "dex_int",
                weight: 1.0,
            },
            PseudoContributor {
                stat: "all_attributes",
                weight: 1.0,
            },
        ],
    },
];

/// Fold a list of stat filters: replace groups of related contributors with
/// single pseudo-stat filters (weighted sums of their bounds).
///
/// Filters whose stats match no rule pass through unchanged. Folded pseudo
/// filters are appended after the passthrough filters, in rule order.
pub fn fold_stat_filters(filters: &[StatFilter], rules: &[PseudoRule]) -> Vec<StatFilter> {
    let mut consumed = vec![false; filters.len()];
    let mut folded: Vec<StatFilter> = Vec::new();

    for rule in rules {
        // Locate filters matching this rule.
        let mut matches: Vec<(usize, &PseudoContributor)> = Vec::new();
        let mut required_idx: Option<usize> = None;

        for (idx, filter) in filters.iter().enumerate() {
            if consumed[idx] {
                continue;
            }
            let Some(key) = stats::canonical_stat(&filter.stat) else {
                continue;
            };
            if Some(key) == rule.required {
                required_idx = Some(idx);
                continue;
            }
            if let Some(c) = rule.contributors.iter().find(|c| c.stat == key) {
                matches.push((idx, c));
            }
        }

        if matches.len() < rule.min_matches {
            continue;
        }
        if rule.required.is_some() && required_idx.is_none() {
            continue;
        }
        // Weighted sums of bounds. The required base stat (when present)
        // counts at weight 1.
        let mut min_sum: Option<f64> = None;
        let mut max_sum: Option<f64> = None;
        let mut add = |filter: &StatFilter, weight: f64| {
            if let Some(m) = filter.min {
                min_sum = Some(min_sum.unwrap_or(0.0) + m * weight);
            }
            if let Some(mx) = filter.max {
                max_sum = Some(max_sum.unwrap_or(0.0) + mx * weight);
            }
        };
        for (idx, c) in &matches {
            add(&filters[*idx], c.weight);
        }
        if let Some(req) = required_idx {
            add(&filters[req], 1.0);
        }

        let mut targets: Vec<usize> = matches.iter().map(|(i, _)| *i).collect();
        if let Some(req) = required_idx {
            targets.push(req);
        }
        for idx in targets {
            consumed[idx] = true;
        }

        folded.push(StatFilter {
            stat: rule.pseudo.to_string(),
            min: min_sum,
            max: max_sum,
        });
    }

    let mut out: Vec<StatFilter> = filters
        .iter()
        .enumerate()
        .filter(|(idx, _)| !consumed[*idx])
        .map(|(_, f)| f.clone())
        .collect();
    out.extend(folded);
    out
}

/// Fold one stat group's filters (returns a new group with the same kind and
/// target).
pub fn fold_group(group: &exilium_data::StatGroup, rules: &[PseudoRule]) -> exilium_data::StatGroup {
    exilium_data::StatGroup {
        kind: group.kind,
        target: group.target,
        filters: fold_stat_filters(&group.filters, rules),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exilium_data::{GroupKind, StatGroup};

    fn f(stat: &str, min: Option<f64>, max: Option<f64>) -> StatFilter {
        StatFilter {
            stat: stat.into(),
            min,
            max,
        }
    }

    #[test]
    fn folds_three_elemental_res_into_total() {
        let filters = vec![
            f("fire_resonance_%", Some(25.0), None),
            f("cold_resonance_%", Some(20.0), None),
            f("lightning_resonance_%", Some(10.0), None),
        ];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        // elemental + all-res rules both fire; only enough contributors once
        // (first rule consumes them), second rule finds nothing left.
        let total = out
            .iter()
            .find(|s| s.stat == "total_elemental_res")
            .expect("folded total elemental res");
        assert_eq!(total.min, Some(55.0));
        assert_eq!(total.max, None);
        // no individual res filters left
        assert!(out.iter().all(|s| s.stat != "fire_resonance_%"));
    }

    #[test]
    fn all_elemental_res_counts_three() {
        let filters = vec![
            f("fire_res_%", Some(20.0), None),
            f("all_elemental_res_%", Some(5.0), None),
        ];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        let total = out
            .iter()
            .find(|s| s.stat == "total_elemental_res")
            .expect("folded");
        // 20*1 + 5*3
        assert_eq!(total.min, Some(35.0));
    }

    #[test]
    fn no_fold_below_min_matches() {
        let filters = vec![f("fire_res_%", Some(30.0), None)];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].stat, "fire_res_%");
    }

    #[test]
    fn life_fold_requires_life_and_str() {
        let filters = vec![
            f("life", Some(80.0), None),
            f("strength", Some(15.0), None),
            f("cast_speed", Some(10.0), None),
        ];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        let total = out
            .iter()
            .find(|s| s.stat == "total_life")
            .expect("folded total life");
        // 80 (life) is required base; str 15*2 = 30 => total >= 110
        assert_eq!(total.min, Some(110.0));
        // strength consumed, cast_speed untouched
        assert!(out.iter().any(|s| s.stat == "cast_speed"));
        assert!(out.iter().all(|s| s.stat != "strength"));
    }

    #[test]
    fn life_not_folded_without_attribute() {
        let filters = vec![f("life", Some(80.0), None)];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        assert_eq!(out.len(), 1);
        assert_eq!(out[0].stat, "life");
    }

    #[test]
    fn unknown_stats_pass_through() {
        let filters = vec![f("some_unmapped_mod", Some(1.0), None)];
        let out = fold_stat_filters(&filters, DEFAULT_RULES);
        assert_eq!(out.len(), 1);
    }

    #[test]
    fn fold_group_keeps_kind_and_target() {
        let group = StatGroup {
            kind: GroupKind::And,
            target: None,
            filters: vec![
                f("cold_res_%", Some(10.0), None),
                f("lightning_res_%", Some(10.0), None),
            ],
        };
        let folded = fold_group(&group, DEFAULT_RULES);
        assert_eq!(folded.kind, GroupKind::And);
        assert!(folded.filters.iter().any(|s| s.stat == "total_elemental_res"));
    }
}
