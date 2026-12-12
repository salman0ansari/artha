# Local market overview

This crate answers two separate questions: how the instruments in a supplied
universe moved on one date, and which dated macro or institutional figures
had been published by that date. It does not fetch data or modify the database.

From the repository root, with daily bars already loaded:

```rust
let report = artha_overview::overview(
    &bars, "crates/overview/tests/fixtures/sectors.csv", "2025-05-09",
)?;
let releases = artha_overview::observations(
    "crates/overview/tests/fixtures/observations.csv", "2025-05-09",
)?;
```

Both examples use **invented** records. The first file matches Artha's four demo
instruments. The second shows two flow figures and a macro release; its later
revision is not visible until May 12.

## Universe and breadth

[Sector file](tests/fixtures/sectors.csv):
`instrument,effective_on,published_on,sector,source`

Use stable local keys such as `NSE:ALPHA` or `BSE:900001`. Key normalization
does not verify a listing, reconcile renamed symbols or merge dual listings.
Each active key is counted separately. Supply one key per issuer if that is the
universe you intend. The source identifies the classification, not the prices.

Only assignments both effective and published by the cutoff qualify. For each
key the latest effective date wins, then the latest publication for that date.
An explicit `-` sector removes a key. Blank sectors are errors. Keys with a
visible bar but no active mapping are listed in `unmapped`, outside the totals.

The current session must match **exactly** the selected date. The comparison
session is the latest earlier date observed anywhere in the active universe.
This is not a holiday calendar. An incomplete file can skip a trading day.

| Status | Included in returns? |
| --- | --- |
| Advanced, declined or unchanged | Yes. Closes exist on both dates. |
| Stale | No close on the selected date; last known close shown with its date. |
| Missing | No bar on or before the selected date. |
| No baseline | A current close, but no close on the common earlier date. |

Return in percent is `100 × (current − previous) / previous`. Both the sector
and overall means weight each comparable **instrument** equally. For example,
returns of +10%, −4% and one stale member give +3% on 2 of 3, not +2%. No
comparisons means null. Ranking uses exact integer cross-products, not rounded
percentages. Ties share a rank (1, 1, 3), then sort by instrument.

These results describe local coverage, not an exchange index. Bars do not carry
a publication or revision date; historical corrections may already be present.
No split, dividend or other adjustment is applied. Inconsistent price bases can
create artificial moves.

## Separate dated observations

[Observation file](tests/fixtures/observations.csv):
`kind,series,observed_on,published_on,unit,value,source`

- `macro` accepts `percent`, `bps`, `index`, `ratio`, `count` or `INR`.
  Use one consistent unit per kind and series. Counts are unsigned integers.
- `fii` and `dii` require signed amounts in **rupees**, not lakhs or crores.
  Label the scope and convention in the series, e.g. `Equity net inflow`.
  No buying/selling sign, aggregation or category conversion is inferred.
- Decimal values retain their source precision (up to 18 whole and 8
  fractional digits). INR values must convert exactly to integer paise,
  with at most two fractional digits and magnitude at most `i64::MAX` paise.
  No exponents, grouping, currency symbols, plus signs or missing values.
- Observation dates cannot follow publication dates. The newest visible
  revision wins per kind, series and observation date. The result includes
  **all** visible dates, newest first, without forward fills.

## Input limits

Both files must be regular local UTF-8 files with the exact header. Use commas
or tabs consistently. Quoted fields may contain commas and doubled quotes, not
newlines or control characters. Labels are trimmed and case-sensitive. Dates
are `YYYY-MM-DD` at end of day in India. Each file supports up to 8 MiB, 50,000
records and 4,096 bytes per record. The overview accepts up to 1,000,000 bars
and 50,000 unmapped keys. Invalid rows, ambiguous same-day revisions and
duplicate instrument/date bars fail the entire request, including hidden rows.
