# Exilium — Project Blueprint

A lightweight, native **Rust** desktop companion for Path of Exile 2 that recreates the
full feature set of **Exiled Exchange 2 (EE2)** — the open-source PoE2 price-check overlay
(fork of Awakened PoE Trade) — and adds an **optional crafting module** ported from
**Craft of Exile 2 (CoE2)**: when an item is highlighted/hovered in game, the overlay can
offer crafting paths (calculator odds, emulator, simulator) for that exact item.

- Reference A: https://github.com/Kvan7/Exiled-Exchange-2 (MIT, TypeScript/Vue + native hooks)
- Reference B: https://beta.craftofexile.com/?game=poe2 (Calculator / Emulator / Simulator)
- Goal: single small native binary, no Electron, no runtime JS. Target < 30 MB, < 150 MB RAM.

---

## 1. Feature parity matrix (EE2)

| # | EE2 feature | Our plan |
|---|---|---|
| F1 | Hotkey-driven: Ctrl+D price check, Ctrl+Alt+D sticky overlay | `exilium-game` global hotkey registry (rdev), configurable in settings |
| F2 | Reads hovered item from game memory (libgame) | `exilium-game` `GameReader` trait; Windows impl via `read-process-memory`; graceful fallback to clipboard/link parsing |
| F3 | Item link / tooltip text parsing (chat paste, clipboard) | `exilium-game` parser: item links + tooltip text → `Item` model |
| F4 | Official PoE2 trade-site search (type filters, stat filters w/ min-max, groups: And / Count / Weighted Sum, rarity, ilvl, quality, seller status, price currency, sort by price) | `exilium-trade` GraphQL client + query builder mirroring the trade API schema |
| F5 | Pseudo-stats (e.g. 3 resist mods folded into one total-res filter) | `exilium-trade`/`exilium-data` pseudo-stat folding layer |
| F6 | Price results UI: listings, currency conversion (Chaos/Exalted/Divine equivalents), whisper seller, buyout/travel-to-hideout hints | `exilium-ui` results pane; deep-links (`poe2:trade/...`) where possible |
| F7 | Market intelligence: price history, watchlist, alerts | `exilium-trade` history polling (poe.ninja-style sources) + `exilium-ui` watchlist; alerts as background notifier |
| F8 | Quick actions: wiki lookup (Alt+W), hideout (F5), widget overlay (Shift+Space) | `exilium-ui` hotkey actions; wiki URL builder; hideout via game API endpoint when reachable |
| F9 | Multi-language client support | `exilium-data` locale table for stat names; `exilium-game` language sniffing |
| F10 | Saved/shareable searches, presets, item filters (never-miss alerts for loot filters) | `exilium-ui` query library JSON; loot-alert module (optional) |

## 2. Crafting module (CoE2 parity) — opt-in per build & per item

Enabled by cargo feature `crafting`. UI: when the price-check overlay is open for a
**rare/magic item**, a "Crafting" tab appears pre-filled with the item's base type.

| # | CoE2 feature | Our plan |
|---|---|---|
| C1 | Calculator: requirement groups (and/or/not), open prefix/suffix as requirement, odds per attempt, expected cost | `exilium-craft::calculator` |
| C2 | Mod pools: browse mods by base + ilvl with weights, tiers, tags | `exilium-data` pool tables + `exilium-craft` pool resolver |
| C3 | Emulator: create item, apply currencies exactly as in game, undo history, edit props/mods/sockets/flags | `exilium-craft::emulator` (state machine over `Item`) |
| C4 | Simulator: flowchart routes, multiple paths between steps, mass trials, avg cost + outcome distribution, price breakdown w/ user-set base cost | `exilium-craft::simulator` (DAG runner + `rand` seeded trials) |
| C5 | PoE2 crafting methods: normal/magic/rare generation, Armourer's Scrap, Artificer's Orb, Blacksmith's Whetstone, Architect's Orb, Vaal Infusers, Blazing/Chilling/Crackling/Void Flux, Distilled Emotions, Altered Collarbone, Ancient Infuser, Sacred Orb, Harvest augment/reforge, Bestiary conversions, Tainted currencies, Glyphic + Bloodstained Fossils, Allflame crafting | `exilium-craft::methods` registry — each method = pure fn `(Item, inputs) -> Result<ItemChanges>`; data-driven so new orbs are data, not code |
| C6 | Special bases & runes: triple-attribute bases, gloam/tenebrous/dusk/penumbra amulets/rings, distorted amulet, rune mod pools (Chronomancy, Marksman, Destruction, Soul…), strongboxes, Grasping Mail | `exilium-data` base/rune tables |
| C7 | Item visual output (classic/advanced toggle), mod names ("of the brute"), wiki links, pinned methods, requirements breakdown view | `exilium-ui` craft panels |

## 3. Architecture — cargo workspace

```
exilium/
  Cargo.toml            # workspace
  crates/
    data/    exilium-data     # item/base/affix/tier/weight/currency/locale models + loaders
    craft/   exilium-craft    # calculator, emulator, simulator, method registry (feature: methods)
    trade/   exilium-trade    # trade API client, query builder, pseudo-stats, price history
    game/    exilium-game     # hotkeys, window detect, GameReader trait, link/tooltip parser
    ui/      exilium-ui       # egui overlay: price check, crafting tab, widgets, settings
    app/     exilium (bin)    # wiring, config, hotkey registry, orchestration; feature = crafting
```

