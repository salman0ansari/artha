//! Fractional long/flat simulation with explicit base lots and quote settlement.
//!
//! Signals see completed daily observations. A decision can fill only at the
//! next observed open. A missing day is never interpolated. The last close
//! marks any remaining position without inventing an exit or charging a fee.
//!
//! ```
//! use artha_analytics::strategies::Strategy;
//! use artha_crypto::{DEMO_CSV, read_csv, backtest::{SimulationConfig, simulate}};
//!
//! # fn main() -> anyhow::Result<()> {
//! let history = read_csv(DEMO_CSV.as_bytes())?;
//! let btc = history.iter().find(|s| s.key() == "DEMO:BTC/INR@1d").unwrap();
//! let config = SimulationConfig {
//!     initial_cash: "10000".parse()?,
//!     quote_asset: "INR".into(),
//!     quote_decimals: 2,
//!     lot_size: "0.00000001".parse()?,
//!     allocation_bps: 10_000,
//!     fee_bps: 10,
//!     slippage_bps: 15,
//! };
//! let report = simulate(btc, Strategy::SmaCross { fast: 5, slow: 20 }, &config)?;
//! assert_eq!(report.result.equity.len(), 90);
//! assert!(!report.result.trades.is_empty());
//! println!("{} {}", report.result.ending_equity, report.quote);
//! # Ok(())
//! # }
//! ```
mod settlement;

use crate::{Decimal, Series};
use anyhow::{Context, Result, ensure};
use artha_analytics::{
    Side,
    strategies::{PriceCandle, Strategy, daily_signals},
};
use serde::Serialize;
use settlement::{Account, Rules};

/// Explicit assumptions, not a listing's actual lot, fees or settlement terms.
#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct SimulationConfig {
    /// Must match the pair's quote and the selected settlement precision.
    pub initial_cash: Decimal,
    pub quote_asset: String,
    /// Cash precision, not the per-coin price precision. INR uses two places.
    pub quote_decimals: u8,
    /// Smallest allowed purchase in units of the base asset.
    pub lot_size: Decimal,
    pub allocation_bps: u32,
    pub fee_bps: u32,
    pub slippage_bps: u32,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SimulationReport {
    pub instrument: String,
    pub base: String,
    pub quote: String,
    pub source: String,
    pub first_date: String,
    pub last_date: String,
    pub bars: usize,
    pub missing_intervals: u64,
    pub strategy: Strategy,
    pub config: SimulationConfig,
    pub result: SimulationResult,
    pub buy_and_hold: SimulationResult,
    pub excess_return_pp: f64,
}

