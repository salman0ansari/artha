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
