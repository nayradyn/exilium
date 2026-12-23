//! Built-in PoE2 crafting methods and the data-driven [`MethodRegistry`].
//!
//! # Verified PoE2 rules (vs. Craft of Exile / PoE1 expectations)
//!
//! - **Transmute** — normal -> magic, rolls exactly 1 modifier.
//! - **Augmentation** — magic item: adds 1 modifier while a prefix/suffix slot
//!   is open (magic cap is 1 prefix + 1 suffix).
//! - **Alchemy** — normal -> rare with 4 modifiers (PoE2 Orb of Alchemy;
//!   overridable with `Params::amount`, clamped to the 3+3 rare cap).
//! - **Regal** — magic -> rare, adds 1 modifier.
//! - **Exalted** — rare, adds 1 modifier (rare cap 3 prefixes + 3 suffixes).
//! - **Chaos** — PoE2 chaos does *not* reroll everything (that was PoE1): it
//!   removes one random modifier and adds one new random modifier.
//!   `chaos_reroll` keeps the legacy full-reroll behavior as a separate entry.
//! - **Annulment** — exists in PoE2: removes one random modifier.
//! - **Armourer's Scrap** — quality -> *quality*, not sockets: +5% quality on
//!   armour (cap 20). Socket creation is **Artificer's Orb**'s job.
//! - **Blacksmith's Whetstone** — +5% quality on weapons (cap 20).
//! - **Artificer's Orb** — adds one socket (cap: base sockets when known,
//!   otherwise 2, overridable with `Params::amount`).
//! - **Divine** — rerolls existing mod *values* within their tier ranges.
//! - **Harvest reforge/augment** — functional stubs restricted by `tag`.
//! - **Fossils** — weight-rule modifiers (see [`fossil_preset`]); preset
//!   weights are placeholders until real fossil tables land in `exilium-data`.
//! - Advanced orbs (Architect's Orb, fluxes, tainted currencies, Allflames,
//!   Bestiary, ...) are registered as *stub* entries that return
//!   [`CraftError::Unsupported`] — new orbs are data, not code.
//!
//! Corrupted items reject every mod/quality/socket method here.

use exilium_data::{GameData, Item, ItemFlags, ModRoll, Rarity, Socket, SocketColor};

use crate::emulator::{CraftOutcome, ItemChange, MethodCategory, MethodDef, MethodRegistry, Params};
use crate::pool::{open_slots, FossilRule, ModPool, PoolOptions, PoolRules};
use crate::rng::Pcg32;
use crate::CraftError;

/// Placeholder fossil weight presets. Real fossil behavior (tag blocking,
/// implicit corruption, etc.) will come from `exilium-data` tables; these entries
/// only multiply the weights of mods carrying the matching tag.
pub fn fossil_preset(id: &str) -> Option<Vec<FossilRule>> {
    match id {
        "glyphic" => Some(vec![FossilRule::tag("glyphic", 4.0)]),
        "bloodstained" => Some(vec![FossilRule::tag("bloodstained", 4.0)]),
        _ => None,
    }
}

fn rng_for(params: &Params) -> Pcg32 {
    Pcg32::seed_from_u64(params.seed.unwrap_or(0))
}

fn pool_options(params: &Params) -> PoolOptions {
    let mut fossils = Vec::new();
    if let Some(id) = &params.fossil_id {
        if let Some(rules) = fossil_preset(id) {
            fossils.extend(rules);
        }
    }
    fossils.extend(params.fossil_rules.iter().cloned());
    PoolOptions {
        required_tag: params.tag.clone(),
        excluded_tags: Vec::new(),
        fossils,
        forced_stat: params.stat.clone(),
        max_tier: params.max_tier,
        ignore_existing: false,
        ignore_ilvl: false,
    }
}

fn ensure_not_corrupted(item: &Item, method: &str) -> Result<(), CraftError> {
    if item.flags.corrupted {
        return Err(CraftError::InvalidState {
            method: method.to_string(),
            reason: "corrupted items cannot be modified".to_string(),
        });
    }
    Ok(())
}

