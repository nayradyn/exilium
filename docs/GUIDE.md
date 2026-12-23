# Exilium — Guide

A native Rust companion for **Path of Exile 2**: price checks from a global hotkey, live
trade-site search, and an optional crafting engine modelled on Craft of Exile 2. One
binary, no Electron, ~9 MB release build.

## Table of contents

1. [What it does](#what-it-does)
2. [Architecture](#architecture)
3. [Getting started](#getting-started)
4. [CLI reference](#cli-reference)
5. [Price checks and trade search](#price-checks-and-trade-search)
6. [Crafting engine](#crafting-engine)
7. [Watchlist and alerts](#watchlist-and-alerts)
8. [Configuration](#configuration)
9. [Tests](#tests)
10. [Limitations](#limitations)
11. [Experimental: build planner](#experimental-build-planner)

---

## What it does

| Feature | Crate | Notes |
|---|---|---|
| Global hotkeys (Ctrl+D price check, Ctrl+Alt+D sticky, Ctrl+O settings, Shift+Space widgets, Alt+W wiki, F5 hideout) | `exilium-game` | Rebindable; in-window fallback keys when no OS hook |
| Item capture | `exilium-game` | Clipboard parsing works today; memory-reader mechanism behind a trait |
| Trade-site search | `exilium-trade` | Official `api/trade2` client, throttled, retrying |
| Overlay UI | `exilium-ui` | egui/eframe, transparent always-on-top |
| Price checks, sticky mode, whisper copy | `exilium-ui` | Cheapest-first listing table |
| Crafting calculator / emulator / simulator | `exilium-craft` | Opt-in via the `crafting` feature |
| Watchlist + price alerts | `exilium-ui` | Background polling on the trade worker |
| Build planner (PoB-lite) | `crates/planner` (branch) | Experimental, not merged |

## Architecture

```
exilium-data  ──▶ exilium-craft ──┐
   │  └───▶ exilium-trade ──┤
   └──────▶ exilium-game ───┴──▶ exilium-ui ──▶ exilium (binary)
```

- **`exilium-data`** — the shared contract: `Item`, `ModRoll`, `ModDef`/`ModTier`, `BaseDef`,
  `CurrencyDef`, `TradeQuery`/`StatGroup`/`StatFilter`, plus a JSON seed loader
  (82 bases, 70 mods with 458 tiers, 42 currencies, 70 locale entries).
- **`exilium-craft`** — mod-pool resolution (weights, tiers, slot caps), the slam-odds dynamic
  program, the emulator (state machine with undo history) and a seeded Monte-Carlo
  simulator. Crafting methods are data-driven entries in a `MethodRegistry`, so a new orb
  is a registration, not a code change in the engine.
- **`exilium-trade`** — official trade-site client (`POST /api/trade2/search/{league}`,
  `GET /api/trade2/fetch/...`), query serialization, pseudo-stat folding, stat-id table,
  price conversion, deeplinks, price-history trait. See `crates/trade/docs/API.md` for
  captured request/response shapes.
- **`exilium-game`** — tooltip and clipboard parsers (structured `Ctrl+C`, human tooltip,
  advanced `{…}` modifier headers with tiers), hotkey registry with JSON rebinding,
  `GameReader` trait, `MemorySource` + pointer-chain resolver (mock-tested).
- **`exilium-ui`** — every window plus the app state machine (`Hidden`, `PriceCheck`, `Sticky`,
  `Settings`, `Crafting`, `Watchlist`). It never touches the network or the game directly:
  it talks to `TradeBackend`, `CraftBackend`, `GameBackend` facades.
- **`exilium` (binary)** — config, backends wiring, CLI, window launch.

**Threading.** The UI thread draws; a `TradeWorker` thread performs searches, watchlist
polls and history requests and returns results over a channel. Slow responses cannot
overwrite newer ones (each request carries a sequence number). Hotkey callbacks only push
into a channel.

## Getting started

```bash
cargo build --release -p exilium      # ~9 MB binary in target/release/exilium
./target/release/exilium              # launch the overlay
```

First price check: copy an item in game (`Ctrl+C`), then press the hotkey (or run
`exilium search item.txt` from the CLI). The overlay opens with the parsed item, the derived
trade query and the cheapest listings.

First craft: with the crafting feature built in, open a Magic/Rare item in the overlay and
switch to the **Crafting** tab — the calculator is pre-filled with the item's mods and the
open prefix/suffix slots.

## CLI reference

```
exilium                                   launch the overlay (needs a display)
exilium inspect <file|->                  parse PoE2 item text to JSON (use - for stdin)
exilium stats                             game-data summary (bases, mods, currencies)
exilium methods                           list crafting methods with currency + description
exilium craft <file|-> --method <m> [--seed N]
                                     apply one crafting method in the emulator
exilium search <file|-> [--limit N] [--league L] [--currency C] [--status any|online|buyout]
                                     live trade-site search, cheapest first
exilium config [path|show|init]           config location / contents / create defaults
exilium version
```

Example:

```bash
$ exilium craft /tmp/belt.txt --method "Exalted Orb" --seed 3
method: Exalted Orb, revision: 1
  mod      — -> local_accuracy_rating 74  (mod added: local_accuracy_rating +74 (tier 8))
```

## Price checks and trade search

1. **Capture** — `GameReader::hovered_item()` (memory) or the clipboard reader parses the
   item text into `exilium_data::Item`.
2. **Query** — `TradeQuery::from_item` builds rarity, ilvl ±2, quality and one AND group
   of the item's mods; user preferences override league, currency and seller status.
3. **Stat ids** — parsed slugs (`to_fire_resistance`), seed ids
   (`base_fire_damage_resistance_%`) and trade canonical keys (`fire_res`) are reconciled
   by a candidate ladder into `explicit.stat_…`. Unknown stats are dropped **and reported**,
   never silently ignored.
4. **Search** — the worker calls the API (1 req/s, retry with backoff, 429 handled),
   fetching the first N listings (default 20) cheapest-first.
5. **Pseudo-stats** — related stat filters can be folded into one total (for example
   elemental resistance) before serialization.

Limit worth knowing: the official API rejects `weighted`/`or` stat-group types, so
`GroupKind::WeightedSum` degrades to `and`; real weighted totals go through pseudo-stats.

## Crafting engine

- **Pool** — for a base + item level, eligible mods are flattened into `PoolEntry` rows
  (one per tier) carrying a weight. Prefix/suffix caps depend on rarity; the next roll is
  prefix or suffix with 50/50 odds unless one side is full.
- **Calculator** — exact probability that a slam hits one of the target stats, expected
  attempts and expected cost, including the case where earlier slams consume slots
  (`slam_strategy`, a DP over open slots).
- **Emulator** — applies a method to an `Item`, records `ItemChange` rows and keeps an
  undo stack. Methods: Transmutation, Augmentation, Alchemy, Regal, Exalted, Chaos
  (remove+add), full reroll, Annulment, Scouring, Divine, quality/socket, plus parameterized
  harvest/fossil-style rolls. Seeded: the same seed reproduces the same item.
- **Simulator** — a route graph (`SimNode` + weighted `SimAction`s + success requirement
  sets) executed over seeded trials, reporting success rate, average cost, median/p90 and a
  cost distribution.

**Exact vs approximate.** Pool odds, tier distributions, slot arithmetic and cost sums are
exact for the documented model. Anything that would need the full game formula (for example
value rerolls interacting with tiers) is expressed through the method handlers, not guessed.
Costs come from each currency's `chaos_equivalent`; where the seed data has no price the
result says so and the cost is 0 (odds are unaffected).

## Watchlist and alerts

- Add the item currently in the price check to the watchlist with an optional price ceiling.
- The app polls enabled items every `interval_secs` (default 300) on the trade worker.
- An alert fires when the cheapest listing is at or below the ceiling **and** cheaper than
  the previous observation (first observation under the ceiling always alerts).
- The model is `serde`-serialisable (`watchlist.json`); the app persists it whenever it
  changes. Alerts are capped at the newest 50.

## Configuration

`config.json` lives at `$EXILIUM_CONFIG_DIR`, else `%APPDATA%/exilium` (Windows) or
`$XDG_CONFIG_HOME|~/.config/exilium`.

| Field | Type | Default | Meaning |
|---|---|---|---|
| `ui` | object | defaults | Hotkey bindings, league, price currency, seller status, theme, simulator trials/seed |
| `crafting_enabled` | bool | `true` | Offer the crafting tab (binary must be built with `crafting`) |
| `craft_auto_open` | bool | `false` | Reserved: open crafting automatically |
| `offset_table` | string | `""` | Path to a memory-reader offset table |
| `trade_top_listings` | int | `20` | Listings fetched per search |
| `chaos_per_exalted` | float? | null | Optional conversion rate |
| `chaos_per_divine` | float? | null | Optional conversion rate |

## Tests

```bash
cargo test --workspace                  # 232 tests
cargo test -p exilium-ui --features crafting # crafting tab paths
```

Coverage highlights: trade query serialization against captured live fixtures, 429 retry
behaviour, pseudo folding, price math, parser fixtures for belts/uniques/gems/currency,
craft odds golden values, emulator undo, simulator determinism, watchlist alert rules,
async worker sequencing, and pointer-chain resolution against a mock memory source.

## Limitations

- **Memory hover capture is unproven on a live client.** The mechanism (module base →
  pointer chain → text buffer → parser) is implemented and mock-tested; the Windows
  `WinProcessMemory` needs real offsets per patch. The clipboard path always works.
- **Price history** has a trait and a mock source but no live data source yet.
- **Hideout travel** returns "unavailable" (no chat-send backend implemented).
- **Global hotkeys** need the optional `rdev-hotkeys` feature; otherwise in-window keys.
- The trade API rate-limits (≈1 req/s); broad searches are capped to the top N listings.

## Experimental: build planner

Branch `feat/pob-gear-planner` (crate `exilium-planner`) adds a Path-of-Building–lite layer:
build model with gear slots and skills, additive stat calculation (exact pools), DPS/EHP
estimates flagged **approximate**, upgrade verdicts (`Upgrade`, `Sidegrade`,
`LosesResistance`, `LosesDamage`), a weighted upgrade search ranked by gain per divine with
a 100/90/80/65% loosen ladder, and best-effort PoB2 export-code import. Restore its
worktree with `git worktree add <dir> feat/pob-gear-planner` and run
`cargo run -p exilium-planner -- --demo`.
