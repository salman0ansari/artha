# Historical strategy replay

Use the synthetic demo or data you have permission to simulate. Stored
equity observations must come from `Database::simulation_history`, not an
ordinary price reader. The guard rejects a history containing even one
research-only NSE website row. A slice of OHLCV bars alone cannot establish
rights, issuer identity, listing continuity or whether prices were adjusted.

## How to read a run

1. Supply one canonical instrument, positive internally consistent OHLC,
   nonnegative volume and unique ascending dates. Missing sessions are not
   invented. A period means **observations**, not calendar days.
2. At each observed open, fill only a pending decision from the previous
   observed close. Neither the fill nor its size can see today's close, range
   or volume. At the close, mark equity, update the model, and retain at most
   one new decision. There are no intraday stops or assumed high/low paths.
3. Stay flat or long. Buy once while flat; sell the entire holding when long.
   No pyramiding, leverage, shorts or daily rebalancing. A level rule may retry
   an unaffordable entry on a later qualifying close. A crossover needs a new
   cross. Skips and an unfilled final decision are reported.
4. Both portfolios start in cash. The **buy-and-hold benchmark** decides once
   at the first close, enters at the second observed open if affordable, and
   uses identical capital, allocation and costs. The strategy waits for its
   indicators. Warm-up cash is included in the comparison, not discarded.
5. Finish at the last close. Remaining shares are marked, **not sold**. No
   final sale fee is charged and no future opening price is assumed.

### Costs and accounting

The equity engine uses integer paise and whole shares. Each buy fill price is
`ceil(open × (1 + slip))`; each sell is `floor(open × (1 - slip))`. The fee on
each side is `ceil(quantity × fill × fee_rate)`. A buy receives the largest
whole quantity whose notional **plus fee** fits
`floor(available_cash × allocation)`. Rates and allocation use basis points
(10,000 = 100%). Fees and slippage must each be 0–9,999 bps; allocation is
1–10,000 bps. Negative balances, sub-paisa fills and out-of-range amounts
are rejected. Costs are generic inputs, not a statutory tariff model.

- Return is the net equity change over starting cash. Excess return is the
  same-period difference from buy-and-hold in percentage points.
- Maximum drawdown is the worst positive percentage decline from the highest
  prior marked equity, including starting cash. Exposure counts closes held
  long divided by all observed closes, including warm-up.
- Turnover is the sum of absolute filled notionals, not annualized. Slippage
  is the adverse open-to-fill difference times quantity. Both fees and
  slippage are already reflected in equity; do not subtract them again.
- Trades lists individual fills. Closed trades counts completed round trips.
  A win is a strictly positive cash change after both legs' costs. Open
  positions do not contribute to either count.

## Rules and warm-up

The serialized strategy is a closed, typed object, for example
`{"type":"donchian","entry":20,"exit":10}`. Unknown fields and algorithms
are rejected. A strategy is not an executable script. Every period is an
integer in 1–4,096. Multipliers are in 1–100,000 bps (20,000 = 2×).
The table's **first close** is one-based. At least one more observation is
required to run, even if no qualifying signal actually occurs.

