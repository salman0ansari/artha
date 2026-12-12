# Local research performance baseline

Reproduce with Python 3, a release CLI, and no network or credentials:

```sh
cargo build --locked -p artha --release
python3 -B scripts/benchmark_local.py --binary target/release/artha --symbols 500 --sessions 500 --runs 5
```

The generator writes invented weekdays and prices to a temporary workspace. It checks observed counts, missing data, and provenance; the files are removed when the run finishes. This is not a reconstruction of the exchange calendar or price history.

## One Linux x86_64 cloud run

500 symbols × 500 observations (250,000 rows); 27.0 MB CSV and 35.7 MB SQLite file. Rust 1.100.1 release build and Python 3.12.16. Timings include CLI startup and JSON output; each query has one warm-up and five measured runs, shown as medians. Import and replay are single measurements.

| Operation | Measured time |
| --- | ---: |
| First CSV import | 1.11 s |
| Duplicate replay | 1.08 s |
| Coverage, whole market | 114.61 ms |
| Coverage, 16-symbol watchlist | 177.31 ms |
| Most recent observed close | 3.32 ms |
| Volume filter, 500 results | 276.79 ms |
| Exact-date comparison, 31 peers and one benchmark | 2.99 ms |

These are historical repeatability baselines, not competitor or desktop-rendering benchmarks.

## Watchlist coverage after scoped index lookups

A paired Linux x86_64 run used the same disposable database of 250,000
invented observations and the same release compiler (Rust 1.100.1) for both
versions. Each case includes CLI startup and JSON output. Seven samples per
binary, with the A/B order alternated after warm-up, gave these medians:

| Coverage query | Before | Indexed watchlist |
| --- | ---: | ---: |
| Whole workspace | 110.42 ms | 111.48 ms |
| 16-symbol watchlist | 124.19 ms | 32.24 ms |
| Same watchlist with a historical cutoff | 76.74 ms | 20.56 ms |
| 2-symbol watchlist, including one with no history | 107.75 ms | 27.58 ms |

Every timed response matched the original JSON byte for byte and the workspace
file was unchanged. The query starts with the selected watchlist and seeks each
member's bounded history using the existing SQLite primary key. No schema
migration or new index is needed. A full-workspace lookup still establishes
the latest stored date, so the figures are not latency guarantees.

Build the parent and updated versions in separate checkouts using
`cargo build --locked -p artha --release`, then run with Python 3.11 or newer:

```sh
python3 -B scripts/benchmark_coverage.py --before /path/to/old/artha \
  --after /path/to/updated/artha --runs 7
```

Use trusted locally built executables. The benchmark runs without tokens or
a live data source and checks that historical and unpriced rows stay intact.

## Compare peers

```sh
cargo run --locked -p artha -- --demo market compare --benchmark NSE:ALPHA \
  --from 2025-05-08 --through 2025-05-09 NSE:BETA NSE:GAMMA
```

Comparisons use unadjusted closes on the two dates you name, from one SQLite snapshot. A missing close is not replaced by a different date. A missing benchmark suppresses benchmark-relative values without suppressing available peer returns. This is closing-price movement, not total return; splits and dividends are not adjusted.
