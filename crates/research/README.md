# Offline filings, calendar and headline references

Three read-only views over explicit local CSV files. The fixtures are **entirely
synthetic**. Nothing is fetched, written to the market database, scheduled, or
sent to a broker. A source label is supplied by the file, not independently
verified. Keep real files private and use only data you are entitled to use.

## Reproduce the sample

From the repository root, run `cargo test --offline -p artha-research` after
the Rust dependencies are cached. For filings and calendar entries:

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

For these two views, every date is a valid `YYYY-MM-DD` civil date in India. **As of** means through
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

## [Headline references](fixtures/headlines.csv)

```csv
instrument,published_at_utc,issuer,publisher,headline,link
```

Supply only authorized **references** to public news or disclosures. Never
include article bodies, private links, tokens or attachment contents. The
issuer, publisher, timestamp and symbol mapping are user-supplied, not
independently verified. A row must use an exact canonical symbol, not an
ISIN or substring. A link covering several instruments needs one row for
each. A query can normalize case, but never guesses an issuer or crosses
exchanges.

```rust
use artha_research::{HeadlineIndex, headlines};

let file = "crates/research/fixtures/headlines.csv";
let page = headlines(file, "NSE:ALPHA", "2025-08-15T09:00:00Z", 0, 2)?;
assert_eq!((page.total, page.next_offset), (5, Some(2)));
let index = HeadlineIndex::load(file)?;
let later = index.page("NSE:ALPHA", "2025-08-15T14:30:00.125+05:30", 0, 2)?;
assert_eq!(later.total, 6);
```

- Publication: UTC `YYYY-MM-DDTHH:MM:SSZ`, with optional three-digit
  milliseconds (`.sssZ`). Use the actual release time, not a download date.
  The **inclusive** cutoff accepts that format, an equivalent IST timestamp
  ending in `+05:30`, or an Indian date. For example, `2025-08-15` includes
  publications through `2025-08-15T18:29:59.999Z`. No implied live coverage.
- The same instrument and normalized link identify one reference. Exact
  duplicates collapse; conflicting metadata, even on unselected rows, fails
  the input. Newest release first, then ascending URL for ties. Zero-based
  offset, 1–100 rows, `total` before paging and nullable `next_offset`.
  Keep one `HeadlineIndex` while paging to avoid file changes between reads.
- Issuer, publisher and headline are plain text (1–256 bytes each). Use a
  public ASCII `https://` link up to 2,048 bytes, not an IP literal, userinfo,
  nonstandard port, fragment, local hostname or signed download. URL checks
  are lexical only. They cannot verify a destination, DNS, privacy or
  entitlement. No links are followed, previewed or fetched.
- If authorized to normalize an existing [Upstox News response](https://upstox.com/developer/api-documentation/get-news/),
  verify each instrument-key mapping separately. Preserve `published_time`
  as Unix **milliseconds**, retain only `heading` and `article_link` alongside
  the publication time and verified labels, and omit summaries and images.
  The API documents the previous seven days, not historical archives or a
  right to redistribute. This CSV reader uses no API token.

## Input limits

Supply a regular file (not a symlink), UTF-8 with optional BOM, exact header
above, LF or CRLF, one record per physical line, 1–50,000 records, at most
4,096 bytes per record and 8 MiB total. Surround fields containing commas with
double quotes; double a literal quote inside quoted fields. Surrounding field
whitespace is trimmed. No control characters, blank lines, or multiline
fields. Source and title labels require 1–256 bytes. Invalid records, even
outside a query, reject the entire file. Filings and calendar entries reject
two revisions of the same identity on the same day. Reordering records does
not change valid results.