| Type and preset parameters | First close | Entry when flat | Exit when long |
| --- | --- | --- | --- |
| `buy_and_hold` | 1 | First close only | Never |
| `sma_cross` fast 5, slow 20 | slow + 1 | Fast SMA crosses strictly above slow SMA | Crosses strictly below |
| `ema_cross` fast 5, slow 20 | slow + 1 | Fast EMA crosses strictly above slow EMA | Crosses strictly below |
| `donchian` entry 20, exit 10 | entry + 1 | Close above **prior** entry-window high | Close below **prior** exit-window low |
| `rsi` period 14, oversold 30, overbought 70 | period + 1 | Wilder RSI ≤ oversold | RSI ≥ overbought |
| `bollinger` period 20, width_bps 20000 | period | Close strictly below SMA minus width × population standard deviation | Close at or above SMA |
| `macd` fast 12, slow 26, signal 9 | slow + signal − 1 | Positive EMA spread above its signal EMA | Spread nonpositive or below signal |
| `momentum` period 20, threshold_bps 0 | period + 1 | Period return strictly above threshold | Strictly below negative threshold |
| `supertrend` period 10, multiplier_bps 30000 | period + 1 | Bullish trailing ATR regime | Bearish trailing ATR regime |
| `stochastic` period 14, oversold 20, overbought 80 | period | Raw %K ≤ oversold | Raw %K ≥ overbought |
| `volume_breakout` period 20, volume_bps 15000 | period + 1 | Close above prior high and volume at least the specified multiple of nonzero prior mean volume | Close below prior mean close |
| `keltner` period 20, multiplier_bps 20000 | period | Close strictly above EMA plus multiplier × ATR | Close below EMA |
| `adx` period 14, min_adx 25 | 2 × period | ADX at least minimum and +DI above −DI | Weak ADX or −DI above +DI |
| `aroon` period 25, threshold 50 | period + 1 | Aroon Up − Down ≥ threshold | Difference ≤ negative threshold |
| `ichimoku` conversion 9, base 26, span 52 | span + base | Close above visible cloud and conversion above base | Close below cloud or conversion below base |
| `cci` period 20, threshold 100 | period | CCI at or below negative threshold | CCI nonnegative |
| `mfi` period 14, oversold 20, overbought 80 | period + 1 | Money flow index ≤ oversold | MFI ≥ overbought |
| `obv` period 20 | period + 1 | Both price and OBV rose over period | Either declined over period |
| `vwma` period 20 | period + 1 | Close crosses strictly above volume-weighted moving average | Crosses strictly below |
| `cmf` period 20, threshold_bps 500 | period | Chaikin money flow above threshold | Below negative threshold |
| `kama` period 10, fast 2, slow 30 | period + 1 | Kaufman adaptive average rises | Adaptive average falls |
| `parabolic_sar` step_bps 200, max_bps 2000 | 3 | Bullish SAR regime | Bearish SAR regime |
| `regression` period 20, min_r2_bps 5000 | period | Positive least-squares slope and R² at least minimum | Nonpositive slope or weak fit |
| `ultimate_oscillator` short 7, medium 14, long 28, oversold 30, overbought 70 | long + 1 | Weighted buying-pressure oscillator ≤ oversold | Oscillator ≥ overbought |

- Fast must be below slow. A crossover needs a previous pair: a tie can
  precede a cross; starting above the slow line is not a cross. EMA seeds
  with an arithmetic mean, then uses weight 2/(period + 1). MACD's signal
  period must exceed one. Donchian exit cannot exceed entry.
- Wilder smoothing seeds with the arithmetic mean then uses weight 1/period.
  RSI uses gains and losses of close changes. An all-flat seed is undefined.
  Stochastic %K is 100 × (close − low) / (high − low) over the inclusive
  window. A zero range makes it undefined. No undefined value triggers a
  decision. In both rules 0 ≤ oversold < overbought ≤ 100.
- Bollinger includes the current close. A width ≥ √(period − 1) cannot be
  breached with this population variance convention and is rejected.
  Momentum's symmetric threshold must be 0–9,999 bps.
- ATR uses Wilder's average of max(high, previous close) − min(low, previous
  close), starting with high − low. Keltner uses the same period for ATR and
  EMA and needs at least two observations. Supertrend seeds bearish with
  bands at the high-low midpoint ± multiplier × ATR. The lower band cannot
  fall unless the previous close was below it; the upper cannot rise unless
  that close was above it. A strict close beyond the active trailing band
  flips the regime. A gap counts in ATR, not as a separate intraday fill.

### Direction and volatility conventions

- ADX uses Wilder-smoothed positive and negative directional moves. Tied
  opposing moves count as zero. A zero total contributes zero to DX. Smooth
  the first period of DX observations to seed ADX. The common true-range
  denominator of the two DI values cancels in DX and direction comparisons.
- Aroon uses the most recent extrema across period + 1 bars. Its oscillator
  is 100 × (index of highest high − index of lowest low) / period. Both ADX
  and Aroon require a period of at least two and a threshold in 1–100.
