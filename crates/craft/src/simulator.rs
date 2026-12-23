//! Simulator: directed-graph crafting routes with seeded mass trials.
//!
//! A [`SimulatorSpec`] is a directed graph of [`SimNode`]s. Each node checks
//! its [`RequirementSet`] success condition against the item; when satisfied
//! the run follows [`SimEdge::Success`] / [`SimEdge::Node`], otherwise it
//! applies one of the node's [`SimAction`]s (chosen by weight — "multiple
//! paths between steps") and follows its `on_failure` edge. Cycles are allowed
//! (e.g. keep slamming until the target appears) and are bounded by
//! `max_steps`, so runaway routes abort instead of hanging.
//!
//! [`Simulator::run_mass`] replays `trials` independent runs from a single
//! [`rand`]-compatible [`crate::rng::Pcg32`] seed: the same seed always
//! produces byte-identical reports.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use rand::RngCore;
use exilium_data::{GameData, Item, Rarity};

use crate::calculator::RequirementSet;
use crate::emulator::{MethodRegistry, Params};
use crate::rng::Pcg32;
use crate::CraftError;

/// Where a route goes next.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SimEdge {
    Node(String),
    Success,
    Failure,
}

impl Default for SimEdge {
    fn default() -> Self {
        SimEdge::Failure
    }
}

/// One crafting action available at a node ("currency + params").
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimAction {
    pub method: String,
    #[serde(default)]
    pub params: Params,
    #[serde(default = "default_weight")]
    pub weight: f64,
}

fn default_weight() -> f64 {
    1.0
}

/// A node in the crafting route graph.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimNode {
    pub id: String,
    #[serde(default)]
    pub label: String,
    /// Actions tried when `success` is not yet satisfied; one is chosen by
    /// weight (multiple paths between steps).
    #[serde(default)]
    pub actions: Vec<SimAction>,
    /// Condition that ends the node successfully. `None` = terminal check
    /// (always satisfied -> follow `on_success`).
    #[serde(default)]
    pub success: Option<RequirementSet>,
    #[serde(default = "default_on_success")]
    pub on_success: SimEdge,
    #[serde(default)]
    pub on_failure: SimEdge,
}

fn default_on_success() -> SimEdge {
    SimEdge::Success
}

/// A full crafting route.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimulatorSpec {
    pub id: String,
    #[serde(default)]
    pub name: String,
    pub start: String,
    /// Item every trial starts from. `None` = a bare normal item.
    #[serde(default)]
    pub start_item: Option<Item>,
    /// Chaos-equivalent cost of the starting item, charged once per trial.
    #[serde(default)]
    pub base_cost: f64,
    #[serde(default = "default_max_steps")]
    pub max_steps: u32,
    /// Currency id -> chaos-equivalent overrides (take precedence over
    /// `CurrencyDef.chaos_equivalent`).
    #[serde(default)]
    pub cost_overrides: BTreeMap<String, f64>,
    pub nodes: Vec<SimNode>,
}

fn default_max_steps() -> u32 {
    64
}

impl SimulatorSpec {
    pub fn node(&self, id: &str) -> Result<&SimNode, CraftError> {
        self.nodes
            .iter()
            .find(|n| n.id == id)
            .ok_or_else(|| CraftError::Simulation(format!("unknown node '{id}'")))
    }

