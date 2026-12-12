# Historical basket replay

This is a separate shared-cash engine, not a sum of single-symbol backtests.
It supports two long-only strategies on an explicitly supplied equity
universe: periodic equal weighting and top-ranked momentum rotation. It
does not route orders, assume borrowing, convert currencies or infer which
instruments belonged to an index in the past.

## Inputs and permissions

Pass one canonical daily OHLCV history per symbol. For stored data, use
`Database::simulation_basket` to authorize and read **every entire history**
in one snapshot before date slicing. This enforces the same research-only
gate as `Database::simulation_history`. If any symbol is unavailable, fail
the run. Do not omit a name or substitute a different symbol. The numerical
engine cannot detect provenance, licenses or identifier changes from prices.

- Require 2–64 different symbols and at most 100,000 observations **across
  all symbols**. Each series must be nonempty, internally consistent, strictly
  increasing and free of duplicate dates. No malformed rows are repaired.
- Require the same ordered dates on every instrument. A mismatched session
  aborts with the missing symbol and date. No nearest close, calendar
  intersection, stale holding value or synthetic opening price is used.
  A gap shared by everyone is simply a gap; windows count observations.
- Use comparable session definitions and price adjustments. Confirm the
  instruments were investable throughout the chosen period. Selecting only
  today's survivors can bias results. Data rights and economic comparability
  still require independent verification.

## Strategy and benchmark

`BasketStrategy` uses a closed typed schema. Its two forms are
`{"type":"equal_weight"}` and
`{"type":"momentum","lookback":20,"top":2}`.
`BasketConfig` supplies a shared [execution policy](strategies.md#costs-and-accounting)
and `rebalance_every` (default 20 observed sessions). The lookback and
rebalance interval must each be in 1–4,096.

- **Equal weight** selects every symbol at the first close and again every
  rebalance interval. It needs at least two observations per instrument.
- **Momentum** first ranks at close number lookback + 1. Every symbol uses
  precisely the same start and end sessions. Rank by closing price ratio,
  highest first, comparing integer cross-products before rounding returns.
  Exact ties use ascending canonical symbol. Select the first `top`, even
  when all returns are negative. Require 1 ≤ top < universe size and at least
  lookback + 2 observations. A percentage shown in the report may tie
  another displayed percentage without being an exact price-ratio tie.
- **Static equal-weight buy-and-hold** starts at the strategy's first eligible
  decision, including the same momentum warm-up. It targets every symbol once
  on the same next observed open, with identical initial cash, allocation,
  costs and whole-share sizing. It does not subsequently rebalance or retry
  unaffordable purchases. This is not a published market index.

### Optional named comparison

`simulate_basket_against` adds an independently funded, single-instrument
buy-and-hold alongside the static equal-weight benchmark. Include this
instrument in the same permission-checked snapshot **before** applying
identical date bounds. The snapshot limits count distinct instruments. It must have exactly the same observed calendar, including warm-up.
If already a member, its complete bars must match. If external, its bars
count toward the 100,000 distinct-observation limit, but it is never added
to the selection universe.

The named instrument decides at the same first eligible close and can buy
once at the same following open as the basket. Capital, allocation, whole
shares, costs, marking and the no-retry rule are identical. This treats the
named symbol as a buyable instrument, not a theoretical index level. An
unaffordable entry stays in cash and is recorded as skipped.

The report keeps the ordinary `buy_and_hold` and `excess_return_pp` fields.
`benchmark_instrument`, `named_buy_and_hold` and `excess_vs_named_pp`
describe the additional comparison. Changing that series does not change the
basket's rankings, fills or ordinary benchmark.

## Execution and reconciliation

A close determines selection. Only the next shared observed open determines
rebalance quantities. No fill can see that session's close, range or volume.
A final scheduled decision without a next open has `execution: null`.

1. Mark current positions at the opening prices and add cash. Multiply this
   pre-trade NAV by the allocation fraction, round down to paise and divide
   equally among selected instruments, again rounding down. Unallocated NAV
   is the intended cash reserve.
2. Divide each target notional by its opening price and round down to whole
   shares. Sell names leaving the selection and trim only the excess of retained
   names. Use actual proceeds after adverse slippage and fees. Never sell and
   repurchase the same shares just because a rebalance date arrived.
3. For each name needing more shares, calculate the target notional less its
   existing opening mark. If cash above the intended reserve cannot cover all
   deficits, scale these budgets by the same proportion, rounding down. Each
   name buys only the whole shares its own allowance covers **including**
   slippage and the entry fee. Unused allowances stay in cash. There is no
   alphabetical first claim on limited cash and no borrowing. Sale costs can
   leave less than the intended reserve; no additional buys occur then.
4. Mark at every observed close, including the last. No hidden sale, forced
   liquidation, future opening value or unobserved exit fee. A position can
   remain underweight after costs or rounding.

`decisions` records each cutoff, lookback anchor, full ranking and selected
names. Completed executions include opening NAV, per-name targets, actual
shares, buy allowances and any shortfall. `skipped_entries` counts selected
names with no shares held after an executable rebalance, not partial targets.
`trades` records each paid leg in sale-before-purchase order. The equity series
shows cash, number of holdings at the close and total marked equity.
Ending positions show positive quantities with their last close and mark.

Return, peak drawdown, total turnover and costs use the same definitions as
[single-instrument replay](strategies.md#costs-and-accounting). Exposure is the
percentage of observed closes with any holding. Excess return is the net
equity difference from the static benchmark divided by starting cash, in
percentage points. The model assumes executable observed opens, not actual
auction participation, available liquidity or market impact. Point-in-time
membership, pairs with short legs, derivatives, intraday paths and future
performance are not modeled.
