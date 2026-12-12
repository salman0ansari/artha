# Artha historical analytics

Calculations use the bars you supply. One session means **one observed bar**.
If Friday and Tuesday are consecutive rows, Tuesday's one-session return uses
Friday's close. No missing date is inserted and no price is carried forward.
Prices ending in `_paise` use 100 paise per rupee. A return of `2.5` means 2.5%.

## Indicators at each close

`indicators` and `backtest` require one instrument with unique dates in ascending
order. Each indicator uses only data available through its row. A missing or
undefined value is `None` (JSON `null`), never a substitute zero.

| Measure | First possible value | Calculation |
| --- | ---: | --- |
| Return over 1, 5 or 20 sessions | Bar 2, 6 or 21 | `100 × (close − earlier close) / earlier close` |
| SMA(20), SMA(50) | Bar 20, 50 | Arithmetic mean of the last 20 or 50 closes, including today |
| EMA(20) | Bar 20 | Seed with the first 20 closes' SMA, then apply weight `2 / 21` to each new close |
| RSI(14) | Bar 15 | Average positive and negative changes separately over 14 changes, then use Wilder's weight `1 / 14` |
| MACD(12,26) | Bar 26 | EMA(12) minus EMA(26), each seeded with its own SMA |
| Signal(9), histogram | Bar 34 | SMA-seeded EMA(9) of MACD; histogram = MACD minus signal |

RSI is `100 × average gain / (average gain + average loss)`, with losses
expressed as positive magnitudes. No losses gives 100 and no gains gives 0.
When both averages are zero, as on a flat series, RSI is undefined.

## Screening

`screen` groups unordered bars by instrument, rejects duplicate instrument/date
pairs, and returns matches in instrument order. Each row keeps **its own latest
date**. Check it before comparing instruments whose histories end on different
days. All requested filters must pass. Bounds are inclusive and a missing
measurement fails the corresponding test. The return filter uses one session.
`above_sma_20` requires the close to be strictly greater than the unrounded SMA.

## Paper backtest

The simulation starts in cash. The defaults are 5- and 20-session SMAs,
₹10,000 starting cash and zero costs. It needs at least `slow + 2` bars.

1. After **two** complete SMA pairs, a move from fast ≤ slow to fast > slow
   signals a buy while flat. A move from fast ≥ slow to fast < slow signals a
   sale while long. Merely starting above the slow SMA does not trigger a buy.
2. Fill at the **next observed open**. Buy as many whole shares as cash covers
   after fees, or sell the entire position. If one share is unaffordable,
   count a skipped entry. A final signal with no next open remains pending.
3. Mark equity at each close as cash plus shares times close. There is no
   forced sale at the end. Return compares ending equity with initial cash.
   Maximum drawdown is the largest percentage fall from a running peak,
   including initial cash as the first peak.

Each basis point is 0.01%. Slippage raises the buy price (round up to a paisa)
and lowers the sell price (round down). On each fill, apply the fee to the
full slipped notional and round the fee up to a paisa. For example, 100 bps of
slippage on a 120-paise buy gives 122 paise per share. A 100 bps fee on eight
such shares is 10 paise.

There is no liquidity or partial-fill model, dividend credit, corporate-action
adjustment or tax calculation. A recorded open is not a guarantee of an
executable price. The simulator never places an order.
