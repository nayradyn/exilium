# Exiled Exchange RS — Project Blueprint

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
| F1 | Hotkey-driven: Ctrl+D price check, Ctrl+Alt+D sticky overlay | `x2-game` global hotkey registry (rdev), configurable in settings |
| F2 | Reads hovered item from game memory (libgame) | `x2-game` `GameReader` trait; Windows impl via `read-process-memory`; graceful fallback to clipboard/link parsing |
| F3 | Item link / tooltip text parsing (chat paste, clipboard) | `x2-game` parser: item links + tooltip text → `Item` model |
| F4 | Official PoE2 trade-site search (type filters, stat filters w/ min-max, groups: And / Count / Weighted Sum, rarity, ilvl, quality, seller status, price currency, sort by price) | `x2-trade` GraphQL client + query builder mirroring the trade API schema |
| F5 | Pseudo-stats (e.g. 3 resist mods folded into one total-res filter) | `x2-trade`/`x2-data` pseudo-stat folding layer |
| F6 | Price results UI: listings, currency conversion (Chaos/Exalted/Divine equivalents), whisper seller, buyout/travel-to-hideout hints | `x2-ui` results pane; deep-links (`poe2:trade/...`) where possible |
| F7 | Market intelligence: price history, watchlist, alerts | `x2-trade` history polling (poe.ninja-style sources) + `x2-ui` watchlist; alerts as background notifier |
| F8 | Quick actions: wiki lookup (Alt+W), hideout (F5), widget overlay (Shift+Space) | `x2-ui` hotkey actions; wiki URL builder; hideout via game API endpoint when reachable |
| F9 | Multi-language client support | `x2-data` locale table for stat names; `x2-game` language sniffing |
| F10 | Saved/shareable searches, presets, item filters (never-miss alerts for loot filters) | `x2-ui` query library JSON; loot-alert module (optional) |

## 2. Crafting module (CoE2 parity) — opt-in per build & per item

Enabled by cargo feature `crafting`. UI: when the price-check overlay is open for a
**rare/magic item**, a "Crafting" tab appears pre-filled with the item's base type.

| # | CoE2 feature | Our plan |
|---|---|---|
| C1 | Calculator: requirement groups (and/or/not), open prefix/suffix as requirement, odds per attempt, expected cost | `x2-craft::calculator` |
| C2 | Mod pools: browse mods by base + ilvl with weights, tiers, tags | `x2-data` pool tables + `x2-craft` pool resolver |
| C3 | Emulator: create item, apply currencies exactly as in game, undo history, edit props/mods/sockets/flags | `x2-craft::emulator` (state machine over `Item`) |
| C4 | Simulator: flowchart routes, multiple paths between steps, mass trials, avg cost + outcome distribution, price breakdown w/ user-set base cost | `x2-craft::simulator` (DAG runner + `rand` seeded trials) |
| C5 | PoE2 crafting methods: normal/magic/rare generation, Armourer's Scrap, Artificer's Orb, Blacksmith's Whetstone, Architect's Orb, Vaal Infusers, Blazing/Chilling/Crackling/Void Flux, Distilled Emotions, Altered Collarbone, Ancient Infuser, Sacred Orb, Harvest augment/reforge, Bestiary conversions, Tainted currencies, Glyphic + Bloodstained Fossils, Allflame crafting | `x2-craft::methods` registry — each method = pure fn `(Item, inputs) -> Result<ItemChanges>`; data-driven so new orbs are data, not code |
| C6 | Special bases & runes: triple-attribute bases, gloam/tenebrous/dusk/penumbra amulets/rings, distorted amulet, rune mod pools (Chronomancy, Marksman, Destruction, Soul…), strongboxes, Grasping Mail | `x2-data` base/rune tables |
| C7 | Item visual output (classic/advanced toggle), mod names ("of the brute"), wiki links, pinned methods, requirements breakdown view | `x2-ui` craft panels |

## 3. Architecture — cargo workspace

