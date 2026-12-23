//! Emulator: a state machine over [`Item`] with undo history and a
//! data-driven [`MethodRegistry`].
//!
//! Each crafting method is a [`MethodDef`] whose handler is a pure function
//! `fn(&Item, &Params, &GameData) -> Result<CraftOutcome, CraftError>`.
//! Registering a new orb is a data change: add a [`MethodDef`] entry (id,
//! currency, handler) and it is immediately available to the emulator and the
//! simulator. Unknown method ids return [`CraftError::UnknownMethod`].

use serde::{Deserialize, Serialize};
use exilium_data::{GameData, Item, ItemFlags, ModRoll, Rarity, SocketGroup};

use crate::pool::FossilRule;
pub use crate::CraftError;
use crate::rng::mix_seed;

/// Signature of a method handler. Params carry the seed so the outcome is
/// fully deterministic.
pub type MethodFn = fn(&Item, &Params, &GameData) -> Result<CraftOutcome, CraftError>;

/// Inputs to a method beyond the item itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Params {
    /// RNG seed. `EmulatorState` / `Simulator` fill this automatically; when a
    /// caller invokes the registry directly, `None` means seed 0.
    pub seed: Option<u64>,
    /// Force the roll onto one stat id (targeted crafting / tests).
    pub stat: Option<String>,
    /// Restrict the pool to mods carrying this tag (harvest-style).
    pub tag: Option<String>,
    /// Named fossil preset (see `methods::fossil_preset`).
    pub fossil_id: Option<String>,
    /// Explicit fossil weight rules (merged with the preset when both are set).
    pub fossil_rules: Vec<FossilRule>,
    /// Only tiers `<= max_tier` are eligible.
    pub max_tier: Option<u8>,
    /// Method-specific integer: alchemy mod count, quality increment,
    /// artificer socket cap, etc.
    pub amount: Option<u8>,
    /// Quality cap for quality methods (default 20).
    pub quality_cap: Option<u8>,
    /// Explicit mod count for reroll methods (defaults to the current count).
    pub mods: Option<u8>,
}

/// One atomic change recorded in a [`CraftOutcome`], suitable for UI diffs.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum ItemChange {
    Rarity {
        from: Rarity,
        to: Rarity,
    },
    Quality {
        from: u8,
        to: u8,
    },
    ModAdded {
        roll: ModRoll,
    },
    ModRemoved {
        index: usize,
        roll: ModRoll,
    },
    ModChanged {
        index: usize,
        from: ModRoll,
        to: ModRoll,
    },
    Flags {
        from: ItemFlags,
        to: ItemFlags,
    },
    Sockets {
        from: SocketGroup,
        to: SocketGroup,
    },
}

/// Result of applying one crafting method.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CraftOutcome {
    /// Method id (always filled by the registry).
    pub method: String,
    /// Currency consumed (currency id in `GameData::currencies`).
    pub currency: String,
    /// Cost in chaos-equivalent, resolved from `CurrencyDef.chaos_equivalent`.
    pub cost: f64,
    /// Seed actually used for this outcome (replayable).
    pub seed: u64,
    pub changes: Vec<ItemChange>,
    /// Item state after the method.
    pub item: Item,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MethodCategory {
    AddMod,
    Reroll,
    RemoveMod,
    Quality,
    Socket,
    Corruption,
    Conversion,
    Special,
}

/// A data-driven crafting method entry.
#[derive(Debug, Clone)]
pub struct MethodDef {
    pub id: String,
    pub name: String,
    pub currency: String,
    pub description: String,
    pub category: MethodCategory,
    /// Additional accepted ids (e.g. "exalt" for "exalted").
    pub aliases: Vec<String>,
    pub handler: MethodFn,
}

impl MethodDef {
    pub fn new(
        id: &str,
        name: &str,
        currency: &str,
        category: MethodCategory,
        description: &str,
        handler: MethodFn,
    ) -> Self {
        MethodDef {
            id: id.to_string(),
            name: name.to_string(),
            currency: currency.to_string(),
            description: description.to_string(),
            category,
            aliases: Vec::new(),
            handler,
        }
    }

    pub fn alias(mut self, alias: &str) -> Self {
        self.aliases.push(alias.to_string());
        self
    }
}

/// Registry of crafting methods. Lookup is by id, alias, or currency id.
#[derive(Default, Clone)]
pub struct MethodRegistry {
    methods: Vec<MethodDef>,
}

impl MethodRegistry {
    pub fn new() -> Self {
        MethodRegistry {
            methods: Vec::new(),
        }
    }

    /// Registry pre-loaded with the built-in PoE2 method table.
    pub fn builtin() -> Self {
        crate::methods::builtin_registry()
    }

    pub fn register(&mut self, def: MethodDef) -> &mut Self {
        // Replace an existing entry with the same id (data override).
        if let Some(slot) = self.methods.iter_mut().find(|m| m.id == def.id) {
            *slot = def;
        } else {
            self.methods.push(def);
        }
        self
    }

