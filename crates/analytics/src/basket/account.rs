//! Shared-cash accounting. Execution receives only the opening cross-section
//! and the prior decision; daily closes, ranges and volumes are not available.
use super::{
    BasketDecision, BasketExecution, BasketPoint, BasketPosition, BasketResult, BasketTarget,
    BasketTrade, Shortfall,
};
use crate::{
    Side, Trade,
    backtest::{Execution, Holdings, amount},
    strategies::SimulationConfig,
};
use anyhow::{Context, Result, ensure};

pub(super) struct Account<'a> {
    names: &'a [String],
    config: SimulationConfig,
    cash: i64,
    shares: Vec<u64>,
    peak: i64,
    drawdown: f64,
    exposure: usize,
    skipped: usize,
    turnover: i64,
    fees: i64,
    slippage: i64,
    equity: Vec<BasketPoint>,
    trades: Vec<BasketTrade>,
}

impl<'a> Account<'a> {
    pub(super) fn new(names: &'a [String], config: SimulationConfig) -> Self {
        Self {
            names,
            config,
            cash: config.initial_cash_paise,
            shares: vec![0; names.len()],
            peak: config.initial_cash_paise,
            drawdown: 0.0,
            exposure: 0,
            skipped: 0,
            turnover: 0,
            fees: 0,
            slippage: 0,
            equity: Vec::new(),
            trades: Vec::new(),
        }
    }

    fn net_asset_value(&self, prices: &[i64]) -> Result<i64> {
        // Narrow after each nonnegative addition. Even an extreme move
        // across many positions must fail before a wide accumulator wraps.
        self.shares
            .iter()
            .zip(prices)
            .try_fold(self.cash, |total, (&shares, &price)| {
                amount(i128::from(total) + i128::from(shares) * i128::from(price))
                    .context("basket value exceeds paise range")
            })
    }

    fn log(&mut self, i: usize, trade: Trade) -> Result<()> {
        let shares = i128::from(trade.shares);
        self.turnover = amount(i128::from(self.turnover) + shares * i128::from(trade.fill_paise))
            .context("basket turnover exceeds paise range")?;
        self.fees = self
            .fees
            .checked_add(trade.fee_paise)
            .context("basket fee overflow")?;
        self.slippage = amount(
            i128::from(self.slippage)
                + shares * i128::from(trade.open_paise.abs_diff(trade.fill_paise)),
        )
        .context("basket slippage exceeds paise range")?;
        self.trades.push(BasketTrade {
            instrument: self.names[i].clone(),
            trade,
        });
        Ok(())
    }

