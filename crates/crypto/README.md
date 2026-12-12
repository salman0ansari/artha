# Local crypto spot candles

The [synthetic fixture](fixtures/crypto.csv) has 90 daily BTC/INR bars, 90 daily BTC/USDT bars and 46 hourly ETH/BTC bars. Two hourly observations are deliberately absent. All prices and quantities are invented.

```csv
venue,pair,interval,start_utc,open,high,low,close,volume,source
DEMO,BTC/INR,1d,2025-02-01T00:00:00Z,5600000.00,5746524.00,5521600.00,5684000.00,0.87655535,synthetic
DEMO,ETH/BTC,1h,2025-02-01T00:00:00Z,0.03,0.031,0.029,0.0305,1.125,synthetic
```

A key such as `DEMO:ETH/BTC@1h` identifies a venue, spot pair and interval. Here the first price is 0.03 BTC per ETH, and the volume is 1.125 ETH. Artha keeps USD, USDT, INR and BTC distinct. A key is a local label, not evidence of an exchange listing.

## Prepare an authorized export

1. Select **completed** candles. Supply the interval **start** in UTC as `YYYY-MM-DDTHH:MM:SSZ`. A close is only known after its interval finishes. The importer validates the shape of the file, not the provider's publication time or whether an interval is final.
2. Use `1s`, `1m`, `3m`, `5m`, `15m`, `30m`, `1h`, `2h`, `4h`, `6h`, `8h`, `12h` or `1d`, aligned to the UTC grid. Daily starts are midnight UTC, including weekends. Do not relabel another timezone's daily bars.
3. Write prices in quote units per base unit and volume in base units. Use unsigned ordinary decimals with up to eight fractional digits. Prices must be positive, with open and close inside the range. Volume can be zero but cannot be blank. Extra precision, exponents, signs and thousands separators are rejected. JSON uses exact decimal strings.
4. Use distinct uppercase alphanumeric asset codes (1–16 characters). Venue codes allow 1–24 uppercase letters or digits, with internal hyphens or underscores. NSE and BSE are reserved. Give each series one nonempty source label of up to 256 UTF-8 bytes. Only this final field may be quoted, with doubled quotes inside. Do not put credentials in it.
5. Order rows by increasing start time **within each series**. Interleaved series are fine. Duplicate starts, conflicting provenance or any malformed row reject the whole file before filtering. Keep the exact header, one UTF-8 record per line, at most 4,096 bytes per record, 32 MiB per file, 250,000 rows and 2,048 series. Use a regular file, not a symlink.

`read_csv` accepts a reader; `load_csv` accepts a local path. `Series::window` includes both bounds by candle start; a date covers the entire UTC day. `missing_before` and `missing_intervals` count absent slots between observed starts inside the selected range. Their cause is unknown. No missing candle is manufactured and no equity trading calendar is applied.

`Series::inr_daily` is an optional adapter for 1d INR data with every OHLC price exactly representable in integer paise. Volume is in 10⁻⁸ base units. It rejects incompatible units or overflow and never writes crypto observations into the NSE/BSE database.

## Data rights and formats

Only use data you have permission to process. Keep private exports out of the repository. This crate has no network client, account login or order routing, and does not read raw provider files directly.

For example, [Kraken's archive format](https://support.kraken.com/articles/360047124832-downloadable-historical-ohlcvt-open-high-low-close-volume-trades-data) uses headerless UNIX-time OHLC, base volume and trade count. Trade count is not volume. The [REST format](https://docs.kraken.com/api-reference/market-data/get-ohlc-data) includes a still-forming last candle; exclude it. Public availability does not grant redistribution rights. Check [the provider's applicable terms](https://www.kraken.com/legal/global-terms), particularly restrictions on automation, redistribution and commercial use.

Run `cargo test --locked -p artha-crypto` from the workspace root.
