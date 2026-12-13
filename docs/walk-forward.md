# Walk-forward tests for one equity

Run an expanding-window test against one authorized NSE/BSE daily history. Each fold picks parameters on earlier observations and evaluates the choice on the next disjoint block. The CLI needs no broker, credentials, subscription or network. It never places orders or updates a paper portfolio.

## Try the synthetic example

From the repository root:

```sh
cargo build --locked -p artha
target/debug/artha --demo lab walk-forward BSE:900001 \
  --plugin crates/cli/fixtures/walk-forward.json \
  --train 45 --validation 15 --step 15
```

The [fixed grid](../crates/cli/fixtures/walk-forward.json) contains three momentum periods, not three separately chosen test ranges. With 90 invented observations, the training prefixes contain 45, 60 and 75 sessions. The three 15-session tests cover 45 different observations. The selected periods are 10, 10 and 20. In this example the mean test return is **below** the equal-cost buy-and-hold reference by about 0.36 percentage points.

For local data, replace `--demo` with `--db prices.sqlite3` and choose your own key. Optional `--from` and `--through` are inclusive trading dates (YYYY-MM-DD). Artha calls `Database::simulation_history` on the whole instrument **before** restricting dates. A research-only NSE website observation anywhere in that history blocks simulation. The gate cannot determine whether you have rights to other inputs. Use only data you may simulate. No indicator warm-up uses observations outside the chosen date window.

## What is selected

- Supply an explicit, local version-1 [recipe bundle](strategy-lab.md) of **2–12 distinct parameter settings for one built-in rule**. No code, price downloads, automatic parameter generation or cross-family search. The parameterless buy-and-hold and engulfing rules do not form grids. The ordinary `lab compare` command still supports heterogeneous bundles.
- All entries must share initial cash in integer paise, allocation, fee and slippage in basis points (100 bp = 1%). Omitting configuration uses the existing simulation defaults: ₹10,000, full allocation, zero fees and zero slippage. The example charges 10 bp fee and 5 bp adverse slippage per fill.
- Each candidate runs from cash on the same training prefix. Rank by final **net marked equity in exact paise**, highest first. Break ties by ascending recipe ID, never by a validation result. A no-trade rule can outrank a loss. If all candidates are idle, selection is just the ID tie-break.
- The entire grid must be valid. Every rule must fit its documented [minimum observation count](strategies.md) in the initial prefix. This test allows at most 512 required observations per rule, 100,000 bars in the chosen window, 2–64 complete folds and 250,000 model-bar visits, including warm-up and benchmark passes. Reduce the grid or date range if a limit is exceeded.

## Reading a fold

1. All three lengths are required and positive. At fold index `i` starting from zero, train on observations `[0, train + i × step)`. Score only the next `validation` observations. Dates in the report are inclusive; index ranges are half-open. Each date is a recorded session, not an assumed trading calendar.
2. `step < validation` is rejected because test periods would overlap. A larger step leaves a reported `gap_before` with **no** validation marks. Completed earlier tests and intervening observations can enter later training as newly known history. No scored observation counts twice. Unused final observations appear in `unscored_tail`; partial folds are never evaluated.
3. Start each holdout with fresh cash and no position. Indicators see the complete training prefix, but earlier trades, cash and stale signals never transfer. Only a fresh buy signal at the last training close can enter at the first holdout open. A later close cannot trade at its own open. The reference buys once at the first holdout open with identical sizing and costs.
4. Fills use whole shares and the next observed open, including adverse price rounding and fees on both legs. An unfilled last-close signal stays in `pending_side`; it is not a fill or completed trade. Open positions are marked at the final close, with no forced sale or hypothetical exit fee. See `ending_shares`, `ending_cash_paise`, `ending_equity_paise`, `trades` and `equity` in each `validation_result` and `buy_and_hold` ledger.
5. The summary averages independent holdout returns, not a compounded account. Drawdown is the worst **within** any one fold. Fees and slippage are already included in returns. No position or account balance carries from one holdout to another.

## Compare folds in a spreadsheet