    /// Starting item for a trial: the spec's `start_item`, or a bare normal
    /// item when none is given.
    pub fn initial_item(&self) -> Item {
        self.start_item.clone().unwrap_or_else(|| Item {
            base: String::new(),
            ilvl: 1,
            rarity: Rarity::Normal,
            quality: 0,
            sockets: Vec::new(),
            mods: Vec::new(),
            flags: Default::default(),
            raw_text: None,
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrialOutcome {
    Success,
    Failure,
    Aborted,
}

/// One trial run.
#[derive(Debug, Clone, PartialEq)]
pub struct TrialResult {
    pub outcome: TrialOutcome,
    pub steps: u32,
    pub cost: f64,
    pub route: String,
    pub final_item: Item,
    /// Currency id -> number of uses during this trial.
    pub currency_usage: BTreeMap<String, usize>,
}

/// Compressed route key: action tokens joined by ">", consecutive repeats of
/// the same method collapsed as `method*n`, plus a status suffix.
pub fn route_key(tokens: &[String], suffix: &str) -> String {
    let mut compressed: Vec<String> = Vec::new();
    let mut i = 0;
    while i < tokens.len() {
        let mut run = 1;
        while i + run < tokens.len() && tokens[i + run] == tokens[i] {
            run += 1;
        }
        if run > 1 {
            compressed.push(format!("{}*{}", tokens[i], run));
        } else {
            compressed.push(tokens[i].clone());
        }
        i += run;
    }
    let mut key = compressed.join(">");
    if !suffix.is_empty() {
        key.push_str(suffix);
    }
    if key.is_empty() {
        key = "<none>".to_string();
    }
    key
}

/// Currency cost resolution: dataset values with per-spec overrides.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct CostTable {
    base: BTreeMap<String, f64>,
    overrides: BTreeMap<String, f64>,
}

impl CostTable {
    pub fn from_data(data: &GameData) -> Self {
        let mut base = BTreeMap::new();
        for c in &data.currencies {
            if let Some(chaos) = c.chaos_equivalent {
                base.insert(c.id.clone(), chaos);
            }
        }
        CostTable {
            base,
            overrides: BTreeMap::new(),
        }
    }

    pub fn set_override(&mut self, currency: &str, chaos_equivalent: f64) {
        self.overrides.insert(currency.to_string(), chaos_equivalent);
    }

    pub fn cost(&self, currency: &str) -> f64 {
        self.overrides
            .get(currency)
            .or_else(|| self.base.get(currency))
            .copied()
            .unwrap_or(0.0)
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RouteStats {
    pub trials: usize,
    pub successes: usize,
    pub failures: usize,
    pub aborted: usize,
    pub avg_steps: f64,
    pub avg_cost: f64,
}

/// Aggregate result of [`Simulator::run_mass`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SimReport {
    pub seed: u64,
    pub trials: usize,
    pub successes: usize,
    pub failures: usize,
    pub aborted: usize,
    pub success_rate: f64,
    /// Mean method applications on successful trials ("trials to success").
    pub avg_steps_to_success: Option<f64>,
    pub avg_steps_per_trial: f64,
    pub total_cost: f64,
    pub avg_cost_per_trial: f64,
    /// Mean cost among successful trials.
    pub avg_cost_to_success: Option<f64>,
    /// Total cost / successes — what the strategy costs per finished item.
    pub cost_per_success: Option<f64>,
    /// Per-route (compressed action sequence) outcome distribution.
    pub route_distribution: BTreeMap<String, RouteStats>,
    pub currency_usage: BTreeMap<String, usize>,
    pub step_histogram: BTreeMap<u32, usize>,
}

/// Graph runner bound to a registry, dataset and cost table.
pub struct Simulator<'a> {
    pub spec: SimulatorSpec,
    pub registry: &'a MethodRegistry,
    pub data: &'a GameData,
    pub costs: CostTable,
}

impl<'a> Simulator<'a> {
    pub fn new(spec: SimulatorSpec, registry: &'a MethodRegistry, data: &'a GameData) -> Self {
        let mut costs = CostTable::from_data(data);
        for (currency, chaos) in &spec.cost_overrides {
            costs.set_override(currency, *chaos);
        }
        Simulator {
            spec,
            registry,
            data,
            costs,
        }
    }

    /// Validate the graph: unique node ids, resolvable start/edges, and every
    /// action method known to the registry.
    pub fn validate(&self) -> Result<(), CraftError> {
        if self.spec.nodes.is_empty() {
            return Err(CraftError::Simulation("spec has no nodes".to_string()));
        }
        for n in &self.spec.nodes {
            let count = self.spec.nodes.iter().filter(|x| x.id == n.id).count();
            if count > 1 {
                return Err(CraftError::Simulation(format!(
                    "duplicate node id '{}'",
                    n.id
                )));
            }
            for edge in [&n.on_success, &n.on_failure] {
                if let SimEdge::Node(target) = edge {
                    if self.spec.node(&target).is_err() {
                        return Err(CraftError::Simulation(format!(
                            "node '{}' references unknown node '{target}'",
                            n.id
                        )));
                    }
                }
            }
            for action in &n.actions {
                if !self.registry.contains(&action.method) {
                    return Err(CraftError::Simulation(format!(
                        "node '{}' uses unknown method '{}'",
                        n.id, action.method
                    )));
                }
            }
        }
        if self.spec.node(&self.spec.start).is_err() {
            return Err(CraftError::Simulation(format!(
                "unknown start node '{}'",
                self.spec.start
            )));
        }
        Ok(())
    }

    /// Run one trial from `item` with the given seed.
    pub fn run_trial(&self, item: &Item, seed: u64) -> Result<TrialResult, CraftError> {
        self.validate()?;
        let mut rng = Pcg32::seed_from_u64(seed);
        let mut item = item.clone();
        let mut node_id = self.spec.start.clone();
        let mut steps = 0u32;
        let mut hops = 0u32;
        let mut cost = self.spec.base_cost;
        let mut tokens: Vec<String> = Vec::new();
        let mut currency_usage: BTreeMap<String, usize> = BTreeMap::new();
        let mut suffix = "";
        let max = self.spec.max_steps.max(1);
        let outcome;

        loop {
            if steps >= max || hops >= max {
                outcome = TrialOutcome::Aborted;
                suffix = "!aborted";
                break;
            }
            let node = self.spec.node(&node_id)?;
            hops += 1;
            let satisfied = match &node.success {
                Some(req) => req.check(&item, self.data),
                None => true,
            };
            if satisfied {
                match &node.on_success {
                    SimEdge::Success => {
                        outcome = TrialOutcome::Success;
                        break;
                    }
                    SimEdge::Failure => {
                        outcome = TrialOutcome::Failure;
                        suffix = "!blocked";
                        break;
                    }
                    SimEdge::Node(next) => {
                        tokens.push(format!("ok:{}", node.id));
                        node_id = next.clone();
                        continue;
                    }
                }
            }
            // Requirement not met: apply one weighted action.
            if node.actions.is_empty() {
                outcome = TrialOutcome::Failure;
                suffix = "!blocked";
                break;
            }
            let weights: Vec<f64> = node.actions.iter().map(|a| a.weight.max(0.0)).collect();
            let idx = rng.weighted_index(&weights).ok_or_else(|| {
                CraftError::Simulation(format!("node '{}' has no positive-weight actions", node.id))
            })?;
            let action = &node.actions[idx];
            let mut params = action.params.clone();
            params.seed = Some(rng.next_u64());
            match self.registry.apply(&action.method, &item, &params, self.data) {
                Ok(o) => {
                    item = o.item;
                    steps += 1;
                    cost += self.costs.cost(&o.currency);
                    *currency_usage.entry(o.currency.clone()).or_insert(0) += 1;
                    tokens.push(o.method.clone());
                    node_id = match &node.on_failure {
                        SimEdge::Node(next) => next.clone(),
                        SimEdge::Success => {
                            outcome = TrialOutcome::Success;
                            break;
                        }
                        SimEdge::Failure => {
                            outcome = TrialOutcome::Failure;
                            suffix = "!blocked";
                            break;
                        }
                    };
                }
                Err(CraftError::UnknownMethod(_)) => {
                    return Err(CraftError::Simulation(format!(
                        "node '{}' uses unknown method '{}'",
                        node.id, action.method
                    )));
                }
                Err(_) => {
                    // e.g. Exalted on a full item: the route dies here.
                    outcome = TrialOutcome::Failure;
                    suffix = "!blocked";
                    break;
                }
            }
        }

        Ok(TrialResult {
            outcome,
            steps,
            cost,
            route: route_key(&tokens, suffix),
            final_item: item,
            currency_usage,
        })
    }

    /// Mass trials with one shared seed; fully reproducible.
    pub fn run_mass(&self, seed: u64, trials: usize) -> Result<SimReport, CraftError> {
        self.validate()?;
        let mut rng = Pcg32::seed_from_u64(seed);
        let mut successes = 0usize;
        let mut failures = 0usize;
        let mut aborted = 0usize;
        let mut total_cost = 0.0f64;
        let mut total_steps = 0u64;
        let mut success_steps = 0u64;
        let mut success_cost = 0.0f64;
        let mut routes: BTreeMap<String, RouteStats> = BTreeMap::new();
        let mut currency_usage: BTreeMap<String, usize> = BTreeMap::new();
        let mut step_histogram: BTreeMap<u32, usize> = BTreeMap::new();

        for _ in 0..trials {
            let trial_seed = rng.next_u64();
            let start = self.spec.initial_item();
            let result = self.run_trial(&start, trial_seed)?;
            total_cost += result.cost;
            total_steps += result.steps as u64;
            *step_histogram.entry(result.steps).or_insert(0) += 1;
            match result.outcome {
                TrialOutcome::Success => {
                    successes += 1;
                    success_steps += result.steps as u64;
                    success_cost += result.cost;
                }
                TrialOutcome::Failure => failures += 1,
                TrialOutcome::Aborted => aborted += 1,
            }
            let entry = routes
                .entry(result.route.clone())
                .or_insert_with(|| RouteStats {
                    trials: 0,
                    successes: 0,
                    failures: 0,
                    aborted: 0,
                    avg_steps: 0.0,
                    avg_cost: 0.0,
                });
            entry.trials += 1;
            match result.outcome {
                TrialOutcome::Success => entry.successes += 1,
                TrialOutcome::Failure => entry.failures += 1,
                TrialOutcome::Aborted => entry.aborted += 1,
            }
            // Running means for this route.
            let n = entry.trials as f64;
            entry.avg_steps = (entry.avg_steps * (n - 1.0) + result.steps as f64) / n;
            entry.avg_cost = (entry.avg_cost * (n - 1.0) + result.cost) / n;

            // Per-currency usage accumulated by the trial itself.
            for (currency, count) in &result.currency_usage {
                *currency_usage.entry(currency.clone()).or_insert(0) += count;
            }
        }

        let trials_f = trials as f64;
        Ok(SimReport {
            seed,
            trials,
            successes,
            failures,
            aborted,
            success_rate: if trials > 0 {
                successes as f64 / trials_f
            } else {
                0.0
            },
            avg_steps_to_success: if successes > 0 {
                Some(success_steps as f64 / successes as f64)
            } else {
                None
            },
            avg_steps_per_trial: if trials > 0 {
                total_steps as f64 / trials_f
            } else {
                0.0
            },
            total_cost,
            avg_cost_per_trial: if trials > 0 {
                total_cost / trials_f
            } else {
                0.0
            },
            avg_cost_to_success: if successes > 0 {
                Some(success_cost / successes as f64)
            } else {
                None
            },
            cost_per_success: if successes > 0 {
                Some(total_cost / successes as f64)
            } else {
                None
            },
            route_distribution: routes,
            currency_usage,
            step_histogram,
        })
    }
}
