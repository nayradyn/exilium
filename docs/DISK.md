# Disk budget

The server that builds and runs this repo has a **hard 14 GB budget** for build
artifacts. Exceeding it does not just fail a build — it takes the machine (and
anything else running on it) down with a full filesystem. Every agent and human
that runs `cargo` here is responsible for staying inside the budget.

`DISK_BUDGET_GB` (default `14`) is the single number. `scripts/disk_guard.sh`
measures against it; CI passes the same value so a green build locally means a
build that fits on the server.

## What counts

| store | what it is | rough size |
| --- | --- | --- |
| `target/` (workspace) | shared build dir for all six crates | ~2.5 GB when built cold, ~1 GB for a release-only build |
| `crates/*/target/` | build dir left behind when someone runs `cargo` **inside** a crate | ~600 MB each |
| `$CARGO_HOME` (`~/.cargo`) | downloaded crate sources + registry index | 250–500 MB |
| `$RUSTUP_HOME` (`~/.rustup`) | toolchains (stable + docs + any extra targets) | 0.9–3 GB |

`crates/*/target/` is the expensive mistake: it duplicates the entire workspace
build one crate at a time, roughly 600 MB per crate, and nothing ever cleans it
up. Build from the workspace root and it never appears.

## Check

```bash
scripts/disk_guard.sh            # same as --check
scripts/disk_guard.sh --check    # exit 0 within budget, 1 when over
```

It prints `df -h` for the repo mount, a per-store table, the total, and a
`PASS` / `WARN` / `FAIL` banner:

```
 component                                        size of budget
 target/ (workspace)                          964.9 MB       6.7%
 crates/*/target (0 dirs)                          0 B       0.0%
 $CARGO_HOME (~/.cargo)                       244.6 MB       1.7%
 $RUSTUP_HOME (~/.rustup)                     856.2 MB       6.0%
 TOTAL ARTIFACTS                               2.02 GB      14.4%
 VERDICT: PASS — 11.98 GB of artifact headroom left
```

- `WARN` at 80 % of the budget — finish what you are doing, then clean.
- `FAIL` above 100 % — the guard exits non-zero; clean before anything else.

The filesystem itself is also checked against the budget, but only on mounts
that are small enough for 14 GB to mean something (capacity ≤ 4 × budget). On a
big shared volume the filesystem line is informational and the artifact total
governs; `DISK_FS_BUDGET_GB` and `DISK_FS_CAPACITY_FACTOR` override that.

Useful overrides: `DISK_BUDGET_GB=8 scripts/disk_guard.sh` for a tighter run,
`REPO_ROOT=/path/to/checkout` to guard another checkout.

## Clean

```bash
scripts/disk_guard.sh --clean
```

1. `cargo clean` in the workspace (removes `target/`),
2. removes every `crates/*/target/`,
3. prunes stale git worktrees under `${XDG_CACHE_HOME:-~/.cache}/exilium-scratch`
   (older than `STALE_WORKTREE_HOURS`, default 24) and runs `git worktree prune`,
4. re-measures and prints what was freed.

It never touches sources, `Cargo.toml`/`Cargo.lock`, or `$CARGO_HOME` — the
crate cache is what makes the next build fast, and it is small compared to
`target/`.

`--enforce` is the one-shot version: check, clean if over, then exit non-zero
**only** if the machine is still over budget afterwards. Use it at the end of a
long autonomous run:

```bash
scripts/disk_guard.sh --enforce
```

## Rules for agents

1. Run `scripts/disk_guard.sh --check` **before** starting a build. If it is
   already `WARN` or `FAIL`, run `--clean` first.
2. Build from the workspace root (`cargo test --workspace`, `cargo build -p exilium`).
   Never `cd crates/<x> && cargo build` — that creates `crates/<x>/target/`.
3. Run `scripts/disk_guard.sh --check` after the build and `--clean` when you
   are done with the artifacts. A long-lived `target/` is dead weight between
   tasks; rebuilding is faster than a full disk.
4. Never leave `crates/*/target/` behind. If you see one, delete it or let
   `--clean` do it.
5. Report the numbers. "built and tested, 2.1 GB of artifacts, cleaned" is the
   expected shape of a handoff, not "should be fine".

## CI

`.github/workflows/ci.yml` runs `scripts/disk_guard.sh --check` with
`DISK_BUDGET_GB=14` before the test suite and again after it (`if: always()`),
so a build that quietly doubles `target/` shows up as a failing step with the
per-store table attached.

## Screenshots

`scripts/screenshots.sh` captures `docs/screenshots/{price-check,crafting,cli}.png`
headlessly under `Xvfb :99` (1600x1000x24) with llvmpipe — no GPU, no game
client. Requirements (Debian/Ubuntu):

```bash
sudo apt-get install -y xvfb xdotool imagemagick libgl1-mesa-dri fonts-dejavu-core
```

The screenshots are written atomically (`*.png.tmp` then renamed) and the script
is idempotent: re-running overwrites the three PNGs and prints their sizes and
SHA-256 prefixes so a diff between runs is visible. Captures are reproducible:
each run gets a throwaway `$XDG_CONFIG_HOME`/`$XDG_CACHE_HOME` (so saved UI
prefs cannot change the frame), waits for a window that belongs to the app it
just launched, and retries until the frame is no longer blank. Back-to-back runs
produce byte-identical `price-check.png` and `crafting.png`.

Note that ImageMagick 7 refuses `label:@file` (`@*` path policy) and silently
truncates long text, so `cli.png` is rendered in 25-line chunks with `label:` and
`-append`ed — the fallback chain in `render_text` handles both cases.

## Verifying the tooling

```bash
bash -n scripts/disk_guard.sh scripts/screenshots.sh
scripts/disk_guard.sh --check                    # real numbers + PASS/FAIL banner
DISK_BUDGET_GB=1 scripts/disk_guard.sh --check   # exercises the FAIL path (exit 1)
python3 -c "import yaml; yaml.safe_load(open('.github/workflows/ci.yml'))"
```

`--clean` only removes `target/`, `crates/*/target/` and stale worktrees under
`$SCRATCH_DIR`; nothing under `src/` is ever touched.

