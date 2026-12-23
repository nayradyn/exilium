//! exilium-craft — PoE2 crafting engine (calculator / emulator / simulator).
//!
//! Ported conceptually from Craft of Exile 2:
//! - [`calculator`]: requirement groups (all/any/not), mod-pool odds, exact
//!   closed-form probabilities and expected currency cost for slam strategies.
//! - [`emulator`]: a state machine over [`exilium_data::Item`] with undo history and a
//!   data-driven [`emulator::MethodRegistry`] of crafting methods.
//! - [`methods`]: the built-in PoE2 method table (orbs, quality, sockets, stubs).
//! - [`simulator`]: directed-graph routes, seeded mass trials, route outcome
//!   distribution and average currency cost.
//! - [`pool`]: mod-pool resolution (weights, tiers, slots, tags, fossils).
//!
//! All randomness is seeded through [`rng::Pcg32`] so every result is
//! reproducible.

pub mod calculator;
pub mod emulator;
pub mod methods;
pub mod pool;
pub mod rng;
pub mod simulator;

pub use calculator::{
    Condition, ModTarget, ReqGroup, ReqLogic, RequirementSet, SlamStrategyOdds,
};
pub use emulator::{
    CraftOutcome, EmulatorState, ItemChange, MethodCategory, MethodDef, MethodRegistry, Params,
    Snapshot,
};
pub use pool::{
    DomainSelection, FossilRule, ModPool, PoolEntry, PoolOptions, PoolRules, SlotCaps, SlotCounts,
};
pub use rng::Pcg32;
pub use simulator::{CostTable, RouteStats, SimAction, SimEdge, SimNode, SimReport, Simulator, SimulatorSpec};

use thiserror::Error;

/// Unified error type for the crafting engine.
#[derive(Debug, Error, Clone, PartialEq)]
pub enum CraftError {
    #[error("unknown crafting method: {0}")]
    UnknownMethod(String),

    #[error("invalid state for {method}: {reason}")]
    InvalidState { method: String, reason: String },

    #[error("no eligible modifiers for {method}: {reason}")]
    NoEligibleMods { method: String, reason: String },

    #[error("method {method} is not implemented yet: {detail}")]
    Unsupported { method: String, detail: String },

    #[error("missing parameter: {0}")]
    MissingParam(String),

    #[error("invalid simulator spec: {0}")]
    Simulation(String),
}
