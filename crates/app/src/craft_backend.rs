//! Adapter: the `exilium-craft` engine behind the `exilium-ui` [`CraftBackend`] facade.
//!
//! Mapping notes (the honest model):
//! * `calculator_prefill` lists one AND group built from the item's current
//!   mods, the open prefix/suffix slots and every registered method by name.
//! * `recalculate` computes the **slam model**: probability that rolling up to
//!   `open slots` more modifiers (one per application of the chosen method)
//!   hits at least one stat in the first active requirement group, plus the
//!   expected chaos-equivalent cost at the method's per-use cost. It is exact
//!   for that model and does not simulate full reroll methods (chaos/alchemy).
//! * `apply_method` runs the real emulator (single application, seeded).
//! * `simulate` runs a single-node loop (`method` repeated until the target
//!   requirement set holds, capped at `max_steps`) over `trials` seeded trials.

use std::collections::BTreeMap;
use std::sync::Arc;

use exilium_craft::calculator::{Calculator, Condition, ModTarget, ReqGroup, RequirementSet};
use exilium_craft::emulator::{EmulatorState, ItemChange, MethodDef, MethodRegistry, Params};
use exilium_craft::pool::{open_slots, PoolOptions};
use exilium_craft::simulator::{SimAction, SimEdge, SimNode, Simulator, SimulatorSpec, TrialOutcome};
use exilium_data::{GameData, Item};
use exilium_ui::facade::{
    BucketView, CalcRequest, CalcResultView, CalcView, ChangeView, CraftBackend, ItemState,
    MethodParams, ReqGroupView, ReqKind, SimResultView, SimSpec, StatReqView, UiError,
};

pub struct CraftEngine {
    data: Arc<GameData>,
    registry: MethodRegistry,
}

impl CraftEngine {
    pub fn new(data: Arc<GameData>) -> Self {
        Self {
            data,
            registry: MethodRegistry::builtin(),
        }
    }

    pub fn registry(&self) -> &MethodRegistry {
        &self.registry
    }

    /// Resolve a user-supplied method label (name, id or alias).
    pub fn resolve_method(&self, name_or_id: &str) -> Option<&MethodDef> {
        let needle = name_or_id.trim();
        if needle.is_empty() {
            return None;
        }
        self.registry.methods().iter().find(|m| {
            m.id.eq_ignore_ascii_case(needle)
                || m.name.eq_ignore_ascii_case(needle)
                || m.aliases.iter().any(|a| a.eq_ignore_ascii_case(needle))
        })
    }

    fn method_names(&self) -> Vec<String> {
        self.registry.methods().iter().map(|m| m.name.clone()).collect()
    }
}

/// Free helper used by the requirement/target builders below; falls back to the
/// raw id when the data set does not know a mapping.
fn data_stat(data: &GameData, stat: &str) -> String {
    let raw = stat.trim();
    if data.find_mod(raw).is_some() {
        return raw.to_owned();
    }
    let lower = raw.to_lowercase();
    let stripped = lower
        .strip_prefix("to_")
        .or_else(|| lower.strip_prefix("base_"))
        .unwrap_or(&lower);
    let candidates: Vec<String> = match stripped {
        "maximum_life" | "life" => vec!["base_maximum_life".into()],
        "maximum_mana" | "mana" => vec!["base_maximum_mana".into()],
        "maximum_energy_shield" | "energy_shield" => vec!["base_maximum_energy_shield".into()],
        "fire_resistance" | "fire_res" => vec!["base_fire_damage_resistance_%".into()],
        "cold_resistance" | "cold_res" => vec!["base_cold_damage_resistance_%".into()],
        "lightning_resistance" | "lightning_res" => {
            vec!["base_lightning_damage_resistance_%".into()]
        }
        "chaos_resistance" | "chaos_res" => vec!["base_chaos_damage_resistance_%".into()],
        "all_elemental_resistances" | "elemental_resistances" => {
            vec!["base_resist_all_elements_%".into()]
        }
        "strength" => vec!["additional_strength".into()],
        "all_attributes" => vec!["additional_all_attributes".into()],
        other => vec![
            format!("base_{other}"),
            format!("base_{}_%", other.trim_end_matches("_%")),
            format!("{other}_%"),
        ],
    };
    candidates
        .into_iter()
        .find(|c| data.find_mod(c).is_some())
        .unwrap_or_else(|| raw.to_owned())
}