    pub fn get(&self, id: &str) -> Option<&MethodDef> {
        self.methods
            .iter()
            .find(|m| m.id == id || m.currency == id || m.aliases.iter().any(|a| a == id))
    }

    pub fn require(&self, id: &str) -> Result<&MethodDef, CraftError> {
        self.get(id).ok_or_else(|| CraftError::UnknownMethod(id.to_string()))
    }

    pub fn contains(&self, id: &str) -> bool {
        self.get(id).is_some()
    }

    pub fn methods(&self) -> &[MethodDef] {
        &self.methods
    }

    pub fn method_ids(&self) -> Vec<&str> {
        self.methods.iter().map(|m| m.id.as_str()).collect()
    }

    /// Chaos-equivalent cost of a method, from its currency definition.
    pub fn cost_of(&self, id: &str, data: &GameData) -> f64 {
        match self.get(id) {
            Some(def) => resolve_cost(data, &def.currency),
            None => 0.0,
        }
    }

    /// Apply a method by id. Fills `method`, `currency`, `cost` and `seed` on
    /// the returned outcome.
    pub fn apply(
        &self,
        method_id: &str,
        item: &Item,
        params: &Params,
        data: &GameData,
    ) -> Result<CraftOutcome, CraftError> {
        let def = self.require(method_id)?;
        let mut eff = params.clone();
        let seed = eff.seed.unwrap_or(0);
        eff.seed = Some(seed);
        let mut outcome = (def.handler)(item, &eff, data)?;
        outcome.method = def.id.clone();
        outcome.currency = def.currency.clone();
        outcome.cost = resolve_cost(data, &def.currency);
        outcome.seed = seed;
        Ok(outcome)
    }
}

/// Resolve a currency's chaos-equivalent from the dataset (0.0 if unknown).
pub fn resolve_cost(data: &GameData, currency: &str) -> f64 {
    data.currencies
        .iter()
        .find(|c| c.id == currency)
        .and_then(|c| c.chaos_equivalent)
        .unwrap_or(0.0)
}

/// History entry: the exact item state before a committed method plus the
/// outcome that was produced.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub item_before: Item,
    pub outcome: CraftOutcome,
    pub params: Params,
}

/// Interactive emulator state: wraps an [`Item`] and an undo history stack.
#[derive(Clone)]
pub struct EmulatorState<'a> {
    pub item: Item,
    pub registry: &'a MethodRegistry,
    pub data: &'a GameData,
    history: Vec<Snapshot>,
    base_seed: u64,
    step: u64,
}

impl<'a> EmulatorState<'a> {
    pub fn new(item: Item, registry: &'a MethodRegistry, data: &'a GameData) -> Self {
        EmulatorState {
            item,
            registry,
            data,
            history: Vec::new(),
            base_seed: 0,
            step: 0,
        }
    }

    /// Deterministic emulator: method `k` uses `mix_seed(base_seed, k)` unless
    /// the caller supplies `Params::seed`.
    pub fn with_seed(
        item: Item,
        registry: &'a MethodRegistry,
        data: &'a GameData,
        base_seed: u64,
    ) -> Self {
        let mut s = Self::new(item, registry, data);
        s.base_seed = base_seed;
        s
    }

    /// Apply a method. On error the state (item + history) is untouched.
    pub fn apply(&mut self, method_id: &str, params: &Params) -> Result<CraftOutcome, CraftError> {
        let mut eff = params.clone();
        if eff.seed.is_none() {
            eff.seed = Some(mix_seed(self.base_seed, self.step));
        }
        let outcome = self.registry.apply(method_id, &self.item, &eff, self.data)?;
        let before = self.item.clone();
        self.history.push(Snapshot {
            item_before: before,
            outcome: outcome.clone(),
            params: eff,
        });
        self.item = outcome.item.clone();
        self.step = self.step.wrapping_add(1);
        Ok(outcome)
    }

    pub fn can_undo(&self) -> bool {
        !self.history.is_empty()
    }

    pub fn history(&self) -> &[Snapshot] {
        &self.history
    }

    pub fn history_len(&self) -> usize {
        self.history.len()
    }

    /// Undo the most recent method, restoring the exact prior item state.
    /// Returns the restored item, or `None` if there is nothing to undo.
    pub fn undo(&mut self) -> Option<&Item> {
        let snap = self.history.pop()?;
        self.item = snap.item_before;
        Some(&self.item)
    }

    /// Total chaos-equivalent cost of all committed (not undone) steps.
    pub fn cost_so_far(&self) -> f64 {
        self.history.iter().map(|s| s.outcome.cost).sum()
    }

    /// Replace the item and clear the history.
    pub fn reset(&mut self, item: Item) {
        self.item = item;
        self.history.clear();
        self.step = 0;
    }
}
