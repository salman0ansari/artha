use super::{
    BasketBenchmark, BasketComparison, BasketConfig, BasketDecision, BasketReport, BasketResult,
    BasketStrategy, MAX_OBSERVATIONS, RankedAsset, account::Account,
};
use crate::validate_series;
use anyhow::{Context, Result, bail, ensure};
use artha_domain::Bar;

/// Replay one synchronized, independently authorized history per instrument.
/// Every history must have exactly the same dates: no implicit intersection,
/// stale marks, synthetic opens, partial universes or mixed-day rankings.
/// Buy-and-hold starts at the same eligible open, after the same warm-up.
pub fn simulate_basket(
    histories: &[Vec<Bar>],
    strategy: BasketStrategy,
    config: &BasketConfig,
) -> Result<BasketReport> {
    let (universe, first) = prepare(histories, strategy, config)?;
    run(&universe, first, strategy, config)
}

/// Add a named whole-share buy-and-hold comparison, never an extra ranking
/// candidate. The caller must independently authorize the benchmark through
/// the same simulation gate and apply the same date bounds as every member.
pub fn simulate_basket_against(
    histories: &[Vec<Bar>],
    benchmark: &[Bar],
    strategy: BasketStrategy,
    config: &BasketConfig,
) -> Result<BasketComparison> {
    let (universe, first) = prepare(histories, strategy, config)?;
    ensure!(!benchmark.is_empty(), "missing named benchmark history");
    ensure!(
        benchmark.len() <= MAX_OBSERVATIONS,
        "named benchmark exceeds observation bound"
    );
    validate_series(benchmark).context("invalid named benchmark history")?;
    check_calendar(&[universe[0], benchmark])?;
    let name = &benchmark[0].instrument;
    if let Some(&member) = universe.iter().find(|s| s[0].instrument == *name) {
        ensure!(
            member == benchmark,
            "named benchmark conflicts with basket history for {name}"
        );
    } else {
        // All rows have the same count after calendar validation.
        ensure!(
            benchmark.len() <= MAX_OBSERVATIONS / (universe.len() + 1),
            "basket and benchmark exceed {MAX_OBSERVATIONS} distinct observations"
        );
    }
    let basket = run(&universe, first, strategy, config)?;
    let named_buy_and_hold = replay(
        &[benchmark],
        std::slice::from_ref(name),
        first,
        None,
        config,
    )
    .context("named buy-and-hold benchmark")?;
    let excess_vs_named_pp = 100.0
        * (basket.result.ending_equity_paise - named_buy_and_hold.ending_equity_paise) as f64
        / config.execution.initial_cash_paise as f64;
    Ok(BasketComparison {
        basket,
        benchmark_instrument: name.clone(),
        named_buy_and_hold,
        excess_vs_named_pp,
    })
}

fn prepare<'a>(
    histories: &'a [Vec<Bar>],
    strategy: BasketStrategy,
    config: &BasketConfig,
) -> Result<(Vec<&'a [Bar]>, usize)> {
    config.validate()?;
    let required = strategy.minimum_bars(histories.len())?;
    let universe = aligned(histories)?;
    ensure!(
        universe[0].len() >= required,
        "basket needs at least {required} shared observations for a decision and next open"
    );
    Ok((universe, required - 2))
}

fn run(
    universe: &[&[Bar]],
    first: usize,
    strategy: BasketStrategy,
    config: &BasketConfig,
) -> Result<BasketReport> {
    let dates = universe[0];
    let names = universe
        .iter()
        .map(|series| series[0].instrument.clone())
        .collect::<Vec<_>>();
    let result = replay(universe, &names, first, Some(strategy), config)?;
    let buy_and_hold = replay(universe, &names, first, None, config)
        .context("equal-weight buy-and-hold benchmark")?;
    let excess_return_pp = 100.0
        * (result.ending_equity_paise - buy_and_hold.ending_equity_paise) as f64
        / config.execution.initial_cash_paise as f64;
    Ok(BasketReport {
        universe: names,
        strategy,
        config: *config,
        first_date: dates[0].date.clone(),
        last_date: dates[dates.len() - 1].date.clone(),
        bars: dates.len(),
        first_signal_date: dates[first].date.clone(),
        first_execution_date: dates[first + 1].date.clone(),
        benchmark: BasketBenchmark::EqualWeightBuyAndHold,
        result,
        buy_and_hold,
        excess_return_pp,
    })
}