fn outcome(params: &Params, changes: Vec<ItemChange>, item: Item) -> CraftOutcome {
    CraftOutcome {
        method: String::new(),
        currency: String::new(),
        cost: 0.0,
        seed: params.seed.unwrap_or(0),
        changes,
        item,
    }
}

/// Roll one modifier onto `item` (slot + pool + weights + tier rules) and
/// record it as a change.
fn add_one_mod(
    item: &mut Item,
    changes: &mut Vec<ItemChange>,
    data: &GameData,
    rng: &mut Pcg32,
    params: &Params,
    method: &str,
) -> Result<ModRoll, CraftError> {
    let open = open_slots(data, item);
    if open.total() == 0 {
        return Err(CraftError::InvalidState {
            method: method.to_string(),
            reason: "no open prefix or suffix slot".to_string(),
        });
    }
    let opts = pool_options(params);
    let pool = ModPool::for_item(data, item, &opts, &PoolRules::default());
    if pool.entries.is_empty() {
        let reason = match (&params.tag, &params.stat) {
            (Some(t), _) => format!("no modifiers with tag '{t}' fit the item"),
            (None, Some(s)) => format!("stat '{s}' has no eligible tier for this item"),
            _ => "pool exhausted: every eligible modifier is already present".to_string(),
        };
        return Err(CraftError::NoEligibleMods {
            method: method.to_string(),
            reason,
        });
    }
    let entry = pool.sample(rng).ok_or_else(|| CraftError::NoEligibleMods {
        method: method.to_string(),
        reason: "could not sample a modifier".to_string(),
    })?;
    let value = rng.roll_value(entry.min, entry.max);
    let roll = ModRoll {
        stat: entry.stat.clone(),
        value,
        tier: Some(entry.tier),
        name: None,
        crafted: false,
    };
    item.mods.push(roll.clone());
    changes.push(ItemChange::ModAdded { roll: roll.clone() });
    Ok(roll)
}

/// Remove every mod, then add `count` fresh ones (full reroll core).
fn reroll_mods(
    item: &mut Item,
    changes: &mut Vec<ItemChange>,
    data: &GameData,
    rng: &mut Pcg32,
    params: &Params,
    method: &str,
    count: usize,
) -> Result<(), CraftError> {
    let old = std::mem::take(&mut item.mods);
    for (index, roll) in old.into_iter().enumerate() {
        changes.push(ItemChange::ModRemoved { index, roll });
    }
    for _ in 0..count {
        add_one_mod(item, changes, data, rng, params, method)?;
    }
    Ok(())
}

fn require_rarity(item: &Item, method: &str, allowed: &[Rarity]) -> Result<(), CraftError> {
    if !allowed.contains(&item.rarity) {
        return Err(CraftError::InvalidState {
            method: method.to_string(),
            reason: format!(
                "requires item rarity in {:?}, found {:?}",
                allowed, item.rarity
            ),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Rarity / mod methods
// ---------------------------------------------------------------------------

/// Orb of Transmutation: normal -> magic with 1 modifier.
pub fn transmute(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "transmute";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Normal])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    next.rarity = Rarity::Magic;
    changes.push(ItemChange::Rarity {
        from: item.rarity,
        to: Rarity::Magic,
    });
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Orb of Augmentation: magic item, adds 1 modifier while a slot is open.
pub fn augment(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "augment";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Orb of Alchemy: normal -> rare with 4 modifiers (default).
pub fn alchemy(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "alchemy";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Normal])?;
    let count = params.amount.unwrap_or(4).max(1).min(6) as usize;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    next.rarity = Rarity::Rare;
    changes.push(ItemChange::Rarity {
        from: item.rarity,
        to: Rarity::Rare,
    });
    for _ in 0..count {
        add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    }
    Ok(outcome(params, changes, next))
}

/// Regal Orb: magic -> rare, adds 1 modifier.
pub fn regal(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "regal";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    next.rarity = Rarity::Rare;
    changes.push(ItemChange::Rarity {
        from: item.rarity,
        to: Rarity::Rare,
    });
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Exalted Orb: rare, adds 1 modifier (while a slot is open).
pub fn exalted(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "exalted";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Rare])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Chaos Orb (PoE2): removes one random modifier and adds one new random
/// modifier. `Params::mods` is ignored; the mod count is preserved.
pub fn chaos(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "chaos";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Rare])?;
    if item.mods.is_empty() {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: "item has no modifiers to reroll".to_string(),
        });
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    let index = rng.range_usize(next.mods.len());
    let removed = next.mods.remove(index);
    changes.push(ItemChange::ModRemoved { index, roll: removed });
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Legacy full-reroll (PoE1-style chaos), kept as its own data entry so
/// callers can opt in explicitly.
pub fn chaos_reroll(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "chaos_reroll";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Rare, Rarity::Magic])?;
    let count = params
        .mods
        .map(|c| c.max(1).min(6) as usize)
        .unwrap_or_else(|| item.mods.len().clamp(1, 6));
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    reroll_mods(&mut next, &mut changes, data, &mut rng, params, M, count)?;
    Ok(outcome(params, changes, next))
}

