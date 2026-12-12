# Local prices and watchlists

A quote is the **last imported daily bar**, not a live price. Check the date and
source before comparing instruments: they may end on different days. Artha
does not infer market holidays, fill gaps, or adjust prices for splits or
dividends. Use only data you have permission to process and store. A software
license does not grant rights to market data.

## Try an isolated import

The following example uses invented prices. Run it in a POSIX shell from the
repository root. It creates a temporary workspace, not your normal one.

```sh
scratch=$(mktemp -d)
db="$scratch/example.sqlite3"
cat > "$scratch/prices.csv" <<'CSV'
instrument,date,open,high,low,close,volume,source
NSE:EXAMPLE,2025-01-02,102.24,105,101.50,104.32,25000,fixture-A
NSE:EXAMPLE,2025-01-03,104.10,106,103,105.50,28100,"fixture-B, revised"
CSV

cargo run --locked -p artha -- --db "$db" import "$scratch/prices.csv"
cargo run --locked -p artha -- --db "$db" --json quote NSE:EXAMPLE
cargo run --locked -p artha -- --db "$db" watch add Default NSE:EXAMPLE
cargo run --locked -p artha -- --db "$db" watch show Default
```

Expect two inserts, a last close of `10550` paise on `2025-01-03`, and just
`fixture-B, revised` as that quote's source. Repeating the import counts two
duplicates. The desktop uses the `Default` watchlist; named lists are
case-sensitive and may include symbols without prices. Removing a member
does not remove its history or the list itself.

For a no-file tour, use `cargo run --locked -p artha -- --demo quote NSE:ALPHA`.
The built-in demo contains 90 invented weekdays for four example keys in
memory. Its `Synthetic demo` label is reserved. The CLI refuses writes in
demo mode. A CSV you supply, including the example above, is treated as an
import, not as built-in demo data.

## CSV contract

Use the exact header above and at least one data row. Each row represents
one instrument on one trading date.

| Field | Accepted input |
| --- | --- |
| `instrument` | `NSE:` plus 1–24 ASCII letters, digits or `&_.-` with alphanumeric ends, or `BSE:` plus six digits, first digit nonzero. Outer spaces are trimmed and letters uppercased. Syntax is checked, not listing status or identity. |
| `date` | Valid `YYYY-MM-DD` calendar date, years 0001–9999. No timestamp or timezone conversion. |
| `open,high,low,close` | Positive INR, digits plus an optional decimal point and one or two fractional digits. Both open and close must fall within low and high. No rounding, signs, currency marks, grouping or exponents. Maximum `92233720368547758.07` INR. |
| `volume` | Integer from 0 to 9223372036854775807. No signs, decimals or separators. |
| `source` | Required, case-sensitive label, 1–256 UTF-8 bytes after trimming. Use a short non-sensitive batch identifier. |

- UTF-8, optional leading BOM, LF or CRLF; final newline optional. Exactly
  eight fields per line. Double-quote fields containing commas and write a
  literal quote as `""` inside a quoted field. Blank lines, multiline fields,
  tabs and other control characters are rejected.
- Maximum **16 KiB per physical line** and **128 MiB per file**, including
  header and line endings. At most **1,000,000 data rows**, counting duplicates.
  For larger inputs, split at row boundaries and repeat the header. Each file
  commits independently.
- Rows may arrive out of order. The key is the normalized instrument and date.
  Equal OHLCV values count as duplicates; a different source adds provenance
  without another price. A different value in any OHLCV field is a conflict.
  Conflicts, malformed records, read failures and exceeded limits roll back
  the whole batch, including new source associations. Data row 1 is the first
  row **after** the header. Correct the file and retry; imports do not overwrite
  existing prices. Keep incompatible series in separate workspaces.

## What the source means

CSV labels are user assertions, not verified signatures. A quote lists only
the sources attached to its exact day; a history can span several sources.
CSV import does not automatically save the input path or hash the file.
Do not put credentials, account details or personal paths in a label: it is
stored and may appear on screen and in JSON.

[Source adapters](data-sources.md) distinguish `upstox-local` (saved response)
from `upstox-https` (explicit optional request). Their daily bar labels include
the requested key, interval, date range and SHA-256 digest of the input.
`amfi-nav-local` identifies a separate NAV report, not OHLCV history. A digest
can distinguish inputs, not verify their origin, contents or mapping.

## Location, privacy and compatibility

`artha path` prints the selected market database path without creating it.
An explicit `--db FILE` wins over `ARTHA_DB`; relative paths use the current
working directory. If neither is set, the path is `artha/market.sqlite3`
under the local data directory:

- Linux: absolute `$XDG_DATA_HOME`, otherwise `~/.local/share`
- macOS: `~/Library/Application Support`
- Windows: the Local AppData folder, typically `%LOCALAPPDATA%`

Use a trusted private directory outside the checkout. SQLite data, watchlist
names (1–64 UTF-8 bytes), source labels and temporary journal files are **not
encrypted** by Artha. On Unix, new directories request mode `0700`, new
workspace files `0600`. Existing permissions are not tightened. On other
platforms check the folder's access controls. Artha rejects a symlink as the
workspace file and rejects hard-linked files on Unix. Do not commit, sync
publicly or share the database, exports, backups or credentials.

Opening a missing or empty workspace initializes schema 1 (application ID
`0x41525448`). This can create an empty database even if the following import
fails. Existing schema-1 workspaces retain their data. Other applications,
unknown versions and incomplete core tables are rejected rather than
migrated or reset. Close all clients and back up the workspace before an
upgrade. If rejected, keep the original intact and open a different file
with `--db`; do not edit the version tags to force it open.
