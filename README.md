# Exiled Exchange RS (`x2`)

A lightweight native **Rust** companion for Path of Exile 2: an Exiled Exchange 2–style
price-check overlay (global hotkeys, clipboard/tooltip item capture, official trade-site
search, pseudo-stats) with an **optional crafting module** modelled on Craft of Exile 2
(calculator odds, emulator with undo, seeded simulator) that opens for the highlighted item.

See [`PROJECT.md`](PROJECT.md) for the full feature-parity matrix and architecture.

## Layout

```
crates/
  data/   x2-data    item/base/affix/currency models + seed data (82 bases, 70 mods, 42 currencies)
  craft/  x2-craft   calculator (exact slam-odds DP), emulator (undo, PoE2 methods), simulator
  trade/  x2-trade   official PoE2 trade API client, query builder, pseudo-stats, price math
  game/   x2-game    hotkeys, window detection, GameReader trait, tooltip/link parsers
  ui/     x2-ui      egui overlay: price check, crafting tab (feature `crafting`), settings, widgets
  app/    x2         binary: CLI helpers + GUI shell, config, backends wiring
```

Dependency direction: `data ← craft, trade, game ← ui ← app` (acyclic).

## Build & test

```bash
cargo test --workspace            # all crates
cargo test -p x2-ui --features crafting
cargo build --release             # single binary: target/release/x2
```

## Run

```bash
x2                                   # launch the overlay GUI (needs a display)
x2 inspect item.txt                  # parse PoE2 Ctrl+C item text -> JSON
x2 stats                             # seed data summary
x2 methods                           # list crafting methods
x2 craft item.txt --method "Exalted Orb" --seed 3
x2 search item.txt --limit 10 --league Standard --status online --currency exalted
x2 config [path|show|init]
```

Copying an item in game (`Ctrl+C`) puts its text on the clipboard; `x2 search` and the
GUI's clipboard fallback parse it directly.

## Features (implemented)

- **Price check**: item text parser (structured `Ctrl+C`, legacy tooltip, advanced
  modifier tiers), trade query prefill from the item, listing table (price, seller,
  status, whisper), sorting, sticky/pinned mode.
- **Trade client**: official `pathofexile.com/api/trade2` client (live-verified),
  1 req/s throttle + retry/backoff, stat-group mapping (And / Count / WeightedSum),
  pseudo-stat folding, stat-id normalization from parsed/seed spellings, price
  conversion helpers, deeplinks.
- **Crafting** (feature `crafting`, on by default in the binary): requirement groups
  (AND/OR/NOT), exact slam-odds + expected cost, emulator with undo and 40+ registered
  methods (Transmute, Augment, Alchemy, Regal, Exalted, Chaos, Annul, Scour, Divine,
  quality/socket/currency stubs, harvest/fossil params...), seeded simulator with
  cost distribution, median/p90.
- **Hotkeys**: Ctrl+D price check, Ctrl+Alt+D sticky, Ctrl+O settings, Shift+Space
  widgets, Alt+W wiki, F5 hideout — rebindable, plus in-window fallback keys.

## Honest limitations

- **Item capture from memory is a stub.** `x2-game` ships the `GameReader` trait, a
  Windows memory-reader skeleton with a documented, data-driven offset table, and a
  fully working **clipboard fallback** (copy the item in game with Ctrl+C). Without a
  memory reader, hovering + hotkey picks up the clipboard item.
- **Global hotkey listening needs `--features rdev-hotkeys`** on `x2-game` (optional
  dependency); otherwise in-window shortcuts work and the global listener reports
  "unsupported".
- **Price history / watchlist / alerts** are seams (`x2-trade::history`,
  `PriceHistorySource`) without a wired data source yet.
- **Trade searches are synchronous** in the UI frame (HTTP round trip blocks that frame).
- **Hideout travel** is not implemented (returns "unavailable").
- **Crafting cost estimates** are 0 where the seed data has no chaos-equivalent price
  for a currency (noted in the result); odds are unaffected. The calculator's odds
  model covers slam-style rolls over open slots (exact), not full reroll simulations.

## Experimental branch: `feat/pob-gear-planner`

A Path-of-Building–lite planner lives in a separate git worktree/branch:
`/root/exiled-exchange-rs-planner` (`feat/pob-gear-planner`). It adds `x2-planner`:
build model, additive stat calc (life/ES/resists/attributes/spirit/weapon DPS — exact
pools, DPS/EHP flagged **approximate**), upgrade verdict, weighted trade upgrade search
with budget + gain-per-divine ranking, and PoB2 export-code import. Kept separate
because it is experimental.
