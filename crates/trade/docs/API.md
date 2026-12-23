# PoE2 trade API — verified reference (trade2)

All shapes below were captured **live** on 2026-12-22 against
`https://www.pathofexile.com/api/trade2`, league **Conquerors of Wraeclast**
(the current PoE2 league at capture time). Nothing here is guessed; see
"Live verification log" at the bottom for exactly what was probed.

## Endpoints

| Purpose | Method + path |
|---|---|
| Submit a search | `POST {base}/api/trade2/search/poe2/{league}` |
| Fetch listing details | `GET  {base}/api/trade2/fetch/{id1,id2,…}?query={searchId}` |
| Stats catalogue | `GET  {base}/api/trade2/data/stats` |
| Leagues | `GET  {base}/api/trade2/data/leagues` (returns PoE2 leagues only, `realm:"poe2"`) |

`{base}` = `https://www.pathofexile.com`. League ids are percent-encoded
(`Conquerors of Wraeclast` → `Conquerors%20of%20Wraeclast`). The `poe2/`
segment is required. `GET /api/trade2/data/leagues` currently returns
`Conquerors of Wraeclast`, `HC Conquerors of Wraeclast`, `Standard`, `Hardcore`.

There is no separate `onlineleague` status and no GraphQL endpoint for PoE2;
EE2 (Kvan7/Exiled-Exchange-2) uses exactly these REST endpoints.

## Search request body

```json
{
  "query": {
    "status": { "option": "online" },
    "name": "…",
    "stats": [
      {
        "type": "and",
        "filters": [
          { "id": "explicit.stat_3372524247", "value": { "min": 30 } },
          { "id": "explicit.stat_3299347043", "value": { "min": 40 } }
        ]
      }
    ],
    "filters": {
      "type_filters": {
        "filters": {
          "rarity": { "option": "rare" },
          "category": { "option": "accessory.amulet" },
          "ilvl": { "min": 60, "max": 80 },
          "quality": { "min": 10 }
        }
      },
      "trade_filters": {
        "filters": { "price": { "option": "chaos" } }
      }
    }
  },
  "sort": { "price": "asc" }
}
```

### Field notes (all verified)

* `query.status.option`: valid values `any`, `online`, `available`,
  `securable`. Anything else → `{"error":{"code":2,"message":"Unknown status type"}}`.
  `available` = listings available regardless of online state; `securable` =
  instant-buyout/securable listings (EE2 maps its `onlineleague` type here).
* `query.name`: item name (uniques). The API **validates** it against real item
  names: `"name":"test"` → `{"error":{"code":2,"message":"Unknown item name"}}`.
* `query.type` (optional): base type, e.g. `"Hardleather Coat"`.
* `query.stats[]`: array of stat groups. `type` ∈ `and | count | not | if`
  (EE2's union). Each filter is `{ "id": "explicit.stat_…", "value": { "min": 30, "max": 40 } }`
  with either bound optional and `value` omitted entirely for flag-like mods.
  * `{"type":"count","value":{"min":1},"filters":[…]}` = "at least N of these
    mods" — accepted by the API (EE2 serializes "any of these trade ids" and
    Mageblood legacies this way).
  * **`weighted` / `weighted_sum` / `or` group types do NOT exist**:
    `{"error":{"code":2,"message":"Invalid statgroup type type"}}` (HTTP 200
    body with an error object, note). Weighted totals are expressed by folding
    related stats into one API pseudo-stat (`pseudo.pseudo_total_elemental_resistance`
    etc.), which is what Exiled Exchange 2 and this crate's `pseudo` module do.
* `query.filters.type_filters.filters.rarity.option`: `normal`, `magic`,
  `rare`, `unique` (also `nonunique`/`uniquefoil` for foil uniques).
  `"currency"` is **not** a rarity → `{"error":{"code":2,"message":"Unknown rarity type"}}`.
  Currency/gem searches must use `type_filters.filters.category.option`
  (e.g. `"currency"`, `"gem.activegem"`, `"accessory.amulet"`, `"armour.chest"`).
* `query.filters.type_filters.filters.ilvl` / `.quality`: `{min?,max?}`.
* `query.filters.trade_filters.filters.price.option`: currency the listing is
  priced in (`chaos`, `exalted`, `divine`, …). Sending `"chaos"` is accepted;
  the builder only emits it for non-default currencies so cheap listings in
  other currencies are not filtered out.