/// Orb of Annulment (exists in PoE2): removes one random modifier.
pub fn annul(item: &Item, params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "annul";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    if item.mods.is_empty() {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: "item has no modifiers to remove".to_string(),
        });
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    let index = rng.range_usize(next.mods.len());
    let removed = next.mods.remove(index);
    changes.push(ItemChange::ModRemoved { index, roll: removed });
    Ok(outcome(params, changes, next))
}

/// Orb of Scouring: magic/rare -> normal, all modifiers removed (utility).
pub fn scour(item: &Item, params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "scour";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    next.rarity = Rarity::Normal;
    changes.push(ItemChange::Rarity {
        from: item.rarity,
        to: Rarity::Normal,
    });
    for (index, roll) in std::mem::take(&mut next.mods).into_iter().enumerate() {
        changes.push(ItemChange::ModRemoved { index, roll });
    }
    Ok(outcome(params, changes, next))
}

/// Divine Orb: rerolls the *values* of existing modifiers within their tier
/// ranges (tiers themselves never change).
pub fn divine(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "divine";
    ensure_not_corrupted(item, M)?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    for (index, roll) in next.mods.iter_mut().enumerate() {
        let Some(def) = data.find_mod(&roll.stat) else { continue };
        let Some(tier) = roll.tier.and_then(|t| def.tiers.iter().find(|x| x.tier == t)) else {
            continue;
        };
        let old = roll.clone();
        let new_value = rng.roll_value(tier.min, tier.max);
        if (new_value - old.value).abs() > f64::EPSILON {
            roll.value = new_value;
            changes.push(ItemChange::ModChanged {
                index,
                from: old,
                to: roll.clone(),
            });
        }
    }
    Ok(outcome(params, changes, next))
}

// ---------------------------------------------------------------------------
// Quality / socket / corruption methods
// ---------------------------------------------------------------------------