// ---------------------------------------------------------------------------
// Requirement mapping (UI views <-> exilium-craft conditions)
// ---------------------------------------------------------------------------

fn view_group_conditions(data: &GameData, group: &ReqGroupView) -> Vec<Condition> {
    group
        .active_filters()
        .map(|f| Condition::Mod {
            stat: data_stat(data, &f.stat),
            max_tier: None,
            min_value: f.min,
            max_value: f.max,
        })
        .collect()
}

pub fn to_requirement_set(data: &GameData, groups: &[ReqGroupView]) -> RequirementSet {
    let mut out = Vec::new();
    for group in groups {
        let conditions = view_group_conditions(data, group);
        if conditions.is_empty() {
            continue;
        }
        out.push(match group.kind {
            ReqKind::And => ReqGroup::all(conditions),
            ReqKind::Or => ReqGroup::any(conditions),
            ReqKind::Not => ReqGroup::all(
                conditions
                    .into_iter()
                    .map(|c| Condition::Not(Box::new(c)))
                    .collect(),
            ),
        });
    }
    RequirementSet::new(out)
}

fn slam_targets(data: &GameData, group: &ReqGroupView) -> Vec<ModTarget> {
    group
        .active_filters()
        .map(|f| ModTarget {
            stat: Some(data_stat(data, &f.stat)),
            max_tier: None,
            min_value: f.min,
            max_value: f.max,
            required_tag: None,
        })
        .collect()
}

fn has_active(group: &ReqGroupView) -> bool {
    group.active_filters().next().is_some()
}

fn change_views(changes: &[ItemChange]) -> Vec<ChangeView> {
    changes
        .iter()
        .map(|change| match change {
            ItemChange::Rarity { from, to } => {
                ChangeView::new("rarity", format!("{from:?}"), format!("{to:?}"), "rarity changed")
            }
            ItemChange::Quality { from, to } => {
                ChangeView::new("quality", from.to_string(), to.to_string(), "quality changed")
            }
            ItemChange::ModAdded { roll } => ChangeView::new(
                "mod",
                "—",
                format!("{} {}", roll.stat, roll.value),
                format!(
                    "mod added: {} +{} (tier {})",
                    roll.stat,
                    roll.value,
                    roll.tier.unwrap_or(0)
                ),
            ),
            ItemChange::ModRemoved { index, roll } => ChangeView::new(
                "mod",
                format!("{} {}", roll.stat, roll.value),
                "—",
                format!("mod #{index} removed: {} {}", roll.stat, roll.value),
            ),
            ItemChange::ModChanged { index, from, to } => ChangeView::new(
                "mod",
                format!("{} {}", from.stat, from.value),
                format!("{} {}", to.stat, to.value),
                format!("mod #{index} changed"),
            ),
            ItemChange::Flags { from, to } => {
                ChangeView::new("flags", format!("{from:?}"), format!("{to:?}"), "flags changed")
            }
            ItemChange::Sockets { .. } => ChangeView::new("sockets", "…", "…", "sockets changed"),
        })
        .collect()
}

fn params_from_view(view: &MethodParams) -> Params {
    let values: BTreeMap<String, String> = view.values.clone();
    let get = |k: &str| values.get(k).map(|s| s.trim().to_owned()).filter(|s| !s.is_empty());
    Params {
        seed: get("seed").and_then(|s| s.parse().ok()),
        stat: get("stat"),
        tag: get("tag"),
        fossil_id: get("fossil_id"),
        fossil_rules: Vec::new(),
        max_tier: get("max_tier").and_then(|s| s.parse().ok()),
        amount: get("amount").and_then(|s| s.parse().ok()),
        quality_cap: get("quality_cap").and_then(|s| s.parse().ok()),
        mods: get("mods").and_then(|s| s.parse().ok()),
    }
}

fn cost_buckets(costs: &[f64]) -> Vec<BucketView> {
    const EDGES: [f64; 7] = [0.5, 1.0, 2.5, 5.0, 10.0, 25.0, 100.0];
    let labels = ["≤0.5", "≤1", "≤2.5", "≤5", "≤10", "≤25", "≤100", ">100"];
    let mut counts = vec![0u32; EDGES.len() + 1];
    for cost in costs {
        let mut idx = EDGES.len();
        for (i, edge) in EDGES.iter().enumerate() {
            if *cost <= *edge {
                idx = i;
                break;
            }
        }
        counts[idx] += 1;
    }
    counts
        .into_iter()
        .zip(labels.iter())
        .filter(|(count, _)| *count > 0)
        .map(|(count, label)| BucketView {
            label: (*label).to_owned(),
            count,
        })
        .collect()
}

