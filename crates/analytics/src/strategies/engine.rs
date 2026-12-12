use super::{
    Strategy,
    signals::{Observation, model},
};
use crate::{
    EquityPoint, Side, Trade,
    backtest::{Execution, Holdings, amount},
    validate_series,
};
use anyhow::{Context, Result, ensure};
use artha_domain::Bar;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulationConfig {
    pub initial_cash_paise: i64,
    /// Charged on both legs, rounded up on total fill notional.
    pub fee_bps: u32,
    /// Both legs pay adverse rounding relative to the next observed open.
    pub slippage_bps: u32,
    /// Fraction of available cash at entry, including its fee. No rebalancing.
    pub allocation_bps: u32,
}

impl Default for SimulationConfig {
    fn default() -> Self {
        Self {
            initial_cash_paise: 1_000_000,
            fee_bps: 0,
            slippage_bps: 0,
            allocation_bps: 10_000,
        }
    }
}

impl SimulationConfig {
    pub fn validate(&self) -> Result<()> {
        ensure!(self.initial_cash_paise > 0, "initial cash must be positive");
        ensure!(
            self.fee_bps < 10_000 && self.slippage_bps < 10_000,
            "fees and slippage must be below 10000 bps"
        );
        ensure!(
            (1..=10_000).contains(&self.allocation_bps),
            "allocation must be in 1..=10000 bps"
        );
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimulationReport {
    pub instrument: String,
    pub strategy: Strategy,
    pub config: SimulationConfig,
    pub first_date: String,
    pub last_date: String,
    pub bars: usize,
    pub result: SimulationResult,
    /// Same dates, sizing, costs and mark convention. Decides once at the
    /// first close; unlike most strategies, it needs no indicator warm-up.
    pub buy_and_hold: SimulationResult,
    pub excess_return_pp: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct SimulationResult {
    pub ending_equity_paise: i64,
    pub ending_cash_paise: i64,
    pub ending_shares: u64,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    /// Sum of absolute filled notionals; not normalized or annualized.
    pub turnover_paise: i64,
    pub fees_paise: i64,
    /// Adverse open-to-fill difference already reflected in equity.
    pub slippage_paise: i64,
    /// Fraction of all observed closes, including warm-up, spent long.
    pub exposure_pct: f64,
    /// Completed round trips, not individual fills.
    pub closed_trades: usize,
    /// Closed trades with strictly positive net P&L after costs.
    pub winning_trades: usize,
    pub skipped_entries: usize,
    pub pending_side: Option<Side>,
    pub trades: Vec<Trade>,
    pub equity: Vec<EquityPoint>,
}

/// Simulate one fully specified strategy and a same-period buy-and-hold
/// benchmark. Requires one canonical, strictly increasing daily series.
/// Use the database's simulation gate before passing stored observations.
pub fn simulate(
    bars: &[Bar],
    strategy: Strategy,
    config: &SimulationConfig,
) -> Result<SimulationReport> {
    config.validate()?;
    let required = strategy.minimum_bars()?;
    ensure!(
        bars.len() >= required,
        "{} needs at least {required} observed bars for a signal and next open",
        strategy.name()
    );
    validate_series(bars)?;
    let result = replay(bars, strategy, config, &[])?;
    let buy_and_hold =
        replay(bars, Strategy::BuyAndHold, config, &[]).context("buy-and-hold benchmark")?;
    // An integer difference retains small spreads even at very high prices.
    let excess_return_pp = 100.0
        * (result.ending_equity_paise - buy_and_hold.ending_equity_paise) as f64
        / config.initial_cash_paise as f64;
    Ok(SimulationReport {
        instrument: bars[0].instrument.clone(),
        strategy,
        config: *config,
        first_date: bars[0].date.clone(),
        last_date: bars[bars.len() - 1].date.clone(),
        bars: bars.len(),
        result,
        buy_and_hold,
        excess_return_pp,
    })
}

/// Callers validate the complete ordered history and execution parameters
/// first. A warm-up, if present, is the prefix immediately before `bars`.
/// Warm indicators, never cash or positions. Only the final prefix close
/// can leave a fresh entry for the next (first scored) open.
pub(super) fn replay(
    bars: &[Bar],
    strategy: Strategy,
    config: &SimulationConfig,
    warmup: &[Bar],
) -> Result<SimulationResult> {
    let mut signal = model(strategy);
    let mut decide = |bar: &Bar| {
        signal(Observation {
            open: bar.open_paise,
            high: bar.high_paise,
            low: bar.low_paise,
            close: bar.close_paise,
            volume: bar.volume,
        })
    };
    let mut account = Holdings {
        cash: config.initial_cash_paise,
        shares: 0,
    };
    let execution = Execution {
        allocation_bps: config.allocation_bps,
        fee_bps: config.fee_bps,
        slippage_bps: config.slippage_bps,
    };
    let mut pending: Option<(Side, &str)> = None;
    for bar in warmup {
        pending = (decide(bar) == Some(Side::Buy)).then_some((Side::Buy, bar.date.as_str()));
    }
    let mut peak = account.cash;
    let mut ending = account.cash;
    let mut entry_cash = account.cash;
    let mut max_drawdown_pct = 0.0_f64;
    let mut exposure = 0_usize;
    let mut closed_trades = 0;
    let mut winning_trades = 0;
    let mut skipped_entries = 0;
    let mut turnover_paise = 0_i64;
    let mut fees_paise = 0_i64;
    let mut slippage_paise = 0_i64;
    let mut trades = Vec::new();
    let mut equity = Vec::with_capacity(bars.len());

    for bar in bars {
        // A pending decision gets only this open. Today's close, range and
        // session volume must not affect its fill, including its size.
        if let Some((side, signal_date)) = pending.take() {
            let before = account.cash;
            if let Some(trade) =
                account.execute(side, signal_date, &bar.date, bar.open_paise, execution)?
            {
                let quantity = i128::from(trade.shares);
                turnover_paise =
                    amount(i128::from(turnover_paise) + quantity * i128::from(trade.fill_paise))
                        .context("cumulative turnover")?;
                fees_paise = fees_paise
                    .checked_add(trade.fee_paise)
                    .context("cumulative fees overflow")?;
                let slip = trade.open_paise.abs_diff(trade.fill_paise);
                slippage_paise = amount(i128::from(slippage_paise) + quantity * i128::from(slip))
                    .context("cumulative slippage")?;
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

        ending = amount(
            i128::from(account.cash) + i128::from(account.shares) * i128::from(bar.close_paise),
        )?;
        peak = peak.max(ending);
        max_drawdown_pct = max_drawdown_pct.max(100.0 * (peak - ending) as f64 / peak as f64);
        exposure += usize::from(account.shares > 0);
        equity.push(EquityPoint {
            date: bar.date.clone(),
            cash_paise: account.cash,
            shares: account.shares,
            equity_paise: ending,
        });

        let decision = decide(bar);
        pending = match (decision, account.shares == 0) {
            (Some(Side::Buy), true) => Some((Side::Buy, bar.date.as_str())),
            (Some(Side::Sell), false) => Some((Side::Sell, bar.date.as_str())),
            _ => None,
        };
    }

    Ok(SimulationResult {
        ending_equity_paise: ending,
        ending_cash_paise: account.cash,
        ending_shares: account.shares,
        return_pct: 100.0 * (ending - config.initial_cash_paise) as f64
            / config.initial_cash_paise as f64,
        max_drawdown_pct,
        turnover_paise,
        fees_paise,
        slippage_paise,
        exposure_pct: 100.0 * exposure as f64 / bars.len() as f64,
        closed_trades,
        winning_trades,
        skipped_entries,
        pending_side: pending.map(|(side, _)| side),
        trades,
        equity,
    })
}
