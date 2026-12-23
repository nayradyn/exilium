# data-pipeline

Turns a community PoE2 data dump into the seed files consumed by `exilium-data`
(`crates/data/seeds/*.json`). The Rust crate only reads those four files — this
script is what fills them, so every number in the seeds has a documented
upstream source.

## Usage

```bash
# 1. Get the raw dumps (either download them, or point --raw-dir at your own copy)
python3 data-pipeline/convert.py --source htc-poe2 --raw-dir /tmp/poe2data --download

# 2. Regenerate the seeds into the crate
python3 data-pipeline/convert.py --source htc-poe2 --raw-dir /tmp/poe2data \
        --out-dir crates/data/seeds

# 3. Verify (the loader refuses to build bad data)
cd crates/data && cargo test
```

## Flags

| Flag | Meaning |
|---|---|
| `--source {htc-poe2,repoe-poe2,poe2db-scrape}` | input format; only `htc-poe2` is implemented, the others are documented skeletons that raise `NotImplementedError` |
| `--raw-dir` | directory with the raw dump files (default `data-pipeline/raw`) |
| `--out-dir` | where seeds are written (default `crates/data/seeds`) |
| `--download` | fetch missing raw files with `urllib` into `--raw-dir` |

## Output schema

| File | Rust type | Notes |
|---|---|---|
| `bases.json` | `Vec<BaseDef>` | tier/pool columns unknown to serde are ignored; `_drop_level`, `_implicits`, `_meta_id` are provenance only |
| `mods.json` | `Vec<ModDef>` | tiers are re-ordered **strongest → weakest** (source is weakest → strongest) and numbered `1..N`; `_ilvl`, `_name` (in-game tier name) and `_text` are provenance only |
| `currencies.json` | `Vec<CurrencyDef>` | `chaos_equivalent` is deliberately `null` (live price, not seed data) |
| `locales.json` | `Vec<(StatId, Vec<(lang, name)>)>` | English template text from the game strings |

Serde ignores unknown fields, so the `_`-prefixed columns can stay in the seeds
without changing `lib.rs`. They are the bridge for a future `BaseDef` schema
extension (implicits, drop level, sockets).

## Candidate data sources found

| Source | What it has | Status |
|---|---|---|
| **POE2_HTC** `data/patches/1.0.0/` — <https://github.com/Dboire9/POE2_HTC> | `mods.json`: RePoE structure (tiers, ilvl brackets, ranges, per-class pools) **joined with community-verified weights from poe2db DropChance**; `base_items.json`: class pools. Stamped `patch: 1.0.0`, generated 2026-12-13. Also `currencies.json` (authored catalog) and `prices.json` (exalt equivalents) are candidates for later pipeline steps — the raw file is not in the repo layout we mirrored yet. | **used** (`--source htc-poe2`) |
| **RePoE-fork PoE2 export** — <https://repoe-fork.github.io/poe2/> (`base_items.min.json`, `mods.min.json`, `mods_by_base.min.json`, `stat_translations/`, `uniques.json`) | Authoritative game-file structure: 5921 entries incl. `item_class`, `drop_level`, `requirements`, `implicits`, `properties` (damage/crit/aps), `release_state`. Raw dump weights are 0/1 placeholders, so weights must come from elsewhere. `stat_translations.min.json` returned 404 (the export is a per-stat directory). | **used** for base metadata + currency name verification; `--source repoe-poe2` skeleton remains for the raw-only path |
| **poe2db.tw** — <https://poe2db.tw/us/Currency>, per-mod pages | Community DB with per-tier weights (the weights POE2_HTC joins), currency stack sizes and orb effect text; verified the PoE2 1.0 orb names and stack sizes. Pages are JS-light HTML; scraping needs the tier tables. | `--source poe2db-scrape` skeleton |
| **poe2.trade / poe.ninja-style price feeds** | Live chaos/exalt/divine equivalents for `CurrencyDef::chaos_equivalent` and price history. Must stay a runtime refresh, never a static seed. | not implemented (see TODOs) |
| **Craft of Exile 2 (beta.craftofexile.com, game=poe2)** | Cross-check reference for mod pools/weights per base class (used by POE2_HTC for validation). | reference only |

## Known gaps / TODO

- `bases.json` has no `ilvl_range`, sockets, or implicit mapping: the dumps
  mirror here give `drop_level` (equip requirement) and implicit *ids*, not
  drop-level brackets or socket layouts. Stored in `_drop_level`/`_implicits`.
- Only `source == "normal"` affix pools are converted. Essence, desecrated and
  perfect-essence pools (~1600 mods in the dump) are a next step.
- Multi-range mods (e.g. `Belts/ThornsPhysicalDamage`: min *and* max thorns)
  are skipped because `ModTier` has a single `min`/`max`; they need a schema
  change in `exilium-data` first.
- Rune-sourced mods (`Rune_*` ids) and tablet mods are excluded from the
  curated selection.
- Locale entries are English only; other client languages need the game's
  language files.
