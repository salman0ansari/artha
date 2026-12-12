# Data sources

Artha’s default source adapters read local files. They do not fetch a feed, scrape
websites, or refresh data in the background. This repository grants no rights to
a market data feed. Use only inputs you have permission to process. Keep your
database, exports and credentials private.

## Try the readers offline

Run these from the repository root. The files contain invented data and require
no account. These commands do not import bars. Add `--json` for structured output.

```sh
cargo run --locked -p artha -- source nse-udiff crates/sources/tests/fixtures/synthetic-nse-udiff.csv
cargo run --locked -p artha -- source amfi crates/sources/tests/fixtures/synthetic-nav.txt
cargo run --locked -p artha -- source upstox-file crates/sources/tests/fixtures/synthetic-days.json \
  NSE:EXAMPLE 'NSE_EQ|INZ000000000' 2024-02-28 2024-02-29
```

The UDiFF fixture contains two included synthetic EQ bars. The NAV report has
two schemes, one with a missing NAV. The Upstox response returns two daily bars. The quoted key is a placeholder, not a
verified listing. Do not use these examples with a real portfolio or online.

## NSE: inspect an authorized local closing-price CSV

`artha source nse-udiff FILE` accepts a supported, already extracted NSE cash-equity
UDiFF CSV. Use `--import` only for a copy you have permission to process for
research. Artha does not download, unzip, or serve the file. See the
[adapter profile](../crates/sources/UDIFF.md) for the fields and deliberately
narrow supported format.

[NSE's terms](https://www.nseindia.com/static/nse-terms-of-use) restrict automated
collection and using website observations in simulations. This source is tagged
research-only. Backtests reject a history containing a tagged bar, and paper-book
marking withholds its latest tagged close instead of substituting an older one.
Reimporting an identical row under another source adds provenance; it does not
remove the research-only tag. For simulations use the synthetic demo or a
separate workspace with data you are authorized to use for that purpose.

`artha coverage` shows the latest stored session, samples of dated provenance, and
which watchlist members have no data. It does not imply real-time coverage.

## AMFI: inspect a local NAV report

`artha source amfi FILE` accepts the **Latest NAV** text layout, not the separate
NAV History export. See [AMFI’s report selector](https://www.amfiindia.com/net-asset-value/nav-download)
and [complete report format](https://portal.amfiindia.com/spages/NAVAll.txt).
[AMFI’s terms](https://www.amfiindia.com/terms-of-use) restrict reuse and bulk
storage. The command does not download a report or save NAVs in the workspace.

- UTF-8, semicolon-delimited, up to 16 MiB and 100,000 rows. The current eight
  fields are scheme code, two ISIN fields, name, plan, option, NAV and date.
  Legacy six-field reports omit plan and option; both stay null.
- Each scheme keeps its own effective date. NAV is a decimal INR string, not
  rounded to paise. Blank, `-`, `NA`, `N.A.` and `N/A` mean null, not zero.
  A reported `0.0000` remains `"0.0000"`.
- The reader rejects malformed records and repeated scheme-code/date pairs
  rather than returning a partial report.

## Upstox: inspect or import daily equity bars

`artha source upstox-file FILE INSTRUMENT INSTRUMENT_KEY FROM TO` reads a saved
[V3 historical candle](https://upstox.com/developer/api-documentation/v3/get-historical-candle-data/)
response for `days/1`. Add `--import` only to save the bars to your local workspace.
The [API usage policy](https://upstox.com/developer/api-documentation/api-usage-policy/)
allows private analysis and local storage, not serving the data to others.

**Verify the mapping before import.** Check the symbol or BSE scrip code and
ISIN against an authorized instrument master for the period. Artha checks the
key format and exchange (`NSE:` with `NSE_EQ|`, `BSE:` with `BSE_EQ|`), not the
ISIN check digit, listing or symbol-to-ISIN match. The candle array cannot
confirm the identity. Quote the key so the shell does not interpret `|`.

Dates are inclusive `YYYY-MM-DD`, at most 366 calendar days. Both readers
accept up to 512 KiB of JSON. Each candle needs a midnight IST timestamp
(`T00:00:00+05:30`), OHLC in rupees, volume and open interest. Artha stores
OHLC as integer paise and does not store open interest. It rejects invalid,
duplicate or out-of-range candles. It does not fill gaps or adjust for corporate
actions. The latest observation need not be current.

### Optional authenticated request

Build with `cargo build -p artha --features upstox`. Only
`artha source upstox INSTRUMENT INSTRUMENT_KEY FROM TO [--import]` uses the
network. Supply your own authorized token privately through the process
environment variable `ARTHA_UPSTOX_ACCESS_TOKEN`. Never put it in command
arguments, shell history, shared logs or repository files. Clear it after use.

Each invocation makes at most one HTTPS GET to `api.upstox.com` for the given
key and dates. For a separate, import-free last-traded snapshot, see [read-only
live quotes](live-quotes.md). Redirects, proxies and retries are disabled. The client has a
15-second timeout and allows one request at a time, at least two seconds apart
**within one process**. Separate CLI runs do not share a limiter. Follow the
provider’s limits; there is no token refresh or order placement.

## Provenance

Each batch includes a SHA-256 digest of the exact input bytes. Its source label
distinguishes `nse-udiff-local`, `amfi-nav-local`, `upstox-local` and `upstox-https`. Upstox labels
also record the supplied key, interval and requested dates. A digest detects
byte changes; it does not authenticate a file, verify its mapping or guarantee
complete coverage. Tests use synthetic data and never send an authenticated
request.
