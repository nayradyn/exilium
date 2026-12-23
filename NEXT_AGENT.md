# Next-agent handoff — rebuild & continue

The repository was archived to save disk (build artifacts removed). Everything you need
to rebuild is in `Cargo.toml` + `Cargo.lock`; no network state beyond crates.io is required.

## 1. Rebuild

```bash
# Rust toolchain (if missing)
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --profile minimal
. "$HOME/.cargo/env"

cd exilium
cargo test --workspace           # expect 232 tests, 0 failures
cargo build --release -p exilium      # binary: target/release/exilium  (~9 MB)
```

Notes:
- First build downloads ~350 crates (egui/eframe, reqwest, serde, rand, rxml…). Budget
  ~5–10 minutes and ~2.5 GB of disk for `target/` (`cargo clean` reclaims it).
- Build the crafting tab: it is on by default in the `exilium` binary (`crafting` feature).
  Crate-level: `cargo test -p exilium-ui --features crafting`.
- Optional global hotkeys: `cargo build -p exilium --features exilium-game/rdev-hotkeys`
  (needs `libx11-dev libxi-dev libxtst-dev` on Linux).

## 2. Smoke test (no game required)

```bash
printf 'Item Class: Belts\nRarity: Rare\nDoom Clasp\nOrnate Belt\n--------\nItem Level: 80\n--------\n+35 to maximum Life\n+28%% to Fire Resistance\n--------\n' > /tmp/belt.txt
./target/release/exilium inspect /tmp/belt.txt            # parses to JSON
./target/release/exilium methods                          # lists crafting methods
./target/release/exilium craft /tmp/belt.txt --method "Exalted Orb" --seed 3
./target/release/exilium search /tmp/belt.txt --limit 5 --league Standard   # live trade API
```
`exilium` with no arguments launches the egui overlay (needs a display).

## 3. State of the tree at handoff

Commit `7504c04` on `main` (232 tests, 0 warnings). Branch `feat/pob-gear-planner`
holds the experimental PoB-lite planner (`crates/planner`, commit `afa478e`), not merged.

Working:
- parsers (Ctrl+C clipboard, tooltip, advanced tiers), trade client (live-verified),
  query builder + stat-id normalization, pseudo-stats, price math
- crafting engine: calculator (exact slam DP), emulator with undo, 40+ methods, seeded simulator
- overlay: price check, settings, widgets, crafting tab, **async trade worker** (searches no
  longer block the frame), **watchlist + price alerts** (polled in the background)
- memory-capture *mechanism*: `MemorySource` trait, pointer-chain resolver, `MockMemorySource`
  tests; `WinProcessMemory` is `cfg(windows)` and needs a real client to validate offsets

## 4. Known gaps (in priority order)

1. **Docs** — `docs/GUIDE.md` exists (short); the full GUIDE/ARCHITECTURE set was planned
   but not written. Expand from the repo, no invented features.
2. **Planner merge** — `git merge feat/pob-gear-planner` (expect a conflict in
   `crates/data/src/lib.rs`; take `main`'s version), add `crates/planner` to the workspace
   members, gate the app dependency behind a `planner` cargo feature.
3. **Price history** — `exilium-trade::history::PriceHistorySource` is a seam with no source.
   Cheapest real implementation: record `(query key, timestamp, cheapest)` from every
   search into `history.json` and serve it through a local `PriceHistorySource`.
4. **Hideout travel** — still returns `UiError::Unavailable`. The planned primitive is a
   `ChatSender` trait (`send_command("/hideout")`) with a Windows `SendInput` backend
   behind a feature flag; nothing was implemented.
5. **Memory offsets** — implement `WinProcessMemory` (OpenProcess/ReadProcessMemory) and
   populate `OffsetTable` for the live patch; document per-patch updates in
   `crates/game/docs/memory.md`.
6. **Packaging** — single-binary release exists; no installer/updater yet.

## 5. Conventions to keep

- Contract crate `exilium-data` owns every shared type; other crates code against it.
- One crate per concern; the UI never talks to the network directly (facade traits only).
- Every result that can be approximate says so (`Confidence::Exact/Approximate`).
- Anything that cannot be verified is reported as `Unavailable`/`Unsupported`, never faked.