/// Quality methods: Armourer's Scrap (armour) and Blacksmith's Whetstone
/// (weapons) add `Params::amount` (default 5) quality up to the cap
/// (`Params::quality_cap`, default 20). Verified PoE2 behavior: these are
/// quality currencies — socket creation belongs to Artificer's Orb.
fn quality(item: &Item, params: &Params, method: &str) -> Result<CraftOutcome, CraftError> {
    ensure_not_corrupted(item, method)?;
    let cap = params.quality_cap.unwrap_or(20);
    let increment = params.amount.unwrap_or(5) as i64;
    if item.quality as i64 >= cap as i64 {
        return Err(CraftError::InvalidState {
            method: method.to_string(),
            reason: format!("quality already at cap {cap}"),
        });
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let to = (item.quality as i64 + increment).clamp(0, cap as i64) as u8;
    changes.push(ItemChange::Quality {
        from: item.quality,
        to,
    });
    next.quality = to;
    Ok(outcome(params, changes, next))
}

/// Armourer's Scrap: +quality on armour (default +5, cap 20).
pub fn armourers_scrap(item: &Item, params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
    quality(item, params, "armourers_scrap")
}

/// Blacksmith's Whetstone: +quality on weapons (default +5, cap 20).
pub fn blacksmiths_whetstone(item: &Item, params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
    quality(item, params, "blacksmiths_whetstone")
}

/// Artificer's Orb: adds one socket. Socket cap comes from the base type's
/// sockets when known, else 2; `Params::amount` overrides the cap.
pub fn artificers_orb(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "artificers_orb";
    ensure_not_corrupted(item, M)?;
    let base_cap = data
        .find_base(&item.base)
        .map(|b| b.sockets.iter().map(|g| g.len()).sum::<usize>())
        .filter(|n| *n > 0)
        .unwrap_or(2);
    let cap = params.amount.map(|a| a as usize).unwrap_or(base_cap);
    let current: usize = item.sockets.iter().map(|g| g.len()).sum();
    if current >= cap {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: format!("no room for another socket (cap {cap})"),
        });
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let from = item.sockets.clone();
    let socket = Socket {
        color: SocketColor::White,
        meta: None,
    };
    if let Some(last) = next.sockets.last_mut() {
        last.push(socket);
    } else {
        next.sockets.push(vec![socket]);
    }
    changes.push(ItemChange::Sockets {
        from,
        to: next.sockets.clone(),
    });
    Ok(outcome(params, changes, next))
}

/// Vaal Orb: corrupts the item. Only the corruption flag is modeled here —
/// the shared `Item` contract has no per-mod corruption slot, and other Vaal
/// outcomes (implicit swaps, quality, socket luck) are data-dependent.
pub fn vaal(item: &Item, params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "vaal";
    if item.flags.corrupted {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: "item is already corrupted".to_string(),
        });
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let from = item.flags.clone();
    next.flags.corrupted = true;
    changes.push(ItemChange::Flags {
        from,
        to: next.flags.clone(),
    });
    Ok(outcome(params, changes, next))
}

/// Fracturing Orb: marks the rare item as fractured. `ModRoll` has no
/// per-mod fractured field in the shared contract, so this is flag-level.
pub fn fracture(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "fracture";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Rare])?;
    if item.flags.fractured {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: "item is already fractured".to_string(),
        });
    }
    if item.mods.is_empty() {
        return Err(CraftError::InvalidState {
            method: M.to_string(),
            reason: "fracturing requires a rare item with modifiers".to_string(),
        });
    }
    let _ = data;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let from: ItemFlags = item.flags.clone();
    next.flags.fractured = true;
    changes.push(ItemChange::Flags {
        from,
        to: next.flags.clone(),
    });
    Ok(outcome(params, changes, next))
}

// ---------------------------------------------------------------------------
// Harvest / fossil (functional stubs)
// ---------------------------------------------------------------------------

/// Harvest reforge (stub): rerolls all modifiers restricted to one tag.
pub fn harvest_reforge(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "harvest_reforge";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    let tag = params
        .tag
        .clone()
        .ok_or_else(|| CraftError::MissingParam("tag".to_string()))?;
    let count = params
        .mods
        .map(|c| c.max(1).min(6) as usize)
        .unwrap_or_else(|| item.mods.len().clamp(1, 6));
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    reroll_mods(&mut next, &mut changes, data, &mut rng, params, M, count)?;
    let _ = tag; // tag flows through params.tag -> PoolOptions.required_tag
    Ok(outcome(params, changes, next))
}

