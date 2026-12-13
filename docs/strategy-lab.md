# Historical strategy lab

The lab compares transparent rules on one dated price history. Every input is an authorized local dataset or an explicitly synthetic fixture. The lab cannot place orders, access brokerage credentials or run executable plugins. The installed Artha binary applies the rules.

For a fixed parameter grid and later, non-overlapping holdouts, see [Walk-forward tests](walk-forward.md).

## Try the bundled recipe set

```sh
cargo build --locked -p artha
target/debug/artha lab list
target/debug/artha lab check crates/cli/fixtures/strategy-demo.json
target/debug/artha --demo lab compare NSE:ALPHA --plugin crates/cli/fixtures/strategy-demo.json
target/debug/artha --demo --json lab run NSE:ALPHA \
  --plugin crates/cli/fixtures/strategy-demo.json --strategy trend
python3 -B scripts/smoke_strategy_lab.py target/debug/artha
```

The same smoke script runs in CI. It uses only synthetic data and a disposable
profile, checking recipe validation, independent walk-forward holdouts,
a stock-basket benchmark, and fractional crypto settlement without writing a
workspace. It also rejects an overlapping holdout and a mismatched quote asset.

Supply an existing local workspace with `--db` and omit `--demo` for your own authorized history. The simulation gate rejects research-only observations rather than silently switching datasets. In particular, [NSE website data is restricted for simulation](https://www.nseindia.com/static/nse-terms-of-use). Confirm your source permissions before importing data for a replay.

A plugin is an explicit versioned JSON recipe bundle with a stable ID, human-readable label, built-in strategy type, and bounded parameters. It contains no executable or dynamic-library path, imports no network data, and needs no shell. Unknown fields, invalid intervals, duplicate IDs and oversized requests fail validation. The default engine uses whole shares; cryptocurrency requires separate fractional-lot accounting rather than treating a coin as a share.

## What the data can test

| Inputs | Strategy families |
| --- | --- |
| Completed closes | Buy-and-hold reference; moving-average trends; relative strength, time-series momentum and mean reversion |
| Open, high, low and close | Range breakouts, Donchian/Keltner, stochastic signals, volatility regimes and trend stops |
| OHLC and volume | Volume-confirmed breakouts and money-flow rules |
| Several assets with common sessions | Ranked momentum or rotation, rebalancing, and pairs; requires a multi-asset execution model |
| Point-in-time fundamentals or event releases | Value, quality and earnings-event research; requires vintage-aware inputs and explicit publication dates |
| Licensed historical options/market depth data | Volatility spreads, market making and intraday execution research; daily candles are not a substitute |

Useful references include the [LEAN strategy library](https://www.quantconnect.com/docs/v2/writing-algorithms/strategy-library), [Time Series Momentum](https://www.aqr.com/insights/research/journal-article/time-series-momentum), and the original [pairs trading study](https://academic.oup.com/rfs/article-abstract/19/3/797/1646694). These are reference families, not a claim that all have been implemented or will be profitable. The live capability list is `artha lab list`.

Strategies use only completed observations; simulated changes execute at the next observed open, not the signal price. The report distinguishes trading costs, drawdown and open positions and shows a buy-and-hold reference. Missing holidays, unavailable sessions, splits, liquidity, taxes and corporate actions are not assumed away. Do not use a synthetic replay as evidence of a trading edge.