* `sort`: `{"price":"asc"}` for cheapest-first; omit for relevance order.

### Real request/response (captured)

Request (exact body sent):

```json
{"query":{"status":{"option":"online"},"stats":[{"type":"and","filters":[{"id":"explicit.stat_3372524247","value":{"min":30}},{"id":"explicit.stat_3299347043","value":{"min":40}}]}],"filters":{"type_filters":{"filters":{"ilvl":{"min":60},"quality":{"min":0}}}}},"sort":{"price":"asc"}}
```

Response `HTTP 200`:

```json
{
  "id": "H4sIAAAAAAAAA22P0QqDMAxF_yXPMkrbTfRXhkiZHQSytpupTKT_vjhBhC1PSW7OTbLAyI7zCO0CMTHGAC3EQBg8lOorinZdgOfkRXJhgAruSOxfm4CDtP07Ed6QTyvQG1Prs7ba1jI7Ocp-tX-geBtVSvUf0k1jbK2s-YGsQF3pDnu3e_pDfUiRJtrZi5I3…",
  "complexity": 10,
  "result": [
    "7a36f983a18f3e933539106ae24666f0120e8c77bcf2d91a0996a1a424ea2322",
    "d5be7168013b7b6f4eb420c3d8af4d8f55766f7dcbd0a21036b889431185cdde",
    "…"
  ],
  "total": 10000
}
```

* `total` is capped at **10000** (the API returns at most 10000 ids).
* `id` is an opaque search id, valid for `fetch` and the trade-site URL
  `https://www.pathofexile.com/trade2/search/poe2/{league}/{id}`.

## Fetch request/response

`GET /api/trade2/fetch/7a36f983…,d5be7168…?query=H4sIAAAAAAAAA22P0QqD…`

The official site and EE2 batch ~10 ids per request. Response `HTTP 200`
(trimmed to one listing; full fixture in `crates/trade/golden/fetch_response.json`):

```json
{
  "result": [
    {
      "id": "7a36f983a18f3e933539106ae24666f0120e8c77bcf2d91a0996a1a424ea2322",
      "listing": {
        "method": "psapi",
        "indexed": "2026-12-19T13:51:12Z",
        "stash": { "name": "~price 1 regal", "x": 2, "y": 2 },
        "price": { "type": "~price", "amount": 1, "currency": "regal" },
        "account": {
          "name": "Odalric#2402",
          "online": { "league": "Conquerors of Wraeclast", "status": "afk" },
          "lastCharacterName": "UlrichDaggerP",
          "language": "en_US",
          "realm": "poe2"
        },
        "whisper": "@UlrichDaggerP Hi, I would like to buy your Kraken Veil Hardleather Coat listed for 1 regal in Conquerors of Wraeclast (stash tab \"~price 1 regal\"; position: left 3, top 3)"
      },
      "item": {
        "realm": "poe2",
        "verified": true,
        "w": 2, "h": 3,
        "league": "Conquerors of Wraeclast",
        "name": "Kraken Veil",
        "typeLine": "Kraken Veil",
        "baseType": "Hardleather Coat",
        "rarity": "Rare",
        "ilvl": 65,
        "identified": true,
        "properties": [ … rich lines with "values": [["…","…"]] … ],
        "requirements": [ … ],
        "implicitMods": [ { "description": "…", "hash": "stat.implicit.stat_…", "mods": [ … ] } ],
        "explicitMods": [
          {
            "description": "52% increased [Evasion|Evasion] Rating",
            "domain": "explicit",
            "hash": "stat.explicit.stat_124859000",
            "mods": [
              { "name": "Spectre's", "tier": "P6", "level": 33,
                "magnitudes": [ { "min": "43", "max": "55" } ] }
            ]
          },
          …
        ],
        "frameType": 2,
        "frameTypeId": "rare",
        "extended": { "dps": …, "hashes": … }
      }
    }
  ]
}
```

### Parsing notes

* Mod `hash` has the form `stat.{domain}.{tradeId}` (e.g.
  `stat.explicit.stat_124859000`); strip the leading `stat.` to get the trade
  stat id used in queries.
* Mod magnitudes are **strings** (`"43"`/`"55"`), tier is `P{prefix}` /
  `S{suffix}` style (`"P6"`), mod name is `mods[0].name` ("Spectre's").