fn quantile(sorted: &[f64], q: f64) -> Option<f64> {
    if sorted.is_empty() {
        return None;
    }
    let pos = q.clamp(0.0, 1.0) * (sorted.len() as f64 - 1.0);
    let lo = pos.floor() as usize;
    let hi = pos.ceil() as usize;
    let frac = pos - lo as f64;
    Some(sorted[lo] + (sorted[hi] - sorted[lo]) * frac)
}

impl CraftBackend for CraftEngine {
    fn calculator_prefill(&self, item: &Item) -> CalcView {
        let groups = vec![ReqGroupView {
            kind: ReqKind::And,
            filters: item
                .mods
                .iter()
                .map(|m| StatReqView::new(m.stat.clone(), Some(m.value)))
                .collect(),
        }];
        let open = open_slots(&self.data, item);
        CalcView {
            groups,
            odds: None,
            expected_cost: None,
            currency: "chaos".to_owned(),
            open_prefixes: Some(open.prefix),
            open_suffixes: Some(open.suffix),
            methods: self.method_names(),
            base_cost: None,
            notes: vec![format!(
                "exilium-craft engine: {} mod(s) on the item, {} open prefix / {} open suffix slot(s).",
                item.mods.len(),
                open.prefix,
                open.suffix
            )],
        }
    }

    fn recalculate(&self, item: &Item, request: &CalcRequest) -> Result<CalcResultView, UiError> {
        let currency = "chaos".to_owned();
        let active: Vec<&ReqGroupView> = request.groups.iter().filter(|g| has_active(g)).collect();
        if active.is_empty() {
            return Ok(CalcResultView {
                odds: Some(1.0),
                expected_cost: Some(0.0),
                currency,
                notes: vec!["No active requirements: every item satisfies them.".to_owned()],
            });
        }

        let requirement = to_requirement_set(&self.data, &request.groups);
        if requirement.check(item, &self.data) {
            return Ok(CalcResultView {
                odds: Some(1.0),
                expected_cost: Some(0.0),
                currency,
                notes: vec!["The current item already satisfies the requirements.".to_owned()],
            });
        }

        // The slam model uses the first active positive group (AND / OR).
        let Some(group) = active.iter().find(|g| g.kind != ReqKind::Not) else {
            return Err(UiError::invalid(
                "the odds model needs at least one AND/OR requirement group (NOT-only groups cannot be targeted by a roll)",
            ));
        };

        let method_cost = request
            .method
            .as_deref()
            .and_then(|m| self.resolve_method(m))
            .map(|def| self.registry.cost_of(&def.id, &self.data))
            .unwrap_or(0.0);

        let calc = Calculator::new(&self.data);
        let open = open_slots(&self.data, item).total() as u32;
        let max_slams = open.max(1);
        let targets = slam_targets(&self.data, group);
        let odds = calc
            .slam_strategy(item, &targets, max_slams, method_cost, &PoolOptions::default())
            .map_err(|e| UiError::Backend(e.to_string()))?;

        let mut notes = vec![
            format!(
                "Model: up to {max_slams} additional roll(s) within the open slots; odds = chance the added mod hits one of the {} stat(s) in the {} group.",
                targets.len(),
                group.kind.label()
            ),
            format!(
                "Chance per single roll: prefix {:.3}% / suffix {:.3}%; expected slams {:.2}.",
                odds.p_prefix * 100.0,
                odds.p_suffix * 100.0,
                odds.expected_slams
            ),
        ];
        if active.len() > 1 {
            notes.push(
                "Additional requirement groups are checked on the current item only; the odds cover the first AND/OR group.".to_owned(),
            );
        }
        if method_cost <= 0.0 {
            notes.push(
                "No chaos-equivalent price is known for the chosen method's currency in the seed data, so the expected cost is 0 (odds are unaffected).".to_owned(),
            );
        }

        Ok(CalcResultView {
            odds: Some(odds.success_eventually),
            expected_cost: Some(odds.expected_cost),
            currency,
            notes,
        })
    }

