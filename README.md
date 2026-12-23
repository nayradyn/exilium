# Exilium

**Path of Exile 2 price checks and a crafting engine in one native Rust binary.** No Electron, no bundled runtime, no account.

`exilium` reads the item you copy in Path of Exile 2, parses its text, queries the official PoE2 trade site and shows the cheapest listings in a transparent always-on-top overlay. Items worth crafting get a second tab: odds from a requirement list, an emulator that applies currency with undo, and a seeded simulator for multi-step routes.

```text
Item in game ──Ctrl+C──▶ exilium-game parser ──▶ exilium-trade query ──▶ cheapest listings
                                            └──▶ exilium-craft odds / emulator / simulator
```

| Snapshot | Value |
|---|---|
| Status | 232 tests passing, 0 warnings (`cargo test --workspace`) |
| Release size | **9.1 MB** `exilium` (Linux x86_64) · **6.4 MB** `exilium.exe` (Windows x86_64, cross-compiled) |
| Ship set | one executable + a 148 KB `seeds/` folder of game data |
| Platforms | Linux (built and tested) · Windows (builds; not yet run on Windows) · macOS untested |
| License | MIT |

## Screenshots

**Price check** — overlay after the hotkey: item header (name, rarity, ilvl, quality, mod count), cheapest-first listing table with price / currency / seller / status, and Whisper / Wiki actions for the selected listing.

![Price check overlay for a rare Ornate Belt, four listings in divine and exalted](docs/screenshots/price-check.png)

**Crafting** — the second tab for the same item: AND/OR/NOT requirement groups with min/max per stat, computed odds and expected cost, an emulator panel with undo, and the seeded simulator.

![Crafting tab with requirement groups, odds, emulator and simulator panels](docs/screenshots/crafting.png)

**Watchlist** — saved queries with a price ceiling, last observed price, and the alerts raised when a listing crossed the target.

![Watchlist window with watched items and one alert](docs/screenshots/watchlist.png)

**CLI** — headless use of the same engine: `inspect`, `methods`, `craft`, `search`.

![Terminal showing exilium CLI commands and their output](docs/screenshots/cli.png)

## Features

| Feature | Crate | Status | Notes |
|---|---|---|---|
| Global hotkeys | `exilium-game`, `exilium-ui` | partial | Ctrl+D price check, Ctrl+Alt+D sticky, Ctrl+O settings, Shift+Space widgets, Alt+W wiki, F5 hideout. In-window keys always work; the OS-level hook needs the `rdev-hotkeys` feature. |
| Hotkey rebinding | `exilium-ui` | done | Settings table with capture-on-keypress, duplicate rejection, reset to defaults; bindings are read from `config.json` (saving GUI edits is not wired yet). |
| Clipboard item capture | `exilium-game` | done | Structured `Ctrl+C` item text (`Item Class:` / `Rarity:` / `--------`) → `Item`. |
| Tooltip parsing | `exilium-game` | done | Legacy human tooltip text and advanced `{ Prefix Modifier "Name" (Tier: N) }` headers, plus trade-URL / chat-link classification. |
| Memory hover capture | `exilium-game` | **stub** | `GameReader` trait, data-driven offset table and pointer-chain resolver are implemented and mock-tested; the Windows process reader needs per-patch offsets. Clipboard is the working path. |
| Official trade search | `exilium-trade` | done | `api/trade2` client, live-verified: 1 req/s throttle, retry with backoff, `Retry-After` honoured. |
| Stat groups | `exilium-trade` | partial | `and` and `count` are sent as-is; the API has no `weighted`/`or` group type, so `WeightedSum` folds into pseudo-stats and leftovers degrade to `and`. |
| Pseudo-stats | `exilium-trade` | done | Related stats folded into one filter (e.g. fire+cold+lightning res → `pseudo_total_elemental_resistance`). |
| Stat-id normalisation | `exilium-trade` | done | Parsed slug → seed id → trade id via a candidate ladder; unmatched stats are dropped **and reported**, never silently ignored. |
| Price conversion | `exilium-trade` | done | chaos ↔ exalted ↔ divine from user-supplied rates; unset rates mean no conversion (listed currency is still shown). |
| Overlay windows | `exilium-ui` | done | Transparent, always-on-top, borderless in sticky mode; window state machine `Hidden / PriceCheck / Sticky / Settings / Crafting / Watchlist`. |
| Crafting calculator | `exilium-craft` | done | Requirement groups (all / any / at-least-n / not), exact slam-odds DP, expected attempts and cost. |
| Crafting emulator | `exilium-craft` | done | Applies a method to an item, records each change, keeps an undo stack; corrupted items are rejected. |
| Crafting simulator | `exilium-craft` | done | Seeded mass trials over a route graph, success rate, average cost, median/p90, cost distribution. |
| Crafting method list | `exilium-craft` | partial | 33 registered methods: 15 functional, 2 fossil-weight rolls, 2 harvest stubs, 14 placeholders awaiting data tables. |
| Async trade worker | `exilium-ui` | done | Searches, watch polls and history requests run on a worker thread; sequence numbers drop stale responses. |
| Watchlist + alerts | `exilium-ui` | partial | Model, background polling and alert rules work; the binary does not yet install the `watchlist.json` persistence hook. |
| Price history | `exilium-trade` | **stub** | `PriceHistorySource` trait and a mock source; no live data source. The UI surfaces "unavailable". |
| Config | `exilium` (app) | partial | Load, validate and `exilium config init` work; GUI settings changes are not written back on exit. |
| CLI | `exilium` (app) | done | Nine subcommands over the same engine as the GUI. |
| Widgets overlay | `exilium-ui` | done | Shift+Space quick-action strip: Wiki, Sticky, Settings, Price check. |
| Wiki lookup | `exilium-ui` | partial | Wiki buttons build a poe2db URL and open it; the Alt+W hotkey only shows the URL in the status line. |
| Hideout travel | `exilium` (app) | **stub** | Returns `Unavailable` — there is no chat-send backend yet. |