* `listing.price` is absent for unpriced listings; `listing.fee` present means
  instant buyout. `listing.account.online` absent ⇒ offline;
  `status` is `"online"` or `"afk"`.
* `listing.whisper` is ready-made (already includes character + stash tab
  coords) — no need to build whisper text client-side.
* Item quality is in `properties` as a rich line named `"Quality"`.
* Sockets appear as `sockets: [{group, type: "S-R"|…, item: "rune"|…}]`
  (`null` for items without sockets, e.g. most armour).

## Errors

The API returns HTTP 200 **with an error object** for semantic query errors,
and HTTP 400/429 for others:

```json
{"error":{"code":2,"message":"Invalid query"}}
{"error":{"code":2,"message":"Invalid statgroup type type"}}
{"error":{"code":2,"message":"Unknown status type"}}
{"error":{"code":2,"message":"Unknown rarity type"}}
{"error":{"code":2,"message":"Unknown item name"}}
{"error":{"code":3,"message":"Rate limit exceeded; Please wait 60 seconds before trying again."}}
```

Rate limiting: a handful of requests per minute on the search endpoint
(observed: 5 quick searches then `code:3` with a 60 s wait). The client
throttles to ~1 req/s and retries 429 with backoff, honouring `Retry-After`.

## Trade-site deep links

* Query-prefilled: `https://www.pathofexile.com/trade2/search/poe2/{league}?q={urlencoded request JSON}`
* Existing search: `https://www.pathofexile.com/trade2/search/poe2/{league}/{searchId}`

Both forms match what EE2's `makeTradeLink()` produces.

## Mapping table (exilium-trade ↔ API)

| exilium model | API representation |
|---|---|
| `GroupKind::And` | `"type":"and"` |
| `GroupKind::Count(n)` | `"type":"count","value":{"min":n}` |
| `GroupKind::WeightedSum` | folded into a pseudo stat by `pseudo::fold_group`; leftovers serialize as `"and"` (API has no weighted type) |
| `SellerStatus::Any/Online/InstantBuyout/OnlineInLeague` | `any` / `online` / `securable` / `securable` |
| `Rarity::Normal/Magic/Rare/Unique` | `normal` / `magic` / `rare` / `unique` |
| `Rarity::Currency/Gem` | omitted (use `category.option` instead) |
| `TradeQuery::ilvl_min/max`, `quality_min` | `type_filters.filters.ilvl{min,max}`, `.quality.min` |
| `TradeQuery::category` | `type_filters.filters.category.option` |
| `TradeQuery::price_currency` | `trade_filters.filters.price.option` (only when ≠ `chaos`) |
| `TradeQuery::sort_by_price` | `"sort":{"price":"asc"}` |
| `StatId` | `explicit.stat_…` / `pseudo.pseudo_…` via `stats::STAT_TABLE` |

## Live verification log (2026-12-22)

| Probe | Result |
|---|---|
| `GET /api/trade2/data/leagues` | 200; PoE2 leagues incl. `Conquerors of Wraeclast` |
| `POST /api/trade2/search/poe2/Conquerors%20of%20Wraeclast` minimal body | 200, `{id, complexity, result[], total}` |
| `POST …/search/{league}` **without** `poe2/` prefix | 200 as well (both paths accepted; client uses `poe2/`) |
| `stats:[{"type":"count","value":2,…}]` | 200 (accepted) |
| `stats:[{"type":"weighted"…}]`, `"weighted_sum"`, `"or"` | HTTP 200 + `Invalid statgroup type type` |
| `status.option:"instant_buyout"` | `Unknown status type` |
| `status.option:"available"`, `"securable"` | 200 |
| `type_filters` w/ `rarity:"rare"`, `ilvl{min,max}`, `quality{min}` | 200 |
| `rarity:"normal"` | 200 |
| `rarity:"currency"` | `Unknown rarity type` |
| `category:"accessory.amulet"` | 200 |
| `trade_filters.price.option:"chaos"` | 200 |
| `name:"test"` | `Unknown item name` |
| `GET /fetch/{2 ids}?query={id}` | 200, `{result:[{id,listing,item}]}` (fixtures in `golden/`) |
| 6+ searches in a minute | `code:3` rate limit, 60 s wait |
| `cargo run --example live_search` | see README/CI note; requires network + respect for the rate limit |