# Exilium

**Path of Exile 2 price checks, trade search and a crafting engine in one native Rust binary.**
No Electron, no bundled runtime, no account.

![Price check overlay](docs/screenshots/price-check.png)

Copy an item in game → `Ctrl+D` → parsed mods, cheapest live listings, and a crafting tab for
the same item. One ~9 MB binary plus a small `seeds/` folder of game data.

## Features

| | |
|---|---|
| **Price check** | `Ctrl+D` on a copied item: mods, trade query, cheapest-first listings, whisper text |
| **Trade search** | Official `api/trade2` client with throttling and retries; seller presence |
| **Crafting** | Odds from AND/OR/NOT requirements, emulator with undo, seeded simulator (`crafting` feature) |
| **Watchlist** | Saved queries polled in the background, alerts when a price crosses your ceiling |
| **PoE icons** | Real currency artwork next to every price |
| **CLI** | `inspect`, `search`, `craft`, `methods`, `stats`, `config`, `demo` |

![Crafting workspace](docs/screenshots/crafting.png)

## Install

Download a prebuilt binary — `exilium.exe` (Windows x64) or `exilium` (Linux x86_64) — and keep
the `seeds/` folder beside it.

Build from source:

```bash
cargo build --release -p exilium
```

Cross-compile for Windows from Linux:

```bash
rustup target add x86_64-pc-windows-gnu
sudo apt install gcc-mingw-w64-x86-64
CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
  cargo build --release --target x86_64-pc-windows-gnu -p exilium
```

## Quick start

```bash
./exilium              # overlay: Ctrl+D price check, Ctrl+K commands, Esc close
./exilium demo         # UI tour with sample data, no game needed
```

Headless:

```bash
exilium inspect item.txt                                  # parse to JSON
exilium search item.txt --limit 10 --league Standard      # live listings
exilium craft item.txt --method "Exalted Orb" --seed 3    # one crafting step
```

![CLI](docs/screenshots/cli.png)

## Configuration

`config.json` in your platform config dir (`%APPDATA%/exiled-exchange-rs` on Windows,
`~/.config/exiled-exchange-rs` elsewhere): league, display currency, seller status, theme,
hotkeys, simulator defaults, listing count. Inspect it with `exilium config path|show|init`.

## Status

- **Works:** parsing, trade search, price overlay, crafting calculator/emulator/simulator,
  watchlist alerts, currency icons, CLI.
- **Stubbed:** hover capture via game memory (clipboard works), hideout travel, price history.
- **Experimental:** PoB-lite gear planner on branch `feat/pob-gear-planner`.

## Docs

[`docs/GUIDE.md`](docs/GUIDE.md) · [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) ·
[`docs/UI_REWORK.md`](docs/UI_REWORK.md) · [`docs/DISK.md`](docs/DISK.md)

## License

MIT. Path of Exile item and currency artwork is © Grinding Gear Games, fetched from GGG's
public CDN for personal trade lookups.