## Install

### Prebuilt binaries

Two artifacts are produced by the release build:

| File | Platform | Size | Note |
|---|---|---|---|
| `exilium` | Linux x86_64 | 9.1 MB | built and smoke-tested on Linux |
| `exilium.exe` | Windows x86_64 | 6.4 MB | **cross-compiled with mingw, never launched on Windows** — treat it as an untested artifact |

The executable is not self-contained: it loads game data from a `seeds/` folder. Deploy them side by side (or point `EXILIUM_SEEDS_DIR` at the folder):

```text
exilium/
  exilium                 # or exilium.exe
  seeds/
    bases.json
    mods.json
    currencies.json
    locales.json
```

```bash
./exilium                 # launch the overlay (needs a display)
./exilium stats           # sanity check that the seeds were found
```

Runtime requirements: a working OpenGL/X11 (or Wayland) session for the overlay — the binary links only `libc`/`libm`/`libgcc_s`, GL and windowing libraries are loaded at runtime — and network access to `pathofexile.com` for searches. HTTP uses rustls, so no OpenSSL is needed. The CLI subcommands (`inspect`, `stats`, `methods`, `craft`) work headless.

### Build from source

Rust stable, from a checkout of this repository:

```bash
# toolchain, if you do not have one
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"

cargo build --release -p exilium       # -> target/release/exilium (~9 MB)
cargo test --workspace            # 232 tests
```

The first build downloads ~350 crates and needs ~2.5 GB of `target/` space; `cargo clean` reclaims it.

Optional knobs:

```bash
# OS-level global hotkeys (needs libx11-dev libxi-dev libxtst-dev on Debian/Ubuntu)
cargo build --release -p exilium --features exilium-game/rdev-hotkeys

# smaller build without the crafting tab and the exilium-craft backend
cargo build --release -p exilium --no-default-features
```

### Cross-compile for Windows (mingw)

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install mingw-w64