    pub(super) fn rebalance(
        &mut self,
        signal_date: &str,
        date: &str,
        opens: &[i64],
        selected: &[bool],
    ) -> Result<BasketExecution> {
        let opening = self.net_asset_value(opens)?;
        let count = selected.iter().filter(|&&s| s).count();
        ensure!(count > 0, "empty basket target");
        let allocated =
            amount(i128::from(opening) * i128::from(self.config.allocation_bps) / 10_000)?;
        let target = allocated / i64::try_from(count)?;
        let reserve = opening - allocated;
        // Allocation has already been applied to total opening NAV. A leg
        // trades inside its own budget using the single-asset fill policy.
        let execution = Execution {
            allocation_bps: 10_000,
            fee_bps: self.config.fee_bps,
            slippage_bps: self.config.slippage_bps,
        };
        let mut needs = vec![0_i64; opens.len()];
        let mut total = 0_i64;

        // Phase 1: sell deselections and trim overweights. Never churn the
        // full book just because a scheduled decision retained a name.
        for (i, &open) in opens.iter().enumerate() {
            let desired = if selected[i] {
                u64::try_from(target / open)?
            } else {
                0
            };
            if self.shares[i] > desired {
                let mut leg = Holdings {
                    cash: self.cash,
                    shares: self.shares[i] - desired,
                };
                let trade = leg
                    .execute(Side::Sell, signal_date, date, open, execution)?
                    .context("missing basket sale")?;
                self.cash = leg.cash;
                self.shares[i] = desired;
                self.log(i, trade)?;
            } else if self.shares[i] < desired {
                let held = amount(i128::from(self.shares[i]) * i128::from(open))?;
                needs[i] = target - held;
                total = total
                    .checked_add(needs[i])
                    .context("basket target overflow")?;
            }
        }
        // Phase 2: scale all target deficits by the SAME fraction if sales
        // costs or reserves constrain buying power. Whole-share dust stays
        // in cash instead of favoring the first instrument in the file.
        let available = (self.cash - reserve).clamp(0, total);
        let mut targets = Vec::with_capacity(count);
        for (i, &open) in opens.iter().enumerate() {
            if !selected[i] {
                continue;
            }
            let desired = u64::try_from(target / open)?;
            let mut budget = 0;
            if needs[i] > 0 {
                budget = amount(i128::from(needs[i]) * i128::from(available) / i128::from(total))?;
                let mut leg = Holdings {
                    cash: budget,
                    shares: 0,
                };
                if let Some(trade) = leg.execute(Side::Buy, signal_date, date, open, execution)? {
                    self.cash = amount(i128::from(self.cash) - i128::from(budget - leg.cash))?;
                    self.shares[i] = self.shares[i]
                        .checked_add(trade.shares)
                        .context("basket share overflow")?;
                    self.log(i, trade)?;
                }
            }
            let actual = self.shares[i];
            ensure!(actual <= desired, "position exceeds whole-share target");
            self.skipped += usize::from(actual == 0);
            let shortfall = if desired == 0 {
                Some(Shortfall::TargetBelowOneShare)
            } else if actual < desired {
                Some(Shortfall::InsufficientCashAfterCosts)
            } else {
                None
            };
            targets.push(BasketTarget {
                instrument: self.names[i].clone(),
                open_paise: open,
                target_shares: desired,
                actual_shares: actual,
                buy_budget_paise: budget,
                shortfall,
            });
        }
        Ok(BasketExecution {
            date: date.to_owned(),
            opening_equity_paise: opening,
            target_per_asset_paise: target,
            targets,
        })
    }

    pub(super) fn mark(&mut self, date: &str, prices: &[i64]) -> Result<()> {
        let equity = self.net_asset_value(prices)?;
        self.peak = self.peak.max(equity);
        self.drawdown = self
            .drawdown
            .max(100.0 * (self.peak - equity) as f64 / self.peak as f64);
        let open_positions = self.shares.iter().filter(|&&s| s > 0).count();
        self.exposure += usize::from(open_positions > 0);
        self.equity.push(BasketPoint {
            date: date.to_owned(),
            cash_paise: self.cash,
            equity_paise: equity,
            open_positions,
        });
        Ok(())
    }

    pub(super) fn finish(
        self,
        prices: &[i64],
        decisions: Vec<BasketDecision>,
    ) -> Result<BasketResult> {
        let ending = self.net_asset_value(prices)?;
        let mut positions = Vec::new();
        for (i, &price) in prices.iter().enumerate() {
            let shares = self.shares[i];
            if shares > 0 {
                positions.push(BasketPosition {
                    instrument: self.names[i].clone(),
                    shares,
                    last_close_paise: price,
                    market_value_paise: amount(i128::from(shares) * i128::from(price))?,
                });
            }
        }
        Ok(BasketResult {
            ending_cash_paise: self.cash,
            ending_equity_paise: ending,
            return_pct: 100.0 * (ending - self.config.initial_cash_paise) as f64
                / self.config.initial_cash_paise as f64,
            max_drawdown_pct: self.drawdown,
            turnover_paise: self.turnover,
            fees_paise: self.fees,
            slippage_paise: self.slippage,
            exposure_pct: 100.0 * self.exposure as f64 / self.equity.len() as f64,
            skipped_entries: self.skipped,
            ending_positions: positions,
            trades: self.trades,
            equity: self.equity,
            decisions,
        })
    }
}
