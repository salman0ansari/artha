//! Synchronized stock history. A comparison name may already be a member;
//! if external it is authorized in the same SQLite snapshot, never ranked.
use super::{EVERY, LOOKBACK, Selection, TOP};
use crate::lab::{
    Form, Outcome,
    report::{Fill, Ledger, Mark, Report, Unit},
};
use anyhow::{Context, Result, ensure};
use artha_analytics::basket::{
    BasketConfig, BasketDecision, BasketPosition, BasketReport, BasketResult, BasketStrategy,
    MAX_ASSETS, simulate_basket, simulate_basket_against,
};
use artha_data::Database;
use std::collections::BTreeSet;

pub struct Request {
    members: BTreeSet<String>,
    benchmark: Option<String>,
    from: Option<String>,
    through: Option<String>,
    strategy: BasketStrategy,
    config: BasketConfig,
}

pub struct Named {
    pub instrument: String,
    pub result: Ledger,
    pub excess_pp: f64,
}

pub struct Details {
    pub universe: Vec<String>,
    pub decisions: Vec<BasketDecision>,
    pub positions: Vec<BasketPosition>,
    pub first_execution: String,
    pub named: Option<Named>,
}

impl Details {
    pub fn decision_at(&self, date: &str) -> Option<usize> {
        self.decisions
            .partition_point(|row| row.signal_date.as_str() <= date)
            .checked_sub(1)
    }
}

impl Request {
    pub fn new(form: &Form, selection: &Selection) -> Result<Self> {
        ensure!(
            form.spot.is_none(),
            "A basket can only use NSE/BSE stock history."
        );
        ensure!(
            (2..=MAX_ASSETS).contains(&selection.members.len()),
            "Choose 2 to {MAX_ASSETS} stocks."
        );
        let (from, through) = form.bounds()?;
        let positive = |index: usize| -> Result<usize> {
            form.fields[index]
                .value
                .parse::<usize>()
                .with_context(|| format!("{} must be a whole number.", form.fields[index].label))
        };
        let strategy = if selection.momentum {
            BasketStrategy::Momentum {
                lookback: positive(LOOKBACK)?,
                top: positive(TOP)?,
            }
        } else {
            BasketStrategy::EqualWeight
        };
        strategy.minimum_bars(selection.members.len())?;
        let config = BasketConfig {
            execution: form.execution()?,
            rebalance_every: positive(EVERY)?,
        };
        config.validate()?;
        Ok(Self {
            members: selection.members.clone(),
            benchmark: selection.benchmark.clone(),
            from,
            through,
            strategy,
            config,
        })
    }

    pub fn evaluate(&self, db: &Database) -> Result<Outcome> {
        let mut names = self.members.clone();
        let external = self
            .benchmark
            .as_ref()
            .is_some_and(|name| names.insert(name.clone()));
        ensure!(
            names.len() <= MAX_ASSETS,
            "Maximum {MAX_ASSETS} distinct instruments includes a separate benchmark."
        );
        let names: Vec<_> = names.into_iter().collect();
        // Permission and total-history checks precede the date restriction.
        let mut histories = db.simulation_basket(&names)?;
        for history in &mut histories {
            let name = history[0].instrument.clone();
            history.retain(|bar| {
                self.from.as_ref().is_none_or(|a| &bar.date >= a)
                    && self.through.as_ref().is_none_or(|z| &bar.date <= z)
            });
            ensure!(
                !history.is_empty(),
                "No eligible observations for {name} in this date window."
            );
        }
        let (basket, named) = if let Some(symbol) = &self.benchmark {
            let at = histories
                .iter()
                .position(|h| &h[0].instrument == symbol)
                .context("Named benchmark absent from the authorized history.")?;
            let extra = external.then(|| histories.remove(at));
            let reference = extra.as_ref().unwrap_or_else(|| &histories[at]);
            let pair = simulate_basket_against(&histories, reference, self.strategy, &self.config)?;
            (
                pair.basket,
                Some(Named {
                    instrument: pair.benchmark_instrument,
                    result: project(pair.named_buy_and_hold)?,
                    excess_pp: pair.excess_vs_named_pp,
                }),
            )
        } else {
            (
                simulate_basket(&histories, self.strategy, &self.config)?,
                None,
            )
        };
        Outcome::new(project_report(basket, named)?, 0)
    }
}

fn project_report(mut basket: BasketReport, named: Option<Named>) -> Result<Report> {
    let n = basket.universe.len();
    let model = match basket.strategy {
        BasketStrategy::EqualWeight => "Equal weight".into(),
        BasketStrategy::Momentum { top, .. } => format!("Momentum · {top}/{n}"),
    };
    let details = Details {
        universe: basket.universe,
        decisions: std::mem::take(&mut basket.result.decisions),
        positions: std::mem::take(&mut basket.result.ending_positions),
        first_execution: basket.first_execution_date,
        named,
    };
    let result = project(basket.result)?;
    Ok(Report {
        instrument: format!("{n} STOCKS"),
        model,
        unit: Unit::Basket,
        initial: basket.config.execution.initial_cash_paise.try_into()?,
        first_date: basket.first_date,
        last_date: basket.last_date,
        bars: basket.bars,
        result,
        buy_and_hold: project(basket.buy_and_hold)?,
        excess_return_pp: basket.excess_return_pp,
        basket: Some(details),
    })
}

fn project(r: BasketResult) -> Result<Ledger> {
    Ok(Ledger {
        ending_equity: r.ending_equity_paise.try_into()?,
        ending_quantity: r
            .equity
            .last()
            .context("Missing final valuation.")?
            .open_positions as u128,
        turnover: r.turnover_paise.try_into()?,
        fees: r.fees_paise.try_into()?,
        slippage: r.slippage_paise.try_into()?,
        return_pct: r.return_pct,
        max_drawdown_pct: r.max_drawdown_pct,
        exposure_pct: r.exposure_pct,
        skipped_entries: r.skipped_entries,
        round_trips: None,
        trades: r
            .trades
            .into_iter()
            .map(|entry| {
                let t = entry.trade;
                Ok(Fill {
                    instrument: Some(entry.instrument),
                    signal_date: t.signal_date,
                    date: t.date,
                    side: t.side,
                    quantity: t.shares.into(),
                    open: t.open_paise.try_into()?,
                    fill: t.fill_paise.try_into()?,
                    fee: t.fee_paise.try_into()?,
                })
            })
            .collect::<Result<Vec<_>>>()?,
        equity: r
            .equity
            .into_iter()
            .map(|point| {
                Ok(Mark {
                    date: point.date,
                    cash: point.cash_paise.try_into()?,
                    quantity: point.open_positions as u128,
                    equity: point.equity_paise.try_into()?,
                })
            })
            .collect::<Result<Vec<_>>>()?,
    })
}
