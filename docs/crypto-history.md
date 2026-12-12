# Crypto history

Artha reads local spot candles with an explicit venue, pair and UTC interval. BTC/INR, BTC/USDT and ETH/BTC are different markets and units. The default terminal does not contact a venue, create accounts or trade crypto.

```sh
cargo run --locked -p artha -- --demo crypto list
cargo run --locked -p artha -- --demo crypto history 'DEMO:ETH/BTC@1h' --limit 12
cargo run --locked -p artha -- crypto list --file authorized-candles.csv
```

The demo contains invented data, including missing candles. Numeric output preserves exact decimals and distinguishes quote-asset prices from base-asset volume. Date ranges use candle starts in UTC; an interval with no candle is reported, not filled. Never mix prices across venues, quote currencies, or candle intervals.

If you have authorization, normalize your own extracts to the format documented by the `artha-crypto` crate. [Kraken documents downloadable candle files](https://support.kraken.com/articles/360047124832-downloadable-historical-ohlcvt-open-high-low-close-volume-trades-data). Download availability does not grant permission to bundle, redistribute or use them beyond the provider's [applicable terms](https://www.kraken.com/legal/global-terms). Artha does not fetch or include these files. Data from another venue can have different precision and gaps. Historical crypto charts do not imply that the whole-share equity replay can trade arbitrary fractional pairs.

## Daily fractional strategy replay

Choose a local daily series (or the invented demo), an algorithm from a
declarative recipe file, and explicit quote cash, fees and lot size. Crypto
settlement never reuses an equity share count or currency from the recipe.

```sh
cargo run --locked -p artha -- --demo --json crypto replay 'DEMO:BTC/INR@1d' \
  --plugin crates/cli/fixtures/strategy-demo.json --strategy trend \
  --cash 10000 --quote INR --quote-decimals 2 --lot 0.00000001 \
  --fee-bps 10 --slippage-bps 15
```

Uses completed signals, next observed open, explicit base lots and quote
settlement precision, fees, adverse slippage, and a same-market buy-and-hold
benchmark. Missing sessions are not filled. These are hypothetical outcomes
over observed inputs, not live fills, quotes or exchange fee terms.
