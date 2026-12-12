# Dated European option chains

Read an explicit daily CSV and inspect the **latest known observation per
contract**. The file is the only price source. No fetch, exchange calendar,
current date, broker connection or order logic is involved. The [fixture](fixtures/options.csv)
is invented, including its observation and expiry dates. Never infer exchange
listings, trading days or executable prices from it.

From the repository root, after dependencies are cached:

```sh
cargo test --offline -p artha-derivatives
```

Library example:

```rust
let chain = artha_derivatives::option_chain(
    "crates/derivatives/fixtures/options.csv",
    "NSE:ALPHA", "2025-08-15", 5.0, 0.0,
)?;
```

The two rates are explicit **annual percentage points**: 5% risk-free and
0% dividend yield here, both continuously compounded. They are synthetic
assumptions, not market estimates. For the ₹100 strike expiring 2026-08-15
the ₹10.45 call midpoint implies about **19.9984%** volatility and the ₹5.57
put mark about **19.9906%**. Rounding premiums to paise changes inferred IV.
The other rows demonstrate missing, stale, wide and below-bound observations.

## Input contract

```csv
instrument,observed_on,spot_on,spot_inr,expiry,strike_inr,side,bid_inr,ask_inr,mark_inr,open_interest,volume,source
```

- Exchange-qualified underlying key such as `NSE:ALPHA` or `BSE:900001`.
  This checks key syntax, not eligibility or contract specifications.
- Use Indian civil dates `YYYY-MM-DD`. Each row is one end-of-day observation.
  `spot_on` cannot be later than `observed_on`. For each underlying and spot
  date, nonmissing daily spot values must agree.
- Side is `call`/`CE` or `put`/`PE`. A unique observation is identified by
  underlying, observation day, expiry, strike and side. Duplicate keys and
  conflicting spot values reject the file, regardless of input order.
- Enter nonnegative decimal INR per unit without grouping, at most two decimal
  places. Strike is required. Supply bid and ask **or** an explicit mark.
  Mixed methods are ambiguous and rejected. An explicit mark carries no
  information about spread or liquidity. It is never inferred from last trade.
- Open interest and volume are optional unsigned integer counts; a blank is
  unknown, not zero. No multiplier, quantity conversion or aggregation is applied.
- Regular file only, no symlink, UTF-8 with optional BOM, LF or CRLF, exact
  header, 1–50,000 data records, ≤4,096 bytes each, ≤8 MiB total. The first
  twelve fields are unquoted scalars. The required final source label
  (1–256 bytes) may be quoted and supports commas and doubled literal quotes.
  No control characters or multiline fields. A label is not verification.

## Selection and reasons

Keep the latest observation on or before the requested date for each
contract. Group by expiry and numerical strike, both ascending. A missing
call or put is `null`. If a side is present, the exact source fields remain
visible, amounts in paise. Either `model` is present or `reason` explains why
it is null. An empty chain means no matching observation, not proof of an
empty market.

- Expiry on/before the cutoff, a quote older than the cutoff, missing dated
  spot, or spot older than the quote prevents modeling. No carry-forward.
- Spot, strike and premium must be positive. Where no mark is supplied, the
  book must be two-sided, positive and uncrossed. Reject spreads **above
  20% of midpoint**, a fixed quality screen, not a market rule. The accepted
  midpoint can retain half a paise.
- Set `S′ = spot × exp(−qT)` and `K′ = strike × exp(−rT)`. A call must lie
  strictly between `max(S′ − K′, 0)` and `S′`. A put must lie strictly between
  `max(K′ − S′, 0)` and `K′`. Values at the lower bound are not assigned zero IV.
- Unsupported model scales, horizons or unbracketed volatility return a
  reason, not a fabricated, clipped or infinite result.

## Model and units

European Black–Scholes, flat continuous rates and yield, calendar ACT/365F:
`T = (expiry − observed_on) / 365`, valid for 1–3,650 days. No intraday
precision, discrete payouts, early exercise, smile fitting or lot sizing.
Rates are restricted to −100…100% and dividend yield to 0…100%. Input amounts
are checked in integer paise; the model uses floating-point rupees. A
64-machine-epsilon scale guard rejects error budgets of ₹0.0005 or larger.
A bounded 60-step bisection searches annual IV from 0.0001% to 500% and
checks the repriced premium.

| Field | Meaning per underlying unit |
| --- | --- |
| `premium_inr` | Mark or unrounded midpoint used by the model |
| `days_to_expiry` | Calendar days from observation |
| `iv_pct` | Annualized implied volatility in percent |
| `delta` | Price change in INR per ₹1 change in spot |
| `gamma` | Delta change per ₹1 change in spot |
| `theta_per_day` | INR per calendar day passing |
| `vega_per_pct` | INR per one percentage point of IV |
| `rho_per_pct` | INR per one percentage point of risk-free rate |

These are model sensitivities at the supplied observation, not predictions
or recommendations.