cargo build --release -p exilium --target x86_64-pc-windows-gnu
# -> target/x86_64-pc-windows-gnu/release/exilium.exe (~6.4 MB)
```

Copy `exilium.exe` next to a `seeds/` folder as above. This build has not been run on Windows: window behaviour, hotkey hooks and the memory reader are all unverified there.

## Quick start

1. **Copy the item in game.** Hover it and press `Ctrl+C`; PoE2 puts the item's text on the clipboard.
2. **Start the overlay** — `./exilium` for the real thing, or `./exilium demo` to see the UI with a sample rare belt and mock listings (no game, no network).
3. **Press the hotkey** (`Ctrl+D`, or the in-window fallback) and read the listings: cheapest first, `Whisper` copies the seller message, `Wiki` opens the item page, `☆` pins the window.

The same pipeline from a terminal:

```bash
$ exilium search belt.txt --limit 3 --league Standard
2 listing(s) for ornate_belt in Standard (cheapest first, limit 3)
price      currency   seller               status   item
25         exalted    Ainquasar#6184       offline  Skull Claw
30         exalted    SenorHoodlum#3138    offline  Behemoth Dome

whisper (first listing): @Ainstellar Hi, I would like to buy your Skull Claw Massive Mitts listed for 25 exalted in Standard (stash tab "13"; position: left 3, top 2)
note: set chaos_per_exalted / chaos_per_divine in config.json to get chaos-equivalent prices
```

Parsing and crafting are equally scriptable:

```bash
$ exilium craft belt.txt --method "Exalted Orb" --seed 3
method: Exalted Orb, revision: 1
  mod      — -> local_accuracy_rating 74  (mod added: local_accuracy_rating +74 (tier 8))
{ "base": "ornate_belt", "ilvl": 80, "rarity": "rare", ... }
```

## CLI reference

`exilium` with no arguments launches the overlay. `<file|->` accepts a path or `-` for stdin.

| Command | Purpose | Example |
|---|---|---|
| `exilium` · `exilium gui` | Launch the overlay | `exilium` |
| `exilium inspect <file\|->` | Parse item text to JSON | `exilium inspect belt.txt` |
| `exilium stats` | Game-data summary | `exilium stats` → `bases: 82  mods: 70  currencies: 42  locales: 70` |
| `exilium methods` | List the crafting-method registry | `exilium methods` → `exalted  Exalted Orb  currency=exalted  AddMod` |
| `exilium craft <file\|-> --method <name\|id> [--seed N]` | Apply one method in the emulator | `exilium craft belt.txt --method "Exalted Orb" --seed 3` |
| `exilium search <file\|-> [--limit N] [--league L] [--currency C] [--status any\|online\|buyout]` | Live trade search, cheapest first | `exilium search belt.txt --limit 5 --league Standard --status online` |
| `exilium config [path\|show\|init]` | Config location, contents, write defaults | `exilium config path` → `/home/<you>/.config/exilium/config.json` |
| `exilium demo [--crafting] [--watchlist]` | Overlay with sample data (screenshots) | `exilium demo --crafting` |
| `exilium version` | Print version | `exilium version` → `exilium 0.1.0` |

`search` defaults come from `config.json` (league, price currency, seller status, listing count) and can be overridden per call. `craft` accepts a method id (`exalted`) or a display name (`Exalted Orb`); `--seed` makes emulator rolls reproducible.

## Configuration

`config.json` lives at `$EXILIUM_CONFIG_DIR` if set, else `%APPDATA%/exilium` on Windows, else `$XDG_CONFIG_HOME/exilium` or `~/.config/exilium`. A missing file means defaults; unknown fields are ignored.

| Field | Type | Default | Meaning |
|---|---|---|---|
| `ui` | object | see below | Persisted UI settings. |
| `crafting_enabled` | bool | `true` | Offer the crafting tab (only effective when the binary is built with `crafting`). |
| `craft_auto_open` | bool | `false` | Reserved: open the crafting tab automatically after a price check. |
| `offset_table` | string | `""` | Path to a memory-reader offset table; empty means clipboard capture. |
| `trade_top_listings` | integer | `20` | Listings fetched per search (cheapest first). |
| `chaos_per_exalted` | float \| null | `null` | Chaos per exalted orb, used for price conversion. |
| `chaos_per_divine` | float \| null | `null` | Chaos per divine orb, used for price conversion. |

Inside `ui`:

| Field | Type | Default | Meaning |
|---|---|---|---|
| `bindings` | array | six defaults | One `{action, combo{ctrl,alt,shift,key}}` row per hotkey action. |
| `league` | string | `"Standard"` | League used for searches. |
| `price_currency` | string | `"chaos"` | Currency filter for listings. |
| `seller_status` | enum | `any` | `any` / `online` / `online_in_league` / `instant_buyout`. |
| `theme` | enum | `system` | `system` / `dark` / `light`. |
| `simulate_trials` | integer | `1000` | Default trial count for the crafting simulator. |
| `simulate_seed` | integer | `1` | Default RNG seed (same seed → same report). |

```bash
exilium config path     # where the file is (or would be)
exilium config show     # current effective config as JSON
exilium config init     # write defaults
```

## How it works

`exilium-data` is the only crate that defines shared types; everything else codes against it. The dependency graph is acyclic:

```text
exilium-data ──▶ exilium-craft ──┐
        ──▶ exilium-trade ──┼──▶ exilium-ui ──▶ exilium (binary)
        ──▶ exilium-game  ──┘
