//! Expanding-window, out-of-sample evaluation for a fixed local parameter
//! grid. Stored histories must pass `Database::simulation_history` before
//! date slicing. This module cannot determine whether bare bars are licensed.
use super::{RecipeBundle, SimulationResult, Strategy, engine::replay};
use crate::validate_series;
use anyhow::{Context, Result, ensure};
use artha_domain::Bar;
use serde::Serialize;

pub const MAX_CANDIDATES: usize = 12;
pub const MAX_FOLDS: usize = 64;
pub const MAX_VISITS: usize = 250_000;
const MAX_HISTORY: usize = 100_000;
const MAX_REQUIRED: usize = 512;

/// All lengths count observed sessions, not calendar days.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub struct Plan {
    pub initial_train: usize,
    pub validation: usize,
    pub step: usize,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct Window {
    /// Half-open offsets into the date-filtered history; dates are inclusive.
    pub start_index: usize,
    pub end_exclusive: usize,
    pub bars: usize,
    pub first_date: String,
    pub last_date: String,
}

impl Window {
    fn new(bars: &[Bar], start: usize, end: usize) -> Self {
        Self {
            start_index: start,
            end_exclusive: end,
            bars: end - start,
            first_date: bars[start].date.clone(),
            last_date: bars[end - 1].date.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Score {
    pub recipe_id: String,
    pub ending_equity_paise: i64,
    pub return_pct: f64,
    pub max_drawdown_pct: f64,
    pub fees_paise: i64,
    pub slippage_paise: i64,
    pub fills: usize,
    pub ending_shares: u64,
    pub pending_side: Option<crate::Side>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Fold {
    pub number: usize,
    pub training: Window,
    pub validation: Window,
    /// A step larger than validation leaves training-only dates here.
    pub gap_before: Option<Window>,
    pub training_ranking: Vec<Score>,
    pub selected_id: String,
    pub selected_strategy: Strategy,
    pub validation_result: SimulationResult,
    pub buy_and_hold: SimulationResult,
    pub excess_return_pp: f64,
}

#[derive(Debug, Default, PartialEq, Serialize)]
pub struct Summary {
    pub validation_bars: usize,
    pub mean_return_pct: f64,
    pub mean_buy_and_hold_return_pct: f64,
    pub mean_excess_return_pp: f64,
    pub worst_fold_drawdown_pct: f64,
    pub positive_folds: usize,
    pub outperforming_folds: usize,
    pub fills: usize,
    pub folds_ending_long: usize,
    pub folds_ending_pending: usize,
}

#[derive(Debug, Serialize)]
pub struct Report {
    pub instrument: String,
    pub history: Window,
    pub grid: RecipeBundle,
    pub plan: Plan,
    pub selection_rule: &'static str,
    pub account_policy: &'static str,
    pub folds: Vec<Fold>,
    pub unscored_tail: Option<Window>,
    pub summary: Summary,
}

impl Plan {
    /// Validate the declared search space and window shape before opening a
    /// user's price history. Evaluation repeats the guard for direct callers.
    pub fn validate_grid(self, grid: &RecipeBundle) -> Result<()> {
        grid.validate()?;
        let entries = &grid.strategies;
        let count = entries.len();
        ensure!(
            (2..=MAX_CANDIDATES).contains(&count),
            "walk-forward requires 2..={MAX_CANDIDATES} fixed parameter candidates"
        );
        ensure!(
            self.initial_train > 0 && self.validation > 0 && self.step > 0,
            "train, validation and step must be positive"
        );
        ensure!(
            self.step >= self.validation,
            "step must be at least validation to prevent overlapping holdouts"
        );
        for (i, entry) in entries.iter().enumerate() {
            ensure!(
                entry.config == entries[0].config,
                "every candidate must use the same capital, allocation, fees and slippage"
            );
            ensure!(
                entry.strategy.name() == entries[0].strategy.name(),
                "use one strategy family per walk-forward grid"
            );
            ensure!(
                !entries[..i].iter().any(|e| e.strategy == entry.strategy),
                "duplicate parameter candidate: {}",
                entry.id
            );
            let needed = entry.strategy.minimum_bars()?;
            ensure!(
                needed <= MAX_REQUIRED,
                "candidate {} requires more than {MAX_REQUIRED} warm-up and execution bars",
                entry.id
            );
            ensure!(
                needed <= self.initial_train,
                "candidate {} needs at least {needed} initial training bars",
                entry.id
            );
        }
        Ok(())
    }

    fn fold_count(self, n: usize, count: usize) -> Result<usize> {
        ensure!(
            n <= MAX_HISTORY,
            "walk-forward window exceeds {MAX_HISTORY} bars"
        );
        let first = self
            .initial_train
            .checked_add(self.validation)
            .context("train plus validation overflows the observation range")?;
        let folds = n
            .checked_sub(first)
            .map_or(0, |remaining| 1 + remaining / self.step);
        ensure!(
            (2..=MAX_FOLDS).contains(&folds),
            "need 2..={MAX_FOLDS} complete, non-overlapping validation windows; found {folds}"
        );

        // Every end is <= n by construction. Charge every candidate on the
        // training prefix, the selected rule's indicator warm-up, both
        // validation replays and the benchmark's one decision close.
        let mut visits = 0;
        for i in 0..folds {
            let train = self.initial_train + i * self.step;
            visits += train * (count + 1) + self.validation * 2 + 1;
            ensure!(
                visits <= MAX_VISITS,
                "walk-forward exceeds {MAX_VISITS} simulated bar visits; use a shorter history or fewer candidates"
            );
        }
        Ok(folds)
    }
}

// No validation observations or future dates enter this function. Compare
// exact net paise, never rounded display percentages or holdout outcomes.
fn rank(training: &[Bar], grid: &RecipeBundle) -> Result<Vec<Score>> {
    let mut scores = Vec::with_capacity(grid.strategies.len());
    for entry in &grid.strategies {
        let r = replay(training, entry.strategy, &entry.config, &[])
            .with_context(|| format!("training candidate {}", entry.id))?;
        scores.push(Score {
            recipe_id: entry.id.clone(),
            ending_equity_paise: r.ending_equity_paise,
            return_pct: r.return_pct,
            max_drawdown_pct: r.max_drawdown_pct,
            fees_paise: r.fees_paise,
            slippage_paise: r.slippage_paise,
            fills: r.trades.len(),
            ending_shares: r.ending_shares,
            pending_side: r.pending_side,
        });
    }
    scores.sort_by(|a, b| {
        b.ending_equity_paise
            .cmp(&a.ending_equity_paise)
            .then_with(|| a.recipe_id.cmp(&b.recipe_id))
    });
    Ok(scores)
}

/// Evaluate complete, disjoint holdouts. Earlier holdouts become past data
/// when the training prefix expands; no holdout return is counted twice.
pub fn evaluate(bars: &[Bar], grid: &RecipeBundle, plan: Plan) -> Result<Report> {
    plan.validate_grid(grid)?;
    let count = plan.fold_count(bars.len(), grid.strategies.len())?;
    validate_series(bars)?;
    let mut folds = Vec::with_capacity(count);
    let mut previous_end = plan.initial_train;
    for i in 0..count {
        let cutoff = plan.initial_train + i * plan.step;
        let end = cutoff + plan.validation;
        let training = &bars[..cutoff];
        let scores = rank(training, grid).with_context(|| format!("fold {}", i + 1))?;
        let best = grid
            .strategies
            .iter()
            .find(|e| e.id == scores[0].recipe_id)
            .context("winning candidate not present")?;
        // Account starts flat. The model sees all training observations in
        // order but can act only on a fresh final-close entry. The static
        // reference needs just that close to request its single purchase.
        let validation = &bars[cutoff..end];
        let result = replay(validation, best.strategy, &best.config, training)
            .with_context(|| format!("fold {} validation for {}", i + 1, best.id))?;
        let hold = replay(
            validation,
            Strategy::BuyAndHold,
            &best.config,
            &bars[cutoff - 1..cutoff],
        )
        .with_context(|| format!("fold {} buy-and-hold", i + 1))?;
        let excess_return_pp = 100.0
            * (result.ending_equity_paise - hold.ending_equity_paise) as f64
            / best.config.initial_cash_paise as f64;
        folds.push(Fold {
            number: i + 1,
            training: Window::new(bars, 0, cutoff),
            validation: Window::new(bars, cutoff, end),
            gap_before: (previous_end < cutoff).then(|| Window::new(bars, previous_end, cutoff)),
            training_ranking: scores,
            selected_id: best.id.clone(),
            selected_strategy: best.strategy,
            validation_result: result,
            buy_and_hold: hold,
            excess_return_pp,
        });
        previous_end = end;
    }
    Ok(Report {
        instrument: bars[0].instrument.clone(),
        history: Window::new(bars, 0, bars.len()),
        grid: grid.clone(),
        plan,
        selection_rule: "highest net training ending equity in paise; ties by ascending recipe ID",
        account_policy: "Fresh cash each holdout; warm indicators; mark at last close; no forced exit or compounding",
        summary: summarize(&folds, grid.strategies[0].config.initial_cash_paise),
        folds,
        unscored_tail: (previous_end < bars.len())
            .then(|| Window::new(bars, previous_end, bars.len())),
    })
}

fn summarize(folds: &[Fold], initial: i64) -> Summary {
    // Equal initial capital, all windows equally long. Use wide integer sums
    // so neither aggregation nor subtraction loses small paise differences.
    let base = i128::from(initial) * folds.len() as i128;
    let mut model_total = 0_i128;
    let mut hold_total = 0_i128;
    let pct = |delta: i128| 100.0 * delta as f64 / base as f64;
    let mut summary = Summary::default();
    for fold in folds {
        let r = &fold.validation_result;
        model_total += i128::from(r.ending_equity_paise);
        hold_total += i128::from(fold.buy_and_hold.ending_equity_paise);
        summary.validation_bars += fold.validation.bars;
        summary.worst_fold_drawdown_pct = summary.worst_fold_drawdown_pct.max(r.max_drawdown_pct);
        summary.positive_folds += usize::from(r.ending_equity_paise > initial);
        summary.outperforming_folds +=
            usize::from(r.ending_equity_paise > fold.buy_and_hold.ending_equity_paise);
        summary.fills += r.trades.len();
        summary.folds_ending_long += usize::from(r.ending_shares > 0);
        summary.folds_ending_pending += usize::from(r.pending_side.is_some());
    }
    summary.mean_return_pct = pct(model_total - base);
    summary.mean_buy_and_hold_return_pct = pct(hold_total - base);
    summary.mean_excess_return_pp = pct(model_total - hold_total);
    summary
}