Add `--format csv` to print one header and one row per complete holdout, with
no text banner. The command only writes to stdout. To save a **new** file
from a POSIX shell, use noclobber so an existing file is not replaced:

```sh
(
  set -C
  target/debug/artha --demo lab walk-forward BSE:900001 \
    --plugin crates/cli/fixtures/walk-forward.json \
    --train 45 --validation 15 --step 15 --format csv > folds.csv
)
```

Check the exit status before opening the file. A rejected run emits no CSV,
but the shell may already have created an empty file. For the example above,
expect three data rows with `selected_id` values `ten`, `ten`, `twenty`.
The CSV uses the same history checks, ranking and replay as the text report.

**Version 1** uses comma delimiters, CRLF line endings, and
`schema=artha.walk_forward.folds.v1` on every row. Import dates and IDs as
text to prevent spreadsheet conversions. Amounts are whole paise, rates
ending in `_bps` are basis points, returns and drawdowns are percentages,
and `excess_return_pp` is the model's advantage in percentage points.

| Columns | Meaning |
| --- | --- |
| `provenance`, `instrument`, `fold` | `synthetic_demo` or `local_history`, the canonical key and one-based fold number. Local means supplied observations, not verified market data or proof of permission. |
| `training_first_date`, `decision_date`, `validation_first_date`, `validation_last_date` | Inclusive observed dates. The strategy is selected at the last training close, before the first held-out open. `gap_*` covers intervening training-only sessions; absent gaps have blank dates and zero bars. |
| `selected_id`, `selected_strategy_json`, `training_ranking_json` | Winner, its exact rule parameters, and all candidates in training rank order with parameters, net ending equity and fills. Training cash does not carry into validation. |
| `model_*`, `hold_*` | Selected rule and same-cost buy-and-hold reference on the identical validation sessions. First-fill signal and execution dates are blank without a fill. A pending final-close signal has a date and side, not a fill. Otherwise its side is `none` and date is blank. |

No free-form labels, database paths or source descriptions are exported.
Completed rows contain no later-fold totals or unscored tail data. Use
`--json` **instead** of `--format` for the full trade and equity histories,
all training metrics, aggregate summary and any unscored tail.

## Reconcile a last-close signal by hand

This shorter, deterministic demo ends on a sell signal:

```sh
target/debug/artha --demo --json lab walk-forward BSE:900001 \
  --plugin crates/cli/fixtures/walk-forward.json \
  --through 2025-04-03 --train 44 --validation 10 --step 10
```

Inspect `data.folds[1]` (the second fold):

| Step | Check |
| --- | --- |
| Training | 2025-01-06 to 2025-03-20, 54 observations. Recipe `ten` leads with ₹10,264.16 marked equity. That balance is **not** transferred. |
| Holdout | 2025-03-21 to 2025-04-03, 10 observations. Initial cash ₹10,000.00. |
| First fill | A 2025-03-20 close signal buys on 2025-03-21. ₹290.19 open × 1.0005, rounded up to a paisa, gives ₹290.34. 34 shares cost ₹9,871.56. Slippage of ₹5.10 is already in the price. |
| Fee and cash | 10 bp of ₹9,871.56, rounded up, is ₹9.88. Cash left: ₹10,000 − ₹9,871.56 − ₹9.88 = ₹118.56. |
| Final mark | ₹118.56 + 34 × ₹288.75 = **₹9,936.06**. Still long 34 shares, one fill, zero closed trades. |
| Pending | The 2025-04-03 sell has no next open inside this holdout. It stays pending. Adding 2025-04-04 alone creates a one-bar unscored tail, not a sale. |

The CLI and analytics [regressions](../crates/cli/tests/walk_forward.rs) check this example and [guard against future-candle leakage](../crates/analytics/tests/walk_forward.rs). This is not a live-trading forecast. Changing the grid or the window after inspecting results introduces selection bias. The model does not infer liquidity, exchange charges, taxes, splits or dividends, and independent cash resets do not represent maintaining one continuous portfolio.