Dependency direction (acyclic): `data ← craft`, `data ← trade`, `data ← game`,
`{craft, trade, game} ← ui ← app`.

### Core shared types (defined in `exilium-data`, everyone codes against these)

```rust
Item { base: BaseId, ilvl: u16, rarity: Rarity, sockets: Vec<Socket>,
       mods: Vec<ModRoll>, flags: ItemFlags }        // corrupted, influenced, etc.
ModRoll { stat: StatId, value: f64, tier: Option<u8> }
Rarity  { Normal, Magic, Rare, Unique, Currency, Gem }
// Query side (exilium-trade):
StatFilter { stat: StatId, min: Option<f64>, max: Option<f64> }
StatGroup  { kind: And | Count(usize) | WeightedSum, filters: Vec<StatFilter> }
TradeQuery { name: Option<String>, category, rarity, ilvl_range, quality,
             groups: Vec<StatGroup>, status: SellerStatus, league,
             price_currency, sort }
```

### Key runtime flow

```
hotkey(Ctrl+D) → GameReader::hovered_item() ──fallback──▶ parse_clipboard()
      → Item → [trade::search(TradeQuery)] ──▶ overlay results
             └─ if feature "crafting" && rarity ∈ {Magic, Rare}
                  → craft::calculator::prefill(item) → Crafting tab
                  → emulator/simulator panels operate on cloned Item state
```

## 4. Data sources & risk notes

- **Game data (bases, affix pools, weights, tiers):** community PoE2 exports
  (poe2wiki dat dumps, poe2.ninja / poe2.dev style JSON). Pipeline crate/script converts
  to compact RON/JSON shipped with the binary. Schema is fixed first (this blueprint),
  data filled iteratively. *Risk: PoE2 file formats shift per patch — loaders stay data-driven.*
- **Trade search:** official PoE2 trade site GraphQL endpoint (same one the website and
  EE2 use). Unofficial-API risk + rate limits → client-side throttle, retry, cache.
- **Memory reading:** EE2 itself does this via a native lib; in Rust we isolate it behind
  `GameReader`. If reverse-engineering a given patch proves fragile, the app still works
  fully via clipboard/item-link parsing (F3) — degraded but functional.
- **Overlay transparency:** egui + winit transparent always-on-top window; works on
  Windows/Linux, macOS needs per-window flags (best-effort).
- ToS note: price-check tools query the public trade API read-only; no game automation,
  no packet injection. Memory *read* only.

## 5. Build phases

1. **P1 skeleton** — workspace, `exilium-data` schema + seed data, CLI `exilium inspect <link>` parses an item link and prints the model. *(agents A+B)*
2. **P2 trade** — `exilium-trade` client + query builder; CLI `exilium search "..."` returns listings. *(agent C)*
3. **P3 craft** — `exilium-craft` calculator/emulator/simulator with unit-tested odds math. *(agent B)*
4. **P4 game hooks** — hotkeys, window detection, clipboard parsing, GameReader trait. *(agent D)*
5. **P5 overlay** — egui UI: price window, crafting tab, settings, widgets overlay. *(agent E)*
6. **P6 polish** — price history/watchlist/alerts, i18n, packaging (single binary, installer). *(integration)*

## 6. Conventions

- Rust stable, minimal deps. No `unsafe` outside `exilium-game`'s reader module.
- Errors: `thiserror` in libs, any `Result` surfaced to UI, never panic in UI thread.
- All RNG in craft: seeded (`rand::SeedableRng`, PCG32) → reproducible simulations.
- Tests per crate; craft odds math must have golden-value tests vs hand-computed cases.
- Config: `%APPDATA%/exilium/config.json` (serde, defaults baked in).

## 7. Status (as of 2026-12-22)

Cargo workspace at the repo root; `cargo test --workspace` → 218 tests, 0 failures, 0 warnings.

| crate | state |
|---|---|
| `exilium-data` | done: loader + 82 bases / 70 mods (458 tiers) / 42 currencies / 70 locales, 12 tests |
| `exilium-craft` | done: calculator (exact slam DP), emulator (undo), simulator (seeded), 40+ methods, 30 tests |
| `exilium-trade` | done: live-verified `api/trade2` client, query builder, pseudo-stats, price math, history seam, 44 tests |
| `exilium-game` | done: parsers (Ctrl+C / tooltip / advanced), hotkey registry, reader trait + memory stub, 32 tests |
| `exilium-ui` | done: price check, settings, widgets, crafting tab (feature `crafting`), app state machine, 66 / 83 tests |
| `exilium` app | done: GUI shell + CLI (`inspect`, `stats`, `methods`, `craft`, `search`, `config`), 17 tests |

Verified live: `exilium search` against the official PoE2 trade API returns real listings with
seller/price/status/whisper; `exilium craft` applies real methods against the seed mod pool.

Known gaps (by design, documented in README): memory-based hover capture is a stub
behind `GameReader` (clipboard fallback works); price history/watchlist/alerts are seams;
hideout travel unsupported; trade calls are synchronous on the UI thread; crafting cost
estimates are 0 where seed data lacks a chaos-equivalent price.

Experimental: `feat/pob-gear-planner` branch (separate git worktree)
holds `exilium-planner` — PoB-lite build model, stat calc, verdict, weighted upgrade search,
PoB2 import, CLI demo; kept separate on purpose.