```

- **`exilium-data`** — the contract: `Item`, `ModRoll`, `ItemFlags`, `BaseDef`, `ModDef`/`ModTier`, `CurrencyDef`, `TradeQuery`/`StatGroup`/`StatFilter`/`SellerStatus`, and a JSON seed loader with validation. Ships 82 bases, 70 mods (458 tiers), 42 currencies and 70 English locale templates, generated by `data-pipeline/convert.py` from a documented PoE2 dump (see `crates/data/seeds/README.md`).
- **`exilium-craft`** — mod-pool resolution (weights, tier gates, slot caps, tags, fossil rules), the calculator's slam DP, an emulator state machine with undo and a seeded simulator. Crafting methods are registry entries, so a new orb is a registration rather than a change to the engine. All randomness goes through `Pcg32`, so runs reproduce.
- **`exilium-trade`** — the official trade-site client: search body builder, `POST /api/trade2/search/poe2/{league}` + batched `fetch` (10 ids per request), stat-id table, pseudo-stat folding, price conversion and deeplinks. Request/response shapes captured from the live API live in `crates/trade/docs/API.md`.
- **`exilium-game`** — PoE2 text parsers (structured clipboard, legacy tooltip, advanced tier headers), the hotkey registry with JSON rebinding and a pluggable backend (`rdev` behind a feature, stub otherwise), the `GameReader` trait and the clipboard reader.
- **`exilium-ui`** — every window (price check, crafting tab, watchlist, settings, widgets strip) plus the app state machine. It never touches the network or the game: it talks to the `TradeBackend`, `CraftBackend` and `GameBackend` facade traits, which is also why the whole UI is testable headlessly with null backends.
- **`exilium` (binary)** — config, backend wiring (`LiveTrade`, `CraftEngine`, `PlatformGame`), the CLI and window launch.

**Threading.** The UI thread only draws. A background thread named `exilium-trade` (`TradeWorker`) performs searches, watchlist polls and history requests, returning results over a channel; every search carries a sequence number, so a slow response can never overwrite a newer one. Hotkey callbacks do one thing — push into an unbounded channel that the UI drains each frame — so a global hook never blocks on rendering.

**Data flow of one price check:**

1. A hotkey (or `exilium search`) triggers `open_price_check`.
2. `game.hovered_item()` reads through the configured `GameReader`; with no memory reader this is the clipboard reader parsing whatever text is on the clipboard.
3. The parsed `Item` is prefilled into the price-check model: `TradeQuery::from_item` (rarity, ilvl ±2, quality, one AND group of the item's mods) plus the league / currency / seller preferences from settings.
4. The query goes to the worker, which normalises stat ids (parsed slug → seed id → trade id, unmatched stats dropped and reported), folds pseudo-stats and posts the search body; the response ids are fetched 10 at a time.
5. Listings come back as `ListingView` rows, sorted cheapest first, with the cheapest preselected; stale sequence numbers are ignored.
6. `Whisper` copies the seller's ready-made whisper text, `Wiki` opens the item page, and for Magic/Rare items the crafting tab is pre-filled from the same `Item`.

## Crafting engine

- **Pools and tiers.** For a base and item level, every eligible mod tier becomes a `PoolEntry` with a weight. Eligible means: rarity slot caps hold (magic 1/1, rare 3/3), the stat is not already on the item, tier and mod item-level gates pass, and base tags match. A roll picks prefix or suffix — 50/50 by default, weight-proportional on request, forced when one side is full — then picks a tier by weight.
- **Calculator.** `slam_strategy` is an exact dynamic program over `(prefix slots filled, suffix slots filled, targets not yet hit)` under a with-replacement model, so it accounts for earlier slams consuming the slots you needed. Closed-form helpers for "at least one in n rolls", expected attempts and expected cost are covered by hand-computed golden tests.
- **Emulator.** Applies one method to an `Item`, returns the individual `ItemChange` rows and keeps a snapshot stack for undo. Corruption is enforced: a corrupted item rejects currency. Methods cover Transmutation, Augmentation, Alchemy, Regal, Exalted, Chaos (remove+add, plus the opt-in full reroll), Annulment, Scouring, Divine, quality items, Artificer's Orb and flag-level Vaal/Fracturing, plus fossil-weighted augment/reforge.
- **Simulator.** A route is a directed graph of `SimNode`s; each node checks a success requirement set and otherwise applies a weighted `SimAction` ("several paths between steps"), following its failure edge. Cycles are allowed and bounded by `max_steps`. `run_mass` replays N independent runs from one `Pcg32` seed and reports success rate, average cost, median/p90 and a cost histogram.

**Exact vs approximate.** Pool odds, tier distributions, slot arithmetic and cost sums are exact for the documented model, and they are exact *for that model only*: the calculator covers tier-level slam strategies, not a full reroll simulation. Anything that would need the game's internal formula (for example how a Divine reroll interacts with tier weights) is handled inside the method handler, not guessed by the calculator.

**Cost caveat.** Costs are summed from each currency's `chaos_equivalent`. The shipped seeds carry `null` for every currency — prices move per league and belong to a runtime refresh, not a static seed — so `CostTable::cost` falls back to `0.0` and totals read 0 until you supply rates (`chaos_per_exalted` / `chaos_per_divine`) or per-currency overrides. Odds never depend on prices.

## Testing

```bash
cargo test --workspace                     # 232 tests
cargo test -p exilium-ui --features crafting    # crafting-tab paths only
cargo test -p exilium-craft                     # odds golden values
```

| Crate | Tests | What they cover |
|---|---|---|
| `exilium-data` | 12 | seed loading and validation, serde defaults, rarity/socket models |
| `exilium-craft` | 30 | 2 unit + 28 golden: hand-computed odds, DP vs closed form, emulator undo, simulator determinism, pool gating |
| `exilium-trade` | 44 | 43 unit + 1 doctest: request-body serialization against captured fixtures, 429 retry/backoff, pseudo folding, stat-id ladder, price math, deeplink round-trip |
| `exilium-game` | 32 | 15 unit + 17 integration: parser fixtures (rare/magic/uniques/gems/currency, advanced tiers, corrupted), hotkey parsing and rebinding, pointer-chain resolution on a mock memory source |
| `exilium-ui` | 97 | price-check model and async sequencing, watchlist alert rules, crafting tab, settings rebinding, headless egui draws |
| `exilium` (binary) | 17 | CLI paths end to end (`inspect` → craft), config round-trips, game/trade adapter mapping |

The trade client is also exercised live (but not in CI): `cargo run --example live_search` in `crates/trade` performs one real search and respects the rate limit.

## Limitations & roadmap

Not working yet, and not pretended to be:

- **Memory hover capture.** The mechanism exists (`MemorySource`, pointer-chain resolver, offset table, mock tests) but `WinProcessMemory` needs real per-patch offsets. Without them, `Ctrl+C` on the item is the capture path.
- **Price history.** `PriceHistorySource` is a trait with a mock implementation and no live source; the UI reports "unavailable" instead of inventing a curve.
- **Hideout travel.** Returns `Unavailable`; there is no chat-send backend (`/hideout`) yet.
- **Global hotkey hook.** Requires the `rdev-hotkeys` feature; otherwise only in-window keys are bound and the listener reports "unsupported".
- **Watchlist persistence.** The model serialises to `watchlist.json` and the app exposes the hook, but the binary does not install it yet, so watches and alerts live for the session.
- **Config write-back.** GUI settings changes are not saved on exit; `exilium config init` / editing the file is the way to persist them.
- **Crafting methods.** 15 of 33 registered methods are functional; 2 apply fossil weight rules. Harvest reforge/augment are stubs, and 14 special currencies (Architect's Orb, Vaal Infuser, the four fluxes, Distilled Emotion, Altered Collarbone, Ancient Infuser, Sacred Orb, Bestiary conversion, Tainted Exalted/Chaos, Allflame) are registered placeholders waiting on data tables.
- **Trade group types.** The official API rejects `weighted`/`or` stat groups; weighted intent is expressed through pseudo-stats and leftovers fall back to `and`.
- **Seed coverage.** 70 curated normal-pool mods; essence, desecrated, rune and tablet pools are out of scope for now. `BaseDef::ilvl_range` and `BaseDef::sockets` are empty because the source dump does not carry them.
- **Build planner.** The PoB-lite planner (`exilium-planner`: build model, stat calc, upgrade verdict, weighted upgrade search) is **not merged**: it lives on the `feat/pob-gear-planner` branch, is not a workspace member, and none of it is reachable from this binary.
- **Windows and macOS.** The Windows binary is cross-compiled and has never been run there; macOS is untested.
- **Packaging.** No installer, updater or code signing — copy the binary and the `seeds/` folder.

Planned, in rough order:

1. **Docs set** — an `ARCHITECTURE.md` (facade boundary, worker protocol, DP derivation) and a worked `CRAFTING.md`, both linked from `docs/README.md`.
2. **Planner merge** — bring `exilium-planner` (PoB-lite build model, upgrade verdict, weighted upgrade search) off the experimental branch behind a `planner` cargo feature.
3. **Local price history** — record `(query, timestamp, cheapest)` from every search into `history.json` and serve it through a local `PriceHistorySource`, drawing the chart that already exists.
4. **Hideout travel** — a `ChatSender` trait (`send_command("/hideout")`) with a Windows `SendInput` backend behind a feature flag.
5. **Windows memory reader** — `OpenProcess`/`ReadProcessMemory` with a versioned offset table, validated against a live client, documented per patch.
6. **Packaging** — embedded seeds, an installer and, if it ever ships, an updater.

## Project layout

```text
exilium/
├── Cargo.toml                  # workspace (6 crates), thin-LTO stripped release profile
├── README.md
├── PROJECT.md                  # feature-parity matrix and build phases
├── NEXT_AGENT.md               # handoff: rebuild, smoke test, known gaps
├── crates/
│   ├── data/     exilium-data       # shared types + seed loader
│   │   └── seeds/              # bases, mods, currencies, locales (JSON)
│   ├── craft/    exilium-craft      # calculator, emulator, simulator, method registry
│   ├── trade/    exilium-trade      # trade2 client, query builder, pseudo-stats, price math
│   │   └── docs/API.md         # captured live request/response shapes
│   ├── game/     exilium-game       # parsers, hotkeys, GameReader, memory seam
│   │   └── docs/               # memory.md (offset design), links.md (item formats)
│   ├── ui/       exilium-ui         # egui windows, app state machine, facade traits
│   └── app/      exilium            # binary: config, backends, CLI, GUI launch
├── data-pipeline/              # convert.py: community dump → seed JSON
└── docs/
    ├── GUIDE.md                # long-form usage guide
    ├── README.md               # documentation index
    └── screenshots/            # images used above
```

## License

MIT — see [`LICENSE`](LICENSE). The design references [Exiled-Exchange-2](https://github.com/Kvan7/Exiled-Exchange-2) (MIT) and Craft of Exile 2; no code from either project is vendored here (the workspace is Rust, the seed data is generated by `data-pipeline/convert.py` and documented in `crates/data/seeds/README.md`).
