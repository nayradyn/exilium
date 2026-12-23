# Item link / tooltip format research notes (F3)

Sources consulted while building `parser::links`:

- `timeloop-vault/poe-inspect` docs/research/item-format-and-data.md — documents
  the structured `Ctrl+C` / `Ctrl+Alt+C` item text format shared by PoE1/PoE2:
  `Item Class:` / `Rarity:` header lines, `--------` sections, `{ Prefix Modifier
  "Name" (Tier: N) -- tags }` advanced headers, inline roll ranges
  (`50(40-59)`), markers `(augmented)` / `(fractured)` / `(crafted)` / `(implicit)`,
  reminder prose lines wrapped in parentheses, trailing flag lines (`Corrupted`,
  `Mirrored`, `Fractured Item`, `<Influence> Item`).
- Community tooling searches (poe2brain, exile-mcp): these parse raw
  `Ctrl+C`/`Ctrl+Alt+C` **item tooltip text**, not chat-link payloads — confirming
  the structured format is the public currency for PoE2 item data.
- Official PoE2 trade site accepts pasted `Ctrl+C` item text and issues search
  URLs of the form `https://www.pathofexile.com/trade2/search/poe2/<league>/<id>`.

## What we support

| Input | Status |
| --- | --- |
| Structured `Ctrl+C` item text (`Item Class:` …) | Full parse (parser/tests.rs fixtures) |
| `Ctrl+Alt+C` advanced variant with `{ … Modifier … }` headers | Full parse incl. tier/name/crafted |
| Human-readable hover tooltip text | Parsed via legacy rarity-line detection |
| Trade search URL | Parsed into `TradeLink`; routed to `exilium-trade` (not parsed as items) |
| Chat-prefixed pastes (chat noise before `Item Class:`) | Sliced from the first `Item Class:` line |

## TODO: raw chat item-link tokens

The proprietary token embedded in clickable chat hyperlinks is **not publicly
documented for PoE2**. Guessing its layout would silently produce wrong prices,
so `classify_clipboard` detects obvious shapes (`|item|…`, control-byte payloads)
and returns `GameError::Unsupported` with an explicit TODO instead. Planned
capture paths:

1. Memory reader (F2) — read the tooltip struct directly (docs/memory.md).
2. Ask the player to hover the linked item and press `Ctrl+C` (clipboard path).
3. Revisit if/when GGG or the EE2 community publishes the wire format.

## Value extraction rules (implemented, tested)

- Rolled value = first number **outside** parentheses:
  `Adds 19(14-21) to 34(32-38) Physical Damage` → `19`.
- Negative numbers supported (`-12%`), decimals supported (`1.5%`).
- Numberless modifiers yield `value = 0.0` (e.g. `Cannot be Frozen`).
- Trailing markers `(crafted)` set `ModRoll.crafted`; `(fractured)` sets
  `ItemFlags.fractured`; `(augmented)` / `(implicit)` / `-- Unscalable Value` are
  stripped.
- Stat lookup: cleaned display text → `LocaleMap` (exact, then lowercase) →
  deterministic slug fallback. Currency/gem prose sections never become mods.