- Ichimoku conversion and base are the midpoints of their respective
  high-low ranges. The two cloud edges are the mean of those lines and the
  span-window midpoint, **both computed base observations ago**. No future
  cloud or forward-looking lagging-line comparison. Conversion < base < span.
- KAMA seeds at the mean of the first period of closes. Efficiency is absolute
  net change / sum of absolute changes, zero on a flat path. Square the linear
  interpolation between slow and fast EMA weights by this efficiency. Apply
  that weight to the change from the prior average. Period must be ≥ 2.
- SAR seeds using two bars, rising only if the second close is higher. Start
  at their opposite extreme, then approach the trend extreme with the current
  acceleration. Clamp to the prior two lows when rising (highs when falling).
  A strict range breach flips the trend; reset to the old trend extreme
  extended by any outside bar and reset acceleration. A new trend extreme
  increments acceleration to its cap. 0 < step ≤ max ≤ 10,000 bps. This is a
  **close decision**, not a claim that an intraday stop was executable.
- Regression uses a rolling straight-line fit to equally spaced observation
  indices. A flat series is not a qualifying fit. Period must be ≥ 3 and the
  minimum R² in 0–10,000 bps.

### Flow and oscillator conventions

- CCI uses typical price (high + low + close) / 3, its rolling mean and
  0.015 × mean absolute deviation. A constant window has no score. Use a
  period ≥ 2 and 0 < threshold ≤ 100 × period / 3.
- MFI accumulates typical price × volume by changes in typical price:
  positive, negative or ignored on ties. The score is 100 × positive /
  (positive + negative). OBV instead signs volume by the close change,
  with zero on ties. VWMA weights the inclusive close window by volume.
  OBV and VWMA require a period ≥ 2. A zero-weight window breaks the VWMA
  crossover sequence.
- CMF weights (2 × close − high − low) / (high − low) by volume, treating
  zero-range bars as neutral. Its symmetric threshold is 0–9,999 bps.
- Ultimate oscillator uses buying pressure = close − min(low, prior close).
  Divide its rolling sum by summed true range for each of short < medium <
  long periods, then weight the ratios 4:2:1 and scale to 100. All ratios
  must exist. Like MFI and RSI, use 0 ≤ oversold < overbought ≤ 100.
- Zero-denominator money-flow or buying-pressure ratios produce no decision.
  The daily data must use one consistent volume unit. A daily VWMA is not
  an intraday VWAP.

Williams %R equals raw stochastic %K minus 100 over the same range. A
negative z-score entry with a zero-score exit is already the lower-band
Bollinger rule under the same mean and variance convention. These are not
counted a second time under different names.

## What the data can and cannot support

| Inputs | Supported here |
| --- | --- |
| Daily closes | Buy-and-hold, SMA/EMA crosses, RSI, Bollinger, MACD, momentum, KAMA and regression |
| Daily highs, lows and closes | Donchian, Supertrend, stochastic, Keltner, ADX, Aroon, Ichimoku, CCI, SAR and ultimate oscillator |
| Daily volume as well | Volume-confirmed breakout, OBV, MFI, VWMA and CMF |
| Aligned histories and point-in-time universes | No multi-asset rotation, pairs, cross-sectional factors or portfolio optimizer |
| Intraday bars, ticks, spreads or depth | No session VWAP, order-book, scalping or market-making simulation |
| Expiring contracts, options surfaces or implied volatility | No derivative, roll, Greeks or volatility-arbitrage backtest |
| Timestamped fundamentals, events or news | No earnings, revisions, sentiment or event-driven backtest |

`daily_signals` supplies unfiltered close decisions on a neutral integer-price
series for separate adapters. It does not simulate another market's lot sizes,
settlement, currency conversion or costs. A volume rule requires observed
volume on every candle. Use a consistent price and volume scale throughout.

These are deterministic historical experiments, not forecasts, trading advice
or orders. The model does not infer dividends, splits, delistings, interest,
tax lots, liquidity, auction participation, price limits or missing sessions.
Zero-volume observations do not prove a fill was possible. Inspect data
quality, use realistic costs and reserve unseen data for evaluation; choosing
the largest return after trying many rules can select noise.
