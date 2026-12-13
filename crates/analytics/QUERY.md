# Screen expressions

Find instruments whose latest close is above their 20-session average, with
a five-session gain of at least 2% and volume of at least 100,000:

```text
close > sma20 AND return5_pct >= 2 AND volume >= 100000
```

Each comparison begins with a field. Use `<`, `<=`, `=`, `!=`, `>=` or `>`.
Separate comparisons with whitespace around `AND`. Names and `AND` are
case-insensitive. The whole expression must fit in 512 ASCII bytes, including
whitespace, and contain 1 to 12 comparisons. There is no `OR`, arithmetic,
grouping or SQL.

| Left side | Allowed right side | Example |
| --- | --- | --- |
| `close`, `sma20`, `sma50` | Another price field or nonnegative INR with up to two decimal places | `sma20 > sma50 AND close >= 102.25` |
| `return1_pct`, `return5_pct`, `return20_pct` | Another return field or a percentage | `return1_pct > -1.5 AND return5_pct > return20_pct` |
| `volume` | Nonnegative whole number | `volume >= 50000` |
| `rsi14` | A number between 0 and 100 inclusive | `rsi14 >= 40 AND rsi14 < 60` |

Write plain decimal numbers without currency symbols, grouping, exponents,
a leading plus or a percent sign. RSI and return limits accept up to eight
fractional digits. Comparisons use unrounded data. Price, SMA and volume
comparisons are exact. RSI and returns use the same floating-point values as
the [indicators](README.md), so use a range to match a rounded display value.

All comparisons and any separate screen flags must pass for the same latest
row. A missing value fails even `!=`: for example, `close != sma50` excludes an
instrument with fewer than 50 sessions. Conflicting comparisons simply yield
no matches. Different instruments can have different latest dates.

For library use, parse once with `ScreenQuery::parse`, then call
`screen_query(&bars, &filter, &query)` for each history or one combined set.
Use `ScreenQuery::default()` to skip expressions. Validate `filter` before
streaming if the input might be empty.

## Screen through a trading date

```sh
artha --demo screen --as-of 2025-02-01 --query 'close > sma20'
artha --db prices.sqlite3 --json screen --as-of 2025-02-01 --min-volume 100000
```

`--as-of YYYY-MM-DD` excludes later bars **before** computing indicators and
filters. The cutoff is inclusive. Each result shows its own last observation
date (`latest.date` in JSON), which may be older than the cutoff. Missing
sessions are never filled, and symbols with no qualifying history are omitted.

This is research, not a backtest. One snapshot of the stored bars includes
any later corrections or backfills to earlier dates. It cannot tell you what
was known then or reconstruct historical membership. The stored universe
may have survivorship bias. The demo runs in memory; dated file screens
open an existing Artha workspace read-only and reject WAL mode to avoid
creating SQLite sidecars.

## Save filters and rerun them

```sh
artha screen --save-recipe trend.json --query 'close > sma20' --min-volume 50000
artha --demo screen --recipe trend.json --as-of 2025-02-01
artha --demo --json screen --recipe trend.json
```

The first command writes [this recipe](../cli/fixtures/screen-demo.json)
without opening a workspace or running a screen. Use a **new** local `.json`
file in an existing private directory. Artha never replaces a file. In the
synthetic demo, the dated run matches BSE:900001 and NSE:ALPHA on January 31;
the latest run matches BSE:900001 and NSE:GAMMA instead.

A recipe is a single UTF-8 JSON object of at most 4,096 bytes. Set `version`
to `1` and include at least one filter: `query` (above), `min_volume` (whole
number), `min_return_pct` / `max_return_pct` (one-session percentages),
`min_rsi` / `max_rsi` (0–100), or `above_sma_20` (boolean, default false).
Bounds are inclusive. Omit unused fields; unknown, duplicate and null fields
are rejected. No prices, results, paths or credentials are saved.

Use `--recipe` **instead of** inline filter flags. Choose `--as-of` only
when running. Without `--demo`, recipe runs require an existing workspace
and use the same read-only rules as dated screens, even without a cutoff.

## Screen a local watchlist

```sh
artha --db prices.sqlite3 screen --watchlist focus --min-volume 10000
artha --db prices.sqlite3 --json screen --watchlist focus --recipe trend.json --as-of 2025-02-01
```

`--watchlist` uses **today’s local membership**, not a reconstruction of the
list at `--as-of`. The cutoff applies only to bars. Each match retains its
actual last observation date. Members with no history through the cutoff are
omitted; use `coverage --watchlist focus` with the same cutoff to see them.
An empty list produces no matches. An unknown name is an error.

Choose the list at run time, never in a recipe or with `--save-recipe`.
Watchlist screens open an existing workspace read-only, not `--demo`.