```
exiled-exchange-rs/
  Cargo.toml            # workspace
  crates/
    data/    x2-data     # item/base/affix/tier/weight/currency/locale models + loaders
    craft/   x2-craft    # calculator, emulator, simulator, method registry (feature: methods)
    trade/   x2-trade    # trade API client, query builder, pseudo-stats, price history
    game/    x2-game     # hotkeys, window detect, GameReader trait, link/tooltip parser
    ui/      x2-ui       # egui overlay: price check, crafting tab, widgets, settings
    app/     x2 (bin)    # wiring, config, hotkey registry, orchestration; feature = crafting
```

Dependency direction (acyclic): `data ← craft`, `data ← trade`, `data ← game`,
`{craft, trade, game} ← ui ← app`.

### Core shared types (defined in `x2-data`, everyone codes against these)

```rust
Item { base: BaseId, ilvl: u16, rarity: Rarity, sockets: Vec<Socket>,
       mods: Vec<ModRoll>, flags: ItemFlags }        // corrupted, influenced, etc.
ModRoll { stat: StatId, value: f64, tier: Option<u8> }
Rarity  { Normal, Magic, Rare, Unique, Currency, Gem }
// Query side (x2-trade):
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

1. **P1 skeleton** — workspace, `x2-data` schema + seed data, CLI `x2 inspect <link>` parses an item link and prints the model. *(agents A+B)*
2. **P2 trade** — `x2-trade` client + query builder; CLI `x2 search "..."` returns listings. *(agent C)*
3. **P3 craft** — `x2-craft` calculator/emulator/simulator with unit-tested odds math. *(agent B)*
4. **P4 game hooks** — hotkeys, window detection, clipboard parsing, GameReader trait. *(agent D)*
5. **P5 overlay** — egui UI: price window, crafting tab, settings, widgets overlay. *(agent E)*
6. **P6 polish** — price history/watchlist/alerts, i18n, packaging (single binary, installer). *(integration)*

## 6. Conventions

- Rust stable, minimal deps. No `unsafe` outside `x2-game`'s reader module.
- Errors: `thiserror` in libs, any `Result` surfaced to UI, never panic in UI thread.
- All RNG in craft: seeded (`rand::SeedableRng`, PCG32) → reproducible simulations.
- Tests per crate; craft odds math must have golden-value tests vs hand-computed cases.
- Config: `%APPDATA%/exiled-exchange-rs/config.json` (serde, defaults baked in).

## 7. Status (as of 2026-12-22)

Cargo workspace at the repo root; `cargo test --workspace` → 218 tests, 0 failures, 0 warnings.

| crate | state |
|---|---|
| `x2-data` | done: loader + 82 bases / 70 mods (458 tiers) / 42 currencies / 70 locales, 12 tests |
| `x2-craft` | done: calculator (exact slam DP), emulator (undo), simulator (seeded), 40+ methods, 30 tests |
| `x2-trade` | done: live-verified `api/trade2` client, query builder, pseudo-stats, price math, history seam, 44 tests |
| `x2-game` | done: parsers (Ctrl+C / tooltip / advanced), hotkey registry, reader trait + memory stub, 32 tests |
| `x2-ui` | done: price check, settings, widgets, crafting tab (feature `crafting`), app state machine, 66 / 83 tests |
| `x2` app | done: GUI shell + CLI (`inspect`, `stats`, `methods`, `craft`, `search`, `config`), 17 tests |

Verified live: `x2 search` against the official PoE2 trade API returns real listings with
seller/price/status/whisper; `x2 craft` applies real methods against the seed mod pool.

Known gaps (by design, documented in README): memory-based hover capture is a stub
behind `GameReader` (clipboard fallback works); price history/watchlist/alerts are seams;
hideout travel unsupported; trade calls are synchronous on the UI thread; crafting cost
estimates are 0 where seed data lacks a chaos-equivalent price.

Experimental: `feat/pob-gear-planner` branch (worktree `/root/exiled-exchange-rs-planner`)
holds `x2-planner` — PoB-lite build model, stat calc, verdict, weighted upgrade search,
PoB2 import, CLI demo; kept separate on purpose.