/// Harvest augment (stub): adds 1 modifier restricted to one tag.
pub fn harvest_augment(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "harvest_augment";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    if params.tag.is_none() {
        return Err(CraftError::MissingParam("tag".to_string()));
    }
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Fossil augment: adds 1 modifier with fossil weight rules applied.
pub fn fossil_augment(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "fossil_augment";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    add_one_mod(&mut next, &mut changes, data, &mut rng, params, M)?;
    Ok(outcome(params, changes, next))
}

/// Fossil reforge: rerolls all modifiers with fossil weight rules applied.
pub fn fossil_reforge(item: &Item, params: &Params, data: &GameData) -> Result<CraftOutcome, CraftError> {
    const M: &str = "fossil_reforge";
    ensure_not_corrupted(item, M)?;
    require_rarity(item, M, &[Rarity::Magic, Rarity::Rare])?;
    let count = params
        .mods
        .map(|c| c.max(1).min(6) as usize)
        .unwrap_or_else(|| item.mods.len().clamp(1, 6));
    let mut next = item.clone();
    let mut changes = Vec::new();
    let mut rng = rng_for(params);
    reroll_mods(&mut next, &mut changes, data, &mut rng, params, M, count)?;
    Ok(outcome(params, changes, next))
}

// ---------------------------------------------------------------------------
// Stubs (registered, return Unsupported)
// ---------------------------------------------------------------------------

fn stub(id: &str, detail: &str) -> Result<CraftOutcome, CraftError> {
    Err(CraftError::Unsupported {
        method: id.to_string(),
        detail: detail.to_string(),
    })
}

macro_rules! stub_fn {
    ($name:ident, $id:literal, $detail:literal) => {
        pub fn $name(_item: &Item, _params: &Params, _data: &GameData) -> Result<CraftOutcome, CraftError> {
            stub($id, $detail)
        }
    };
}

stub_fn!(architects_orb, "architects_orb", "requires map/sockets + Architect mod pools (pending exilium-data tables)");
stub_fn!(vaal_infuser, "vaal_infuser", "Vaal infusers target specific bases (pending base tables)");
stub_fn!(blazing_flux, "blazing_flux", "elemental flux reroll rules pending data tables");
stub_fn!(chilling_flux, "chilling_flux", "elemental flux reroll rules pending data tables");
stub_fn!(crackling_flux, "crackling_flux", "elemental flux reroll rules pending data tables");
stub_fn!(void_flux, "void_flux", "elemental flux reroll rules pending data tables");
stub_fn!(distilled_emotion, "distilled_emotion", "Distilled Emotion pools pending data tables");
stub_fn!(altered_collarbone, "altered_collarbone", "Altered Collarbone conversion pending data tables");
stub_fn!(ancient_infuser, "ancient_infuser", "Ancient Infuser behavior pending data tables");
stub_fn!(sacred_orb, "sacred_orb", "Sacred Orb behavior pending data tables");
stub_fn!(bestiary_conversion, "bestiary_conversion", "Bestiary conversions pending data tables");
stub_fn!(tainted_exalted, "tainted_exalted", "Tainted Exalted (unpredictable rare mods) pending data tables");
stub_fn!(tainted_chaos, "tainted_chaos", "Tainted Chaos behavior pending data tables");
stub_fn!(allflame, "allflame", "Allflame crafting effects pending data tables");

// ---------------------------------------------------------------------------
// Registry
// ---------------------------------------------------------------------------

/// The built-in method table. New orbs = add a [`MethodDef`] here (or register
/// one at runtime); no engine code changes are needed.
pub fn builtin_registry() -> MethodRegistry {
    let mut reg = MethodRegistry::new();
    reg.register(
        MethodDef::new(
            "transmute",
            "Orb of Transmutation",
            "transmutation",
            MethodCategory::Conversion,
            "Normal -> Magic, rolls 1 modifier.",
            transmute,
        )
        .alias("orb_of_transmutation"),
    );
    reg.register(
        MethodDef::new(
            "augment",
            "Orb of Augmentation",
            "augmentation",
            MethodCategory::AddMod,
            "Magic item: adds 1 modifier while a slot is open.",
            augment,
        )
        .alias("augmentation"),
    );
    reg.register(
        MethodDef::new(
            "alchemy",
            "Orb of Alchemy",
            "alchemy",
            MethodCategory::Conversion,
            "Normal -> Rare with 4 modifiers (PoE2 rules).",
            alchemy,
        )
        .alias("orb_of_alchemy"),
    );
    reg.register(
        MethodDef::new(
            "regal",
            "Regal Orb",
            "regal",
            MethodCategory::Conversion,
            "Magic -> Rare, adds 1 modifier.",
            regal,
        )
        .alias("regal_orb"),
    );
    reg.register(
        MethodDef::new(
            "exalted",
            "Exalted Orb",
            "exalted",
            MethodCategory::AddMod,
            "Rare: adds 1 random modifier.",
            exalted,
        )
        .alias("exalt")
        .alias("exalted_orb"),
    );
    reg.register(
        MethodDef::new(
            "chaos",
            "Chaos Orb",
            "chaos",
            MethodCategory::Reroll,
            "PoE2: removes 1 random modifier, adds 1 new random modifier.",
            chaos,
        )
        .alias("chaos_orb"),
    );
    reg.register(
        MethodDef::new(
            "chaos_reroll",
            "Chaos Orb (full reroll)",
            "chaos",
            MethodCategory::Reroll,
            "Legacy PoE1-style: rerolls every modifier. Opt-in entry.",
            chaos_reroll,
        ),
    );
    reg.register(
        MethodDef::new(
            "annul",
            "Orb of Annulment",
            "annulment",
            MethodCategory::RemoveMod,
            "Removes 1 random modifier (exists in PoE2).",
            annul,
        )
        .alias("annulment")
        .alias("orb_of_annulment"),
    );
    reg.register(
        MethodDef::new(
            "scour",
            "Orb of Scouring",
            "scouring",
            MethodCategory::Conversion,
            "Magic/Rare -> Normal, removes all modifiers.",
            scour,
        )
        .alias("scouring")
        .alias("orb_of_scouring"),
    );
    reg.register(
        MethodDef::new(
            "divine",
            "Divine Orb",
            "divine",
            MethodCategory::Special,
            "Rerolls modifier values within their tier ranges.",
            divine,
        )
        .alias("divine_orb"),
    );
    reg.register(
        MethodDef::new(
            "armourers_scrap",
            "Armourer's Scrap",
            "armourers_scrap",
            MethodCategory::Quality,
            "Armour: +5% quality (cap 20). Verified: quality, not sockets.",
            armourers_scrap,
        )
        .alias("armourer_scrap")
        .alias("armourers"),
    );
    reg.register(
        MethodDef::new(
            "blacksmiths_whetstone",
            "Blacksmith's Whetstone",
            "blacksmiths_whetstone",
            MethodCategory::Quality,
            "Weapons: +5% quality (cap 20).",
            blacksmiths_whetstone,
        )
        .alias("blacksmith_whetstone")
        .alias("whetstone"),
    );
    reg.register(
        MethodDef::new(
            "artificers_orb",
            "Artificer's Orb",
            "artificers_orb",
            MethodCategory::Socket,
            "Adds 1 socket (cap: base sockets, else 2).",
            artificers_orb,
        )
        .alias("artificer")
        .alias("artificer_orb"),
    );
    reg.register(
        MethodDef::new(
            "vaal",
            "Vaal Orb",
            "vaal",
            MethodCategory::Corruption,
            "Corrupts the item (flag-level; deeper Vaal outcomes are data-driven).",
            vaal,
        )
        .alias("vaal_orb"),
    );
    reg.register(
        MethodDef::new(
            "fracture",
            "Fracturing Orb",
            "fracturing",
            MethodCategory::Special,
            "Marks a rare item as fractured (flag-level).",
            fracture,
        ),
    );
    reg.register(
        MethodDef::new(
            "harvest_reforge",
            "Harvest: Reforge",
            "harvest",
            MethodCategory::Reroll,
            "Stub: rerolls all modifiers restricted to one tag.",
            harvest_reforge,
        ),
    );
    reg.register(
        MethodDef::new(
            "harvest_augment",
            "Harvest: Augment",
            "harvest",
            MethodCategory::AddMod,
            "Stub: adds 1 modifier restricted to one tag.",
            harvest_augment,
        ),
    );
    reg.register(
        MethodDef::new(
            "fossil_augment",
            "Fossil: Augment",
            "fossil",
            MethodCategory::AddMod,
            "Adds 1 modifier with fossil weight rules applied.",
            fossil_augment,
        ),
    );
    reg.register(
        MethodDef::new(
            "fossil_reforge",
            "Fossil: Reforge",
            "fossil",
            MethodCategory::Reroll,
            "Rerolls all modifiers with fossil weight rules applied.",
            fossil_reforge,
        ),
    );
    // Stubs: registered so the UI can list them; they return Unsupported.
    let stub_ids: &[(&str, &str, MethodCategory)] = &[
        ("architects_orb", "Architect's Orb", MethodCategory::Special),
        ("vaal_infuser", "Vaal Infuser", MethodCategory::Special),
        ("blazing_flux", "Blazing Flux", MethodCategory::Special),
        ("chilling_flux", "Chilling Flux", MethodCategory::Special),
        ("crackling_flux", "Crackling Flux", MethodCategory::Special),
        ("void_flux", "Void Flux", MethodCategory::Special),
        ("distilled_emotion", "Distilled Emotion", MethodCategory::Special),
        ("altered_collarbone", "Altered Collarbone", MethodCategory::Special),
        ("ancient_infuser", "Ancient Infuser", MethodCategory::Special),
        ("sacred_orb", "Sacred Orb", MethodCategory::Special),
        ("bestiary_conversion", "Bestiary Conversion", MethodCategory::Special),
        ("tainted_exalted", "Tainted Exalted", MethodCategory::Special),
        ("tainted_chaos", "Tainted Chaos", MethodCategory::Special),
        ("allflame", "Allflame", MethodCategory::Special),
    ];
    for (id, name, category) in stub_ids {
        let detail = match *id {
            "architects_orb" => "requires map/sockets + Architect mod pools (pending exilium-data tables)",
            "vaal_infuser" => "Vaal infusers target specific bases (pending base tables)",
            "blazing_flux" | "chilling_flux" | "crackling_flux" | "void_flux" => {
                "elemental flux reroll rules pending data tables"
            }
            "distilled_emotion" => "Distilled Emotion pools pending data tables",
            "altered_collarbone" => "Altered Collarbone conversion pending data tables",
            "ancient_infuser" => "Ancient Infuser behavior pending data tables",
            "sacred_orb" => "Sacred Orb behavior pending data tables",
            "bestiary_conversion" => "Bestiary conversions pending data tables",
            "tainted_exalted" => "Tainted Exalted (unpredictable rare mods) pending data tables",
            "tainted_chaos" => "Tainted Chaos behavior pending data tables",
            _ => "Allflame crafting effects pending data tables",
        };
        reg.register(MethodDef::new(
            id,
            name,
            id,
            *category,
            detail,
            make_stub(*id),
        ));
    }
    reg
}

fn make_stub(id: &str) -> crate::emulator::MethodFn {
    match id {
        "architects_orb" => architects_orb,
        "vaal_infuser" => vaal_infuser,
        "blazing_flux" => blazing_flux,
        "chilling_flux" => chilling_flux,
        "crackling_flux" => crackling_flux,
        "void_flux" => void_flux,
        "distilled_emotion" => distilled_emotion,
        "altered_collarbone" => altered_collarbone,
        "ancient_infuser" => ancient_infuser,
        "sacred_orb" => sacred_orb,
        "bestiary_conversion" => bestiary_conversion,
        "tainted_exalted" => tainted_exalted,
        "tainted_chaos" => tainted_chaos,
        _ => allflame,
    }
}
