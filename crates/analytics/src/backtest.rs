use super::{Window, validate_series};
use anyhow::{Context, Result, ensure};
use artha_domain::Bar;
use serde::Serialize;
use std::cmp::Ordering;

const BPS: i128 = 10_000;

#[derive(Debug, Clone, Copy, Serialize)]
pub struct BacktestConfig {
    pub fast: usize,
    pub slow: usize,
    pub initial_cash_paise: i64,
    /// Applied to notional on *each* simulated fill, rounded up to a paisa.
    pub fee_bps: u32,
    /// Adverse movement from the next observed open on each leg.
    pub slippage_bps: u32,
}

impl Default for BacktestConfig {
    fn default() -> Self {
        Self {
            fast: 5,
            slow: 20,
            initial_cash_paise: 1_000_000,
            fee_bps: 0,
            slippage_bps: 0,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Side {
    Buy,
    Sell,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Trade {
    pub signal_date: String,
    pub date: String,
    pub side: Side,
    pub shares: u64,
    pub open_paise: i64,
    pub fill_paise: i64,
    pub fee_paise: i64,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct EquityPoint {
    pub date: String,
    pub cash_paise: i64,
    pub shares: u64,
    pub equity_paise: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Backtest {
    pub instrument: String,
    pub config: BacktestConfig,
    pub initial_cash_paise: i64,
    pub ending_equity_paise: i64,
    pub return_pct: f64,
    /// Positive magnitude of the worst observed close-to-peak fall.
    pub max_drawdown_pct: f64,
    pub trades: Vec<Trade>,
    pub equity: Vec<EquityPoint>,
    pub pending_side: Option<Side>,
    pub skipped_entries: usize,
}

pub(super) fn amount(value: i128) -> Result<i64> {
    ensure!(value >= 0, "negative cash balance");
    i64::try_from(value).context("paper amount exceeds paise range")
}

fn ceil_bps(value: i128) -> i128 {
    (value + BPS - 1) / BPS
}

#[derive(Default)]
pub(super) struct Holdings {
    pub(super) cash: i64,
    pub(super) shares: u64,
}

/// Shared execution policy for the legacy crossover and the strategy suite.
#[derive(Clone, Copy)]
pub(super) struct Execution {
    pub(super) fee_bps: u32,
    pub(super) slippage_bps: u32,
    pub(super) allocation_bps: u32,
}

impl Holdings {
    // No access to this bar's close, range, volume, or any subsequent price.
    pub(super) fn execute(
        &mut self,
        side: Side,
        signal_date: &str,
        date: &str,
        open: i64,
        config: Execution,
    ) -> Result<Option<Trade>> {
        let slip = i128::from(config.slippage_bps);
        let rate = i128::from(config.fee_bps);
        let fill = amount(match side {
            Side::Buy => ceil_bps(i128::from(open) * (BPS + slip)),
            Side::Sell => i128::from(open) * (BPS - slip) / BPS,
        })?;
        ensure!(fill > 0, "slippage leaves a fill below one paisa");
        let shares = match side {
            Side::Buy => {
                // Integer cash >= gross + ceil(gross * rate / 10000).
                let allocated = i128::from(self.cash) * i128::from(config.allocation_bps) / BPS;
                let budget = allocated * BPS / (BPS + rate);
                u64::try_from(budget / i128::from(fill))?
            }
            Side::Sell => self.shares,
        };
        if shares == 0 {
            return Ok(None);
        }
        let gross = amount(i128::from(shares) * i128::from(fill))?;
        let fee = amount(ceil_bps(i128::from(gross) * rate))?;
        let proceeds = match side {
            Side::Buy => -gross,
            Side::Sell => gross,
        };
        self.cash = amount(i128::from(self.cash) + i128::from(proceeds) - i128::from(fee))?;
        self.shares = if side == Side::Buy { shares } else { 0 };
        Ok(Some(Trade {
            signal_date: signal_date.to_owned(),
            date: date.to_owned(),
            side,
            shares,
            open_paise: open,
            fill_paise: fill,
            fee_paise: fee,
        }))
    }
}

/// Long-only whole-share simulation. A strict close crossover relative to a
/// previous *observed pair* can fill at the following bar's open, never earlier.
/// Mark open positions at the final close; no hidden sale or future observation.
pub fn backtest(bars: &[Bar], config: &BacktestConfig) -> Result<Backtest> {
    ensure!(
        config.fast > 0 && config.fast < config.slow,
        "expected 0 < fast < slow"
    );
    ensure!(
        config.initial_cash_paise > 0,
        "initial cash must be positive"
    );
    ensure!(
        config.fee_bps < 10_000 && config.slippage_bps < 10_000,
        "fees and slippage must be below 10000 bps"
    );
    ensure!(
        config.slow <= bars.len().saturating_sub(2),
        "need at least slow + 2 bars for a crossover and next open"
    );
    validate_series(bars)?;

    let mut account = Holdings {
        cash: config.initial_cash_paise,
        shares: 0,
    };
    let execution = Execution {
        fee_bps: config.fee_bps,
        slippage_bps: config.slippage_bps,
        allocation_bps: 10_000,
    };
    let mut fast = Window::new(config.fast);
    let mut slow = Window::new(config.slow);
    let mut previous = None;
    let mut pending: Option<(Side, &str)> = None;
    let mut skipped_entries = 0;
    let mut trades = Vec::new();
    let mut equity = Vec::with_capacity(bars.len());
    let mut peak = account.cash;
    let mut max_drawdown_pct = 0.0_f64;
    let mut ending = account.cash;

    for bar in bars {
        if let Some((side, signal_date)) = pending.take() {
            if let Some(trade) =
                account.execute(side, signal_date, &bar.date, bar.open_paise, execution)?
            {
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
        equity.push(EquityPoint {
            date: bar.date.clone(),
            cash_paise: account.cash,
            shares: account.shares,
            equity_paise: ending,
        });

        let pair = fast.push(bar.close_paise).zip(slow.push(bar.close_paise));
        if let Some((short_sum, long_sum)) = pair {
            let a = short_sum
                .checked_mul(config.slow as i128)
                .context("window too large")?;
            let b = long_sum
                .checked_mul(config.fast as i128)
                .context("window too large")?;
            let current = a.cmp(&b);
            if let Some(prior) = previous {
                let side = match (account.shares == 0, prior, current) {
                    (true, Ordering::Less | Ordering::Equal, Ordering::Greater) => Some(Side::Buy),
                    (false, Ordering::Greater | Ordering::Equal, Ordering::Less) => {
                        Some(Side::Sell)
                    }
                    _ => None,
                };
                pending = side.map(|s| (s, bar.date.as_str()));
            }
            previous = Some(current);
        }
    }

    Ok(Backtest {
        instrument: bars[0].instrument.clone(),
        config: *config,
        initial_cash_paise: config.initial_cash_paise,
        ending_equity_paise: ending,
        return_pct: 100.0 * (ending - config.initial_cash_paise) as f64
            / config.initial_cash_paise as f64,
        max_drawdown_pct,
        trades,
        equity,
        pending_side: pending.map(|(side, _)| side),
        skipped_entries,
    })
}
