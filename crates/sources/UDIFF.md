# NSE cash-market UDiFF: one local daily snapshot

Inspect an already extracted, authorized **CM-UDiFF Common Bhavcopy Final**
CSV. The reader has no downloader, archives, account, or API key. It never
connects to an exchange. The repository contains only invented examples.

From the repository root:

```sh
cargo run -p artha -- source nse-udiff crates/sources/tests/fixtures/synthetic-nse-udiff.csv --json
```

The example yields two bars for 2025-01-02. `NSE:ALPHA` closes at ₹101.25
and `NSE:Z&Z` at ₹20.60. A T0 record for ALPHA is counted separately, and
one untraded EQ record produces no bar. No workspace is needed to inspect it.

For an authorized input, review the date, row count and exclusions first. Add
`--import` only if your terms permit private local storage. Keep research-only
data in its own workspace. Artha commits bars and their source labels together.
A conflicting bar for the same instrument and date cancels the entire import.

## Supported profile

- One 34-column table in the exact order shown by the
  [synthetic fixture](tests/fixtures/synthetic-nse-udiff.csv), with an ASCII
  header and rows. An initial UTF-8 BOM, CRLF or LF endings, and a missing
  final newline are accepted. Quoted fields may contain commas and doubled
  quotes, but records cannot span lines. Limits: 16 MiB, 50,000 records
  including excluded rows, and 4,096 bytes per data line excluding its ending.
- Every record must identify `NSE`, `CM`, `STK`, session `F1`, and the same
  `TradDt` and `BizDt` in `YYYY-MM-DD`. No expiry, strike or option fields.
  Multiple sessions, other venues, interim reports and legacy bhavcopies
  are outside this profile. Verify that your file is final before importing it.
- Only `SctySrs=EQ` maps to `NSE:<TckrSymb>`. Other series count toward
  `skipped_non_eq`; their prices and identifiers are not imported or validated.
  EQ symbols, numeric exchange tokens and Indian-format ISINs must each be
  unique within the snapshot, even for untraded records. This checks syntax,
  not the ISIN check digit, listing, security type or history of symbol changes.
- `TtlTradgVol` is a count, not turnover. Zero volume and zero trades count
  toward `skipped_untraded`, even if a prior close is present. If just one is
  zero, the file fails validation. A file with no eligible trades fails too.
- The four stored prices are `OpnPric`, `HghPric`, `LwPric` and `ClsPric`,
  in rupees. The close is neither the last trade nor the settlement price.
  Extra trailing zeroes up to six decimal places are allowed. Nonzero fractions
  of a paise, invalid ranges and integer overflow are rejected. No prices are
  adjusted or filled. Unused descriptive and reserved fields are not stored.

Each imported bar carries `nse-udiff-local:CM:EQ:<date>:sha256:<digest>`.
The digest covers the exact uncompressed bytes, including excluded rows. It
cannot authenticate the source, establish completeness or grant permission.

## Data rights and format references

Use only files you are authorized to process. [NSE’s terms](https://www.nseindia.com/static/nse-terms-of-use)
restrict reuse and prohibit automated collection and using website data in
virtual trading or simulations. Do not redistribute the input or its data.
Use independently authorized data or synthetic examples for simulations.

[NSE reports](https://www.nseindia.com/all-reports) identify the current report.
See [NSE’s file-format index](https://www.nseindia.com/static/resources/forms-formats-members),
[SEBI’s UDiFF guidance, section 2.3](https://nsearchives.nseindia.com/web/sites/default/files/inline-files/UDiFF%20guidance%20document_Ver1.0.pdf)
and the [harmonised exchange workbook](https://www.msei.in/sx-content/static/downloads/UDiFF/UDiFF%20Trade%20and%20BhavCopy%20file%20formats_Version%201.0.xlsx)
(`Bhavcopy file` and `Standard Value List_latest`). Tests exercise the documented
profile with invented records, not a downloaded market file.
