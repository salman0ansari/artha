# Offline filings and calendar

Two read-only views over explicit local CSV files. The fixtures are **entirely
synthetic**. Nothing is fetched, written to the market database, scheduled, or
sent to a broker. A source label is supplied by the file, not independently
verified. Keep real files private and use only data you are entitled to use.

## Reproduce the sample

From the repository root, run `cargo test --offline -p artha-research` after
the Rust dependencies are cached. These are the two library calls:

```rust
use artha_research::{calendar, fundamentals};

let filings = fundamentals(
    "crates/research/fixtures/fundamentals.csv", "NSE:ALPHA", "2025-08-15",
)?;
let events = calendar(
    "crates/research/fixtures/calendar.csv", "2025-08-15", "2025-09-30",
)?;
```

On 15 August the latest ALPHA quarter shows a 10% net margin; on 1 September
the correction changes it to 7.5%. The 15 August calendar shows four events.
The ALPHA briefing has moved to 28 August; the BSE meeting cancellation
announced on 19 August is not yet known.

Every date is a valid `YYYY-MM-DD` civil date in India. **As of** means through
the end of that day, not market open or close. Do not use same-day values as
information available before a trade. There is no clock or intraday ordering.
An empty result means no matching published records, not that the underlying
company or event does not exist.

## [Filings](fixtures/fundamentals.csv)

```csv
instrument,period_start,period_end,scope,filed_on,revenue_inr,net_profit_inr,debt_inr,equity_inr,current_assets_inr,current_liabilities_inr,source
```

- `instrument` uses Artha's exchange-qualified key, e.g. `NSE:ALPHA` or
  `BSE:900001`. Keys validate syntax, not listing or issuer identity.
- Use `standalone` or `consolidated`. Revenue and after-tax profit cover
  the inclusive reporting interval. Use end-of-period balances for debt,
  equity, current assets and current liabilities. Keep definitions consistent.
- `period_start <= period_end <= filed_on`. Use the date this **version**
  became public. For each instrument, interval and scope, select the latest
  filing on or before the cutoff. Each revision replaces the full row, never
  fills blanks from an earlier filing. Results are newest period end first.
- Enter whole **rupees**, not lakhs or crores, with optional one or two
  decimal places. No grouping, currency sign, exponent or rounding. Only
  net profit and equity can be negative. Magnitudes must fit a signed 64-bit
  paise count. At least one metric is required. Blank is missing, not zero.
- Outputs use exact integer paise for amounts. Derived ratios use floating
  point and no annualization. Missing operands or a nonpositive denominator
  give `None` (JSON `null`). A reported zero numerator remains zero when its
  denominator is positive. A loss can produce a negative margin.

| Output | Calculation |
| --- | --- |
| `net_margin_pct` | 100 × net profit ÷ revenue |
| `debt_to_equity` | debt ÷ equity |
| `current_ratio` | current assets ÷ current liabilities |

## [Calendar](fixtures/calendar.csv)

```csv
event_id,announced_on,event_date,status,kind,instrument,title,source
```

Use a stable, case-sensitive `event_id` per occurrence (1–64 ASCII letters,
digits, periods, hyphens or underscores). Reuse that ID for reschedules or
cancellations. Supply the full record for each announcement, including its
scheduled date. `announced_on` must not follow `event_date`.

- `macro` and `policy`: leave the instrument blank.
- `earnings` and `corporate`: supply a valid exchange-qualified instrument.
- Latest announcement per ID known by the cutoff wins. `cancelled` removes
  the event; `scheduled` keeps it if its updated date lies between `as_of`
  and `through`, inclusive. Results are ordered by event date, then ID.
  A schedule does not confirm that an event occurred or imply a market holiday.

## Input limits

Supply a regular file (not a symlink), UTF-8 with optional BOM, exact header
above, LF or CRLF, one record per physical line, 1–50,000 records, at most
4,096 bytes per record and 8 MiB total. Surround fields containing commas with
double quotes; double a literal quote inside quoted fields. Surrounding field
whitespace is trimmed. No control characters, blank lines, or multiline
fields. Source and title labels require 1–256 bytes. Invalid records, even
outside a query, and two revisions of the same identity on the same day
reject the entire file. Reordering records does not change valid results.