fn aligned(histories: &[Vec<Bar>]) -> Result<Vec<&[Bar]>> {
    let mut total = 0;
    let mut rows = Vec::with_capacity(histories.len());
    for (i, history) in histories.iter().enumerate() {
        ensure!(
            !history.is_empty(),
            "missing basket history at input position {}",
            i + 1
        );
        ensure!(
            history.len() <= MAX_OBSERVATIONS - total,
            "basket exceeds {MAX_OBSERVATIONS} observations across all instruments"
        );
        total += history.len();
        rows.push(history.as_slice());
    }
    for (i, series) in rows.iter().enumerate() {
        validate_series(series)
            .with_context(|| format!("invalid basket history at input position {}", i + 1))?;
    }
    rows.sort_by(|a, b| a[0].instrument.cmp(&b[0].instrument));
    for pair in rows.windows(2) {
        ensure!(
            pair[0][0].instrument != pair[1][0].instrument,
            "duplicate basket instrument {}",
            pair[0][0].instrument
        );
    }
    check_calendar(&rows)?;
    Ok(rows)
}

fn check_calendar(rows: &[&[Bar]]) -> Result<()> {
    // Compare with the first symbol and retain the earliest discrepancy,
    // independent of the order in which the user supplied the universe.
    let reference = rows[0];
    let mut missing: Option<(&str, &str)> = None;
    for series in &rows[1..] {
        let different = reference
            .iter()
            .zip(*series)
            .take_while(|(a, b)| a.date == b.date)
            .count();
        let missing_here = match (reference.get(different), series.get(different)) {
            (None, None) => continue,
            (Some(a), Some(b)) if b.date < a.date => {
                (b.date.as_str(), reference[0].instrument.as_str())
            }
            (Some(a), _) => (a.date.as_str(), series[0].instrument.as_str()),
            (None, Some(b)) => (b.date.as_str(), reference[0].instrument.as_str()),
        };
        missing = Some(missing.map_or(missing_here, |old| old.min(missing_here)));
    }
    if let Some((date, name)) = missing {
        bail!("missing {name} on {date}; basket histories must cover identical observed sessions");
    }
    Ok(())
}

// Only the ranking cutoff and its exact historical anchor enter this
// function. Inputs are already in lexical key order; input order cannot
// arbitrate a tie, and rounded percentages are never used for selection.
fn decide(
    names: &[String],
    date: &str,
    closes: &[i64],
    anchor: Option<(&str, Vec<i64>, usize)>,
) -> (BasketDecision, Vec<bool>) {
    let mut indices = (0..names.len()).collect::<Vec<_>>();
    if let Some((_, start, _)) = &anchor {
        indices.sort_by(|&a, &b| {
            let left = i128::from(closes[a]) * i128::from(start[b]);
            let right = i128::from(closes[b]) * i128::from(start[a]);
            right.cmp(&left).then(a.cmp(&b))
        });
    }
    let count = anchor.as_ref().map_or(names.len(), |(_, _, count)| *count);
    let mut selected = vec![false; names.len()];
    let ranking = indices
        .into_iter()
        .enumerate()
        .map(|(rank, i)| {
            let start = anchor.as_ref().map(|(_, prices, _)| prices[i]);
            selected[i] = rank < count;
            RankedAsset {
                instrument: names[i].clone(),
                start_close_paise: start,
                close_paise: closes[i],
                return_pct: start.map(|p| 100.0 * (closes[i] - p) as f64 / p as f64),
                selected: selected[i],
            }
        })
        .collect();
    let decision = BasketDecision {
        signal_date: date.to_owned(),
        lookback_start: anchor.map(|(date, _, _)| date.to_owned()),
        ranking,
        execution: None,
    };
    (decision, selected)
}

fn replay(
    universe: &[&[Bar]],
    names: &[String],
    first: usize,
    strategy: Option<BasketStrategy>,
    config: &BasketConfig,
) -> Result<BasketResult> {
    let mut account = Account::new(names, config.execution);
    let mut pending: Option<Vec<bool>> = None;
    let mut decisions = Vec::<BasketDecision>::new();
    let mut closes = Vec::with_capacity(universe.len());
    for (i, bar) in universe[0].iter().enumerate() {
        if let Some(selected) = pending.take() {
            let decision = decisions.last_mut().context("missing basket decision")?;
            let opens = universe.iter().map(|s| s[i].open_paise).collect::<Vec<_>>();
            decision.execution =
                Some(account.rebalance(&decision.signal_date, &bar.date, &opens, &selected)?);
        }
        closes.clear();
        closes.extend(universe.iter().map(|s| s[i].close_paise));
        account.mark(&bar.date, &closes)?;
        let scheduled = i == first
            || (strategy.is_some()
                && i > first
                && (i - first).is_multiple_of(config.rebalance_every));
        if scheduled {
            let anchor = match strategy {
                Some(BasketStrategy::Momentum { lookback, top }) => {
                    let start = i - lookback;
                    Some((
                        universe[0][start].date.as_str(),
                        universe.iter().map(|s| s[start].close_paise).collect(),
                        top,
                    ))
                }
                _ => None,
            };
            let (decision, selected) = decide(names, &bar.date, &closes, anchor);
            decisions.push(decision);
            pending = Some(selected);
        }
    }
    account.finish(&closes, decisions)
}
