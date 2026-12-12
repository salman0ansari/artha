# Comparative financial statements

Artha reads a local CSV you are authorized to use. It compares one instrument,
one scope and one frequency at a time. It does not fetch, store or redistribute
filings. The [example file](fixtures/statements.csv) is entirely synthetic.
The CSV is Artha's own normalized format, **not** NSE XBRL, an exchange download
or a provider response. The [compact fundamentals file](README.md#filings)
remains a separate six-metric reader.

## Compare two snapshots

From the repository root, run
`cargo test --locked --offline -p artha-research --test statements` after
caching dependencies. In Rust:

```rust
use artha_research::{
    Scope,
    statements::{Frequency, LineId, StatementKind, Unit, financials},
};

let report = financials(
    "crates/research/fixtures/statements.csv", "NSE:ALPHA", "2025-08-15",
    Scope::Consolidated, Frequency::Quarterly,
)?;
let income = report.statement(StatementKind::IncomeStatement);
let profit = income.lines.iter().find(|row| row.id == LineId::NetProfit).unwrap();
assert_eq!(report.periods[0].label, "Q1 FY2026");
assert_eq!(Unit::Lakh.format(profit.values_paise[0].unwrap()), "12.00");
```

Changing the cutoff to 1 September selects the corrected filing: profit becomes
INR 9 lakh. Its cash flow statement is absent. The earlier cash flow figures do
**not** reappear. For a March year-end, Q4 FY2025 and FY2025 both end on
31 March 2025, but the former covers three months and the latter twelve.

## Prepare a file

Copy the first line of the [fixture](fixtures/statements.csv) unchanged. Each
row is one complete version of the figures available for **one** interval.
Columns appear in this order:

1. `instrument,period_start,period_end,fiscal_year_end,period,scope,filed_on,version,unit`
2. Income: `revenue,other_income,total_income,total_expenses,finance_costs,depreciation,operating_profit,profit_before_tax,tax_expense,net_profit,total_comprehensive_income`
3. Balance sheet: `cash_and_equivalents,current_assets,non_current_assets,total_assets,borrowings,current_liabilities,non_current_liabilities,total_liabilities,equity,equity_and_liabilities`
4. Cash flow: `operating_cash_flow,investing_cash_flow,financing_cash_flow,net_change_in_cash,exchange_rate_effect,opening_cash,closing_cash`
5. `source`: a nonempty 1–256 byte reference to this version. Artha does not verify it.

Use Artha's exchange key, e.g. `NSE:ALPHA` or `BSE:900001`. Check the issuer
mapping yourself. Use `standalone` for the reporting entity or `consolidated`
for its group. A missing scope never falls back to the other.

### Dates and versions

- All dates use `YYYY-MM-DD`. Intervals are inclusive, from the first day
  of a month to the last day of a month. Enter the actual fiscal year-end
  **date** even when it falls after publication. FY labels use its ending year.
- Enter `annual` for a full twelve months ending on that date. Enter
  `q1`, `q2`, `q3` or `q4` for a discrete three-month interval ending
  nine, six, three or zero months before that date. March year-ends are not
  assumed. Do not relabel half-year, cumulative, trailing or stub figures.
- `filed_on` is the Indian civil date **this version became public**, on
  or after the period end. It is not the period label, board meeting date,
  exchange receipt time, provider refresh or download date. The cutoff includes
  the entire day in India, not just market hours. Same-day data might not
  have been available at an earlier trade.
- Mark `version` as `original` or `restated` from the source. The latest
  publication through the cutoff wins per instrument, scope, frequency and
  period end, regardless of file order. The flag describes the source, not
  precedence. A restatement can be the first supplied version. Represent
  historical comparatives revised in a later report with the later publication
  date, not the original one. Reject same-day ambiguity rather than inventing
  intraday order.

### Amounts and gaps

Every monetary column uses the row's **one** INR scale. Enter ungrouped decimal
digits, optionally a leading minus and a decimal fraction. No exponent, currency
symbol, plus sign, parentheses, rounding or sub-paise precision.

| `unit` | Rupees per unit | Maximum fractional digits | One paise |
| --- | ---: | ---: | ---: |
| `inr` | 1 | 2 | 0.01 |
| `lakh` | 100,000 | 7 | 0.0000001 |
| `crore` | 10,000,000 | 9 | 0.000000001 |

Return values are signed 64-bit integer paise. For example, `1.2` crore
and `120` lakh both yield `1200000000` paise. Use one display unit across
columns. Use a lossless integer reader for JSON values beyond the exact
integer range of JavaScript numbers.

- Use reported figures only. Income and cash flows cover the interval;
  balances are as at its end. Cash outflows and losses are negative.
  Opening and closing cash refer to the cash flow statement's own definition.
- `revenue` is revenue from operations. `depreciation` includes amortisation;
  finance costs and depreciation can already be included in total expenses.
  `net_profit` is total profit after tax, not comprehensive income or just
  the share attributable to parent owners. `equity` is total equity;
  `total_liabilities` excludes equity. Do not substitute equity capital for
  total equity, balance-sheet cash for closing cash or total debt for a
  differently defined borrowings figure.
- Each line is independent: Artha neither computes missing totals nor validates
  accounting identities. Keep classifications, accounting basis and signs
  comparable. Omit nonmatching, unavailable or per-share values. A blank cell
  becomes `None` / JSON `null`; reported zero stays zero. At least one amount
  per row is required.
- The newest period is first. Each statement's `available[i]` says whether
  any line is present for `periods[i]`, not whether that statement is complete.
  Inspect the corresponding `values_paise[i]` for each line. No eligible
  filing means no columns. The reader never inserts a synthetic period.

The [research input limits](README.md#input-limits) apply: regular non-symlink
file, UTF-8 with optional BOM, LF or CRLF, exact header, 1–50,000 rows,
4,096 bytes per row and 8 MiB total. Quote fields containing commas and double
embedded quotation marks. No controls, blank records or multiline fields.
Surrounding field whitespace is trimmed. A malformed record anywhere rejects
the file, including a later or unrelated record. `financials_csv` accepts the
same text in memory.

## Mapping notes for authorized data

- NSE lists [financial results](https://www.nseindia.com/companies-listing/corporate-filings-financial-results)
  and [integrated financial filings](https://www.nseindia.com/companies-listing/corporate-integrated-filing)
  with XBRL resources. A filing indexed by quarter can contain several contexts.
  Match the actual interval or balance date, reporting scope, unit and publication
  version. For example, [SEBI's April 2025 FAQ, section I, question 1](https://nsearchives.nseindia.com/web/sites/default/files/inline-files/SEBI%20_FAQs_23042025.pdf)
  distinguishes a half-year-end balance sheet from cash flows over six months.
  Those cash flows cannot fill a single quarter.
- The Upstox [income](https://upstox.com/developer/api-documentation/get-income-statement/),
  [balance sheet](https://upstox.com/developer/api-documentation/get-balance-sheet/)
  and [cash flow](https://upstox.com/developer/api-documentation/get-cash-flow/)
  schemas use an ISIN, statement scope and INR crore amounts. Their detailed
  `full_statement` histories are annual, even with a quarterly income summary.
  Check the instrument mapping, actual period, unit and meaning of each line
  before conversion. Parse decimals without passing through a binary float.
  A month/year label does not establish when that version became public.
  Without independent publication and revision evidence, keep the provider
  snapshot separate from this point-in-time dataset.