    fn apply_method(
        &self,
        state: &mut ItemState,
        method: &str,
        params: &MethodParams,
    ) -> Result<Vec<ChangeView>, UiError> {
        let Some(def) = self.resolve_method(method) else {
            return Err(UiError::invalid(format!("unknown crafting method `{method}`")));
        };
        let method_id = def.id.clone();
        let params = params_from_view(params);
        let base_seed = params.seed.unwrap_or(state.revision);
        let mut emulator =
            EmulatorState::with_seed(state.item.clone(), &self.registry, &self.data, base_seed);
        // `with_seed` fills a missing Params::seed deterministically.
        let outcome = emulator
            .apply(&method_id, &params)
            .map_err(|e| UiError::Backend(e.to_string()))?;
        let views = change_views(&outcome.changes);
        state.item = outcome.item;
        state.revision += 1;
        Ok(views)
    }

    fn simulate(
        &self,
        spec: &SimSpec,
        seed: u64,
        trials: u32,
    ) -> Result<SimResultView, UiError> {
        let Some(def) = self.resolve_method(&spec.method) else {
            return Err(UiError::invalid(format!("unknown crafting method `{}`", spec.method)));
        };
        let method_id = def.id.clone();
        let method_name = def.name.clone();

        let has_target = spec.target.iter().any(|g| has_active(g));
        let target = if has_target {
            Some(to_requirement_set(&self.data, &spec.target))
        } else {
            None
        };

        let node = SimNode {
            id: "loop".to_owned(),
            label: method_name.clone(),
            actions: vec![SimAction {
                method: method_id,
                params: Params::default(),
                weight: 1.0,
            }],
            success: target,
            on_success: SimEdge::Success,
            on_failure: SimEdge::Node("loop".to_owned()),
        };
        let sim_spec = SimulatorSpec {
            id: "ui-sim".to_owned(),
            name: format!("Repeat {}", method_name),
            start: "loop".to_owned(),
            start_item: Some(spec.state.item.clone()),
            base_cost: 0.0,
            max_steps: spec.max_steps.max(1),
            cost_overrides: BTreeMap::new(),
            nodes: vec![node],
        };
        let simulator = Simulator::new(sim_spec, &self.registry, &self.data);
        simulator.validate().map_err(|e| UiError::Backend(e.to_string()))?;

        let total = trials.max(1);
        let mut costs: Vec<f64> = Vec::with_capacity(total as usize);
        let mut success_costs: Vec<f64> = Vec::new();
        let mut successes: u32 = 0;
        for i in 0..total {
            let result = simulator
                .run_trial(&spec.state.item, seed.wrapping_add(i as u64))
                .map_err(|e| UiError::Backend(e.to_string()))?;
            costs.push(result.cost);
            if result.outcome == TrialOutcome::Success {
                successes += 1;
                success_costs.push(result.cost);
            }
        }

        let total_f = total as f64;
        let avg_cost = costs.iter().sum::<f64>() / total_f;
        success_costs.sort_by(|a, b| a.total_cmp(b));
        let median_cost = quantile(&success_costs, 0.5);
        let p90_cost = quantile(&success_costs, 0.9);
        let cost_per_success = if successes > 0 {
            Some(costs.iter().sum::<f64>() / successes as f64)
        } else {
            None
        };

        let mut notes = vec![
            format!(
                "exilium-craft simulator: {total} seeded trials (seed {seed}), node repeats `{method_name}` up to {} step(s).",
                spec.max_steps
            ),
            if has_target {
                "Success = the requirement set holds after a step.".to_owned()
            } else {
                "No target requirement: every trial stops at the step cap (cost distribution only).".to_owned()
            },
        ];
        if let Some(cps) = cost_per_success {
            notes.push(format!("Average cost per finished item: {cps:.2} (chaos-equivalent)."));
        }
        notes.push("Costs use currency chaos-equivalent values from the seed data (override in config where unknown).".to_owned());

        Ok(SimResultView {
            trials: total,
            successes,
            success_rate: successes as f64 / total_f,
            avg_cost,
            median_cost,
            p90_cost,
            currency: "chaos".to_owned(),
            distribution: cost_buckets(&costs),
            notes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use exilium_data::{ItemFlags, ModRoll, Rarity};

    fn data() -> Arc<GameData> {
        let dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("data")
            .join("seeds");
        Arc::new(GameData::load_from_seeds_dir(&dir).expect("seeds load"))
    }

    fn rare_belt() -> Item {
        Item {
            base: "ornate_belt".into(),
            ilvl: 80,
            rarity: Rarity::Rare,
            quality: 0,
            sockets: vec![],
            mods: vec![
                ModRoll {
                    stat: "maximum_life".into(),
                    value: 90.0,
                    tier: None,
                    name: None,
                    crafted: false,
                },
                ModRoll {
                    stat: "fire_resonance_%".into(),
                    value: 30.0,
                    tier: None,
                    name: None,
                    crafted: false,
                },
            ],
            flags: ItemFlags::default(),
            raw_text: None,
        }
    }

    #[test]
    fn prefill_lists_methods_open_slots_and_mod_groups() {
        let engine = CraftEngine::new(data());
        let item = rare_belt();
        let view = engine.calculator_prefill(&item);
        assert_eq!(view.groups.len(), 1);
        assert_eq!(view.groups[0].kind, ReqKind::And);
        assert_eq!(view.groups[0].filters.len(), 2);
        assert!(view.methods.len() >= 5, "expected real method table, got {:?}", view.methods);
        assert!(view.open_prefixes.unwrap() + view.open_suffixes.unwrap() >= 1);
        assert_eq!(view.currency, "chaos");
    }

    #[test]
    fn recalculate_empty_requirements_is_certain() {
        let engine = CraftEngine::new(data());
        let res = engine.recalculate(&rare_belt(), &CalcRequest::default()).unwrap();
        assert_eq!(res.odds, Some(1.0));
        assert_eq!(res.expected_cost, Some(0.0));
    }

    #[test]
    fn recalculate_slam_odds_are_in_unit_interval() {
        let engine = CraftEngine::new(data());
        let item = rare_belt();
        let req = CalcRequest {
            groups: vec![ReqGroupView {
                kind: ReqKind::And,
                filters: vec![StatReqView::new("base_cold_damage_resistance_%", Some(20.0))],
            }],
            method: Some("Exalted Orb".to_owned()),
        };
        let res = engine.recalculate(&item, &req).unwrap();
        let odds = res.odds.unwrap();
        assert!(odds > 0.0 && odds < 1.0, "odds {odds}");
        // Seed data has no chaos-equivalent for the Exalted Orb, so the
        // engine reports cost 0 with an explicit note instead of inventing one.
        assert!(res.expected_cost.unwrap() >= 0.0);
        assert!(res.notes.iter().any(|n| n.contains("Model:")));
        assert!(res.notes.iter().any(|n| n.contains("chaos-equivalent price")));
    }

    #[test]
    fn apply_method_mutates_state_and_bumps_revision() {
        let engine = CraftEngine::new(data());
        let mut state = ItemState::new(rare_belt());
        assert!(engine.resolve_method("Exalted Orb").is_some());
        let changes = engine
            .apply_method(&mut state, "Exalted Orb", &MethodParams::default())
            .unwrap();
        assert!(!changes.is_empty());
        assert_eq!(state.revision, 1);
        assert_eq!(state.item.mods.len(), 3, "exalted slam adds one mod");
    }

    #[test]
    fn apply_unknown_method_is_invalid_not_panic() {
        let engine = CraftEngine::new(data());
        let mut state = ItemState::new(rare_belt());
        let err = engine
            .apply_method(&mut state, "Definitely Not An Orb", &MethodParams::default())
            .unwrap_err();
        assert!(matches!(err, UiError::Invalid(_)));
    }

    #[test]
    fn simulate_is_seeded_and_reports_distribution() {
        let engine = CraftEngine::new(data());
        let mut state = ItemState::new(rare_belt());
        let spec = SimSpec {
            state: state.clone(),
            method: "Chaos Orb".to_owned(),
            target: vec![ReqGroupView {
                kind: ReqKind::And,
                filters: vec![StatReqView::new("base_cold_damage_resistance_%", Some(25.0))],
            }],
            max_steps: 10,
            stop_on_success: true,
        };
        let a = engine.simulate(&spec, 7, 50).unwrap();
        let b = engine.simulate(&spec, 7, 50).unwrap();
        assert_eq!(a, b, "same seed -> identical result");
        assert_eq!(a.trials, 50);
        assert!(a.success_rate >= 0.0 && a.success_rate <= 1.0);
        assert!(!a.distribution.is_empty());
        assert!(a.avg_cost >= 0.0);

        // Unknown method is a clean error.
        let mut bad = spec.clone();
        bad.method = "Nope".into();
        state.revision = 0;
        assert!(matches!(engine.simulate(&bad, 1, 10).unwrap_err(), UiError::Invalid(_)));
    }
}