/// Amounts are in quote units; quantities are in base units. Percentages
/// describe this observed period, not an annualized or forecast return.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct SimulationResult {
    pub ending_equity: Decimal,
    pub ending_cash: Decimal,
    pub ending_quantity: Decimal,
    pub turnover: Decimal,
    pub fees: Decimal,
    /// Difference from same-size, no-slippage settlement. Already paid.
    pub slippage: Decimal,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub exposure_pct: f64,
    pub closed_trades: usize,
    pub winning_trades: usize,
    pub skipped_entries: usize,
    pub pending_side: Option<Side>,
    pub trades: Vec<Trade>,
    pub equity: Vec<EquityPoint>,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct Trade {
    pub signal_date: String,
    pub date: String,
    pub side: Side,
    pub quantity: Decimal,
    pub open: Decimal,
    pub fill: Decimal,
    pub gross: Decimal,
    pub fee: Decimal,
    pub slippage: Decimal,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct EquityPoint {
    pub date: String,
    pub cash: Decimal,
    pub quantity: Decimal,
    pub equity: Decimal,
}

/// Replay an authorized UTC daily series and a buy-and-hold benchmark using
/// identical sizing, costs, quote precision, observation dates and marks.
/// The caller keeps responsibility for finality and data-use permissions.
pub fn simulate(
    series: &Series,
    strategy: Strategy,
    config: &SimulationConfig,
) -> Result<SimulationReport> {
    ensure!(
        series.bars.len() <= 50_000,
        "crypto replay exceeds 50000 daily observations"
    );
    series.validate_daily()?;
    ensure!(
        config.quote_asset == series.quote,
        "cash must be denominated in {}; no FX conversion",
        series.quote
    );
    let rules = Rules::new(config)?;
    // Signals consume constant-scale integer atoms, never INR paise or a
    // converted price. Only the account's settlement step is asset-specific.
    let price = |v: Decimal| i64::try_from(v.atoms()).context("price exceeds i64 atom range");
    let candles = series
        .bars
        .iter()
        .map(|bar| {
            Ok(PriceCandle {
                date: bar.start_utc[..10].to_owned(),
                open: price(bar.open)?,
                high: price(bar.high)?,
                low: price(bar.low)?,
                close: price(bar.close)?,
                volume: Some(
                    u64::try_from(bar.volume.atoms()).context("volume exceeds u64 atom range")?,
                ),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    let result = replay(&candles, strategy, &rules)?;
    let buy_and_hold =
        replay(&candles, Strategy::BuyAndHold, &rules).context("buy-and-hold benchmark")?;
    let actual = result.ending_equity.atoms();
    let benchmark = buy_and_hold.ending_equity.atoms();
    let spread = 100.0 * actual.abs_diff(benchmark) as f64 / config.initial_cash.atoms() as f64;
    Ok(SimulationReport {
        instrument: series.key(),
        base: series.base.clone(),
        quote: series.quote.clone(),
        source: series.source.clone(),
        first_date: candles[0].date.clone(),
        last_date: candles[candles.len() - 1].date.clone(),
        bars: candles.len(),
        missing_intervals: series.missing_intervals,
        strategy,
        config: config.clone(),
        result,
        buy_and_hold,
        excess_return_pp: if actual < benchmark { -spread } else { spread },
    })
}

fn replay(bars: &[PriceCandle], strategy: Strategy, rules: &Rules) -> Result<SimulationResult> {
    let decisions = daily_signals(bars, strategy)?;
    ensure!(decisions.len() == bars.len(), "signal count mismatch");
    let mut account = Account::new(rules);
    let mut pending: Option<(Side, &str)> = None;
    let mut peak = account.cash;
    let mut ending = account.cash;
    let mut entry_cash = account.cash;
    let mut max_drawdown_pct = 0.0_f64;
    let mut exposed = 0;
    let mut closed_trades = 0;
    let mut winning_trades = 0;
    let mut skipped_entries = 0;
    let mut trades = Vec::new();
    let mut equity = Vec::with_capacity(bars.len());

    for (bar, decision) in bars.iter().zip(decisions) {
        if let Some((side, signal_date)) = pending.take() {
            let before = account.cash;
            // No current high, low, close or volume enters the execution path.
            let fill = account
                .execute(rules, side, signal_date, &bar.date, bar.open)
                .with_context(|| format!("crypto fill at {} open", bar.date))?;
            if let Some(trade) = fill {
                match side {
                    Side::Buy => entry_cash = before,
                    Side::Sell => {
                        closed_trades += 1;
                        winning_trades += usize::from(account.cash > entry_cash);
                    }
                }
                trades.push(trade);
            } else {
                skipped_entries += 1;
            }
        }
        ending = account.mark(rules, bar.close)?;
        peak = peak.max(ending);
        max_drawdown_pct = max_drawdown_pct.max(100.0 * (peak - ending) as f64 / peak as f64);
        exposed += usize::from(account.quantity > 0);
        equity.push(EquityPoint {
            date: bar.date.clone(),
            cash: rules.quote(account.cash),
            quantity: Decimal::from_atoms(account.quantity.into()),
            equity: rules.quote(ending),
        });
        pending = match (decision, account.quantity == 0) {
            (Some(Side::Buy), true) => Some((Side::Buy, bar.date.as_str())),
            (Some(Side::Sell), false) => Some((Side::Sell, bar.date.as_str())),
            _ => None,
        };
    }
    let change = i128::from(ending) - i128::from(rules.initial_cash);
    Ok(SimulationResult {
        ending_equity: rules.quote(ending),
        ending_cash: rules.quote(account.cash),
        ending_quantity: Decimal::from_atoms(account.quantity.into()),
        turnover: rules.quote(account.turnover),
        fees: rules.quote(account.fees),
        slippage: rules.quote(account.slippage),
        return_pct: 100.0 * change as f64 / rules.initial_cash as f64,
        max_drawdown_pct,
        exposure_pct: 100.0 * exposed as f64 / bars.len() as f64,
        closed_trades,
        winning_trades,
        skipped_entries,
        pending_side: pending.map(|(side, _)| side),
        trades,
        equity,
    })
}
