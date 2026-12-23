# Documentation index

Where each answer lives. Start at the root [`README.md`](../README.md) for install, quick start, the CLI, configuration and the architecture summary; come here for detail.

## Documents

| Document | What it covers | Status |
|---|---|---|
| [`../README.md`](../README.md) | Overview, screenshots, features by status, install, quick start, CLI, config, architecture, crafting engine, testing, limitations | current |
| [`../PROJECT.md`](../PROJECT.md) | Feature-parity matrix against Exiled Exchange 2 and Craft of Exile 2, build phases, data-source risk notes | current |
| [`GUIDE.md`](GUIDE.md) | Long-form usage guide: price checks, trade search, crafting, watchlist, configuration, limitations | current |
| [`../NEXT_AGENT.md`](../NEXT_AGENT.md) | Handoff notes: rebuild steps, smoke test, known gaps in priority order | current |
| [`../crates/trade/docs/API.md`](../crates/trade/docs/API.md) | The PoE2 `api/trade2` contract: endpoints, request/response bodies captured live, field notes, error shapes, deep links, model↔API mapping | current (verified 2026-12-22) |
| [`../crates/game/docs/memory.md`](../crates/game/docs/memory.md) | Memory-reader design: `GameReader` seam, offset-table format, pointer-chain evaluation, planned Windows implementation | design (implementation is a stub) |
| [`../crates/game/docs/links.md`](../crates/game/docs/links.md) | Item link / tooltip format research: structured `Ctrl+C` text, advanced modifier headers, trade URLs, chat links | research notes |
| [`../crates/data/seeds/README.md`](../crates/data/seeds/README.md) | Seed dataset provenance, counts, and the list of deliberately missing fields | current |
| [`../data-pipeline/README.md`](../data-pipeline/README.md) | How the community PoE2 dump is converted into `crates/data/seeds/*.json` | current |

## Screenshots

All images referenced by the root README live in [`screenshots/`](screenshots/):

| File | Shows |
|---|---|
| `price-check.png` | The price-check overlay: item header, listing table (price / currency / seller / status), whisper and wiki actions |
| `crafting.png` | The crafting tab: requirement groups, odds and expected cost, emulator, simulator |
| `watchlist.png` | Watched items with price ceilings and the alerts they raised |
| `cli.png` | Terminal output of the CLI subcommands |

They are produced from `exilium demo` (sample item, mock listings) — no game client or network needed — so they stay reproducible when the UI changes.

## Conventions for new docs

- One document per question. Link out instead of restating; duplicated facts drift.
- Do not describe a feature that is not in the tree. Stubs are named as stubs (see the Limitations section of the README) and error paths return `Unavailable` / `Unsupported` rather than fake data.
- Numbers from the API or the seed data must name their source and date, the way `crates/trade/docs/API.md` and `crates/data/seeds/README.md` do.
- Command output in docs should be copied from a real run, not written from memory.

## Planned (not written yet)

- `ARCHITECTURE.md` — crate-by-crate internals: the facade boundary, the worker protocol, the crafting DP derivation.
- `CRAFTING.md` — a worked calculator example with the probability formulas spelled out.
- `PACKAGING.md` — release build matrix, cross-compilation, and how the `seeds/` folder is deployed.
