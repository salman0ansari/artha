//! No accounts or providers. All prices below are invented integer paise.
use artha_analytics::{
    Side::{Buy, Sell},
    strategies::{
        Recipe, RecipeBundle, SimulationConfig, Strategy, simulate,
        walk_forward::{MAX_CANDIDATES, Plan, evaluate},
    },
};
use artha_domain::Bar;

fn sample(prices: impl IntoIterator<Item = i64>) -> Vec<Bar> {
    prices
        .into_iter()
        .enumerate()
        .map(|(i, p)| Bar {
            instrument: "NSE:FIXTURE".into(),
            date: format!(
                "{:04}-{:02}-{:02}",
                2000 + i / 336,
                (i / 28) % 12 + 1,
                i % 28 + 1
            ),
            open_paise: p,
            high_paise: p,
            low_paise: p,
            close_paise: p,
            volume: 100,
        })
        .collect()
}

fn change_close(bar: &mut Bar, close: i64) {
    bar.close_paise = close;
    bar.high_paise = bar.open_paise.max(close);
    bar.low_paise = bar.open_paise.min(close);
}

fn plan(initial_train: usize, validation: usize, step: usize) -> Plan {
    Plan {
        initial_train,
        validation,
        step,
    }
}

fn momentum(period: usize) -> Strategy {
    Strategy::Momentum {
        period,
        threshold_bps: 0,
    }
}

fn recipe(id: &str, strategy: Strategy) -> Recipe {
    Recipe {
        id: id.into(),
        label: id.into(),
        strategy,
        config: SimulationConfig::default(),
    }
}

fn grid() -> RecipeBundle {
    // Deliberately reverse ID order to exercise ties.
    RecipeBundle {
        version: 1,
        id: "grid".into(),
        name: "Test grid".into(),
        strategies: vec![recipe("slow", momentum(2)), recipe("fast", momentum(1))],
    }
}

#[test]
fn expanding_folds_use_the_exact_observed_prefix_and_account_for_every_date() {
    let mut bars = sample((0..18).map(|i| 10_000 + (i * 13) % 31));
    // No synthetic weekend sessions: the first holdout follows an explicitly skipped date.
    for (i, b) in bars[6..].iter_mut().enumerate() {
        b.date = format!("2000-01-{:02}", i + 9);
    }
    let g = grid();
    let r = evaluate(&bars, &g, plan(6, 3, 4)).unwrap();
    assert_eq!(r.folds.len(), 3);
    assert_eq!(r.folds[0].validation.first_date, "2000-01-09");
    assert_eq!(r.folds[0].training.last_date, "2000-01-06");
    assert_eq!(r.summary.validation_bars, 9);
    let tail = r.unscored_tail.as_ref().unwrap();
    assert_eq!(
        (tail.start_index, tail.end_exclusive, tail.bars),
        (17, 18, 1)
    );
    let mut seen = std::collections::BTreeSet::new();
    for (i, fold) in r.folds.iter().enumerate() {
        let cutoff = 6 + i * 4;
        assert_eq!(fold.number, i + 1);
        assert_eq!(fold.training.bars, cutoff);
        assert_eq!(fold.training.start_index, 0);
        assert_eq!(fold.training.end_exclusive, fold.validation.start_index);
        assert_eq!(fold.validation.end_exclusive, cutoff + 3);
        assert!(fold.training.last_date < fold.validation.first_date);
        assert_eq!(
            fold.gap_before.as_ref().map(|g| g.bars),
            (i != 0).then_some(1)
        );
        if let Some(gap) = &fold.gap_before {
            assert_eq!(gap.start_index, r.folds[i - 1].validation.end_exclusive);
            assert_eq!(gap.end_exclusive, cutoff);
        }
        for score in &fold.training_ranking {
            let candidate = g
                .strategies
                .iter()
                .find(|r| r.id == score.recipe_id)
                .unwrap();
            let exact = simulate(&bars[..cutoff], candidate.strategy, &candidate.config)
                .unwrap()
                .result;
            assert_eq!(score.ending_equity_paise, exact.ending_equity_paise);
            assert_eq!(score.fills, exact.trades.len());
            assert_eq!(score.fees_paise, exact.fees_paise);
            assert_eq!(score.ending_shares, exact.ending_shares);
            assert_eq!(score.pending_side, exact.pending_side);
        }
        assert_eq!(fold.selected_id, fold.training_ranking[0].recipe_id);
        assert_eq!(
            fold.buy_and_hold.trades[0].signal_date,
            bars[cutoff - 1].date
        );
        assert_eq!(fold.buy_and_hold.trades[0].date, bars[cutoff].date);
        for (j, mark) in fold.validation_result.equity.iter().enumerate() {
            assert_eq!(mark.date, bars[cutoff + j].date);
            assert_eq!(mark.date, fold.buy_and_hold.equity[j].date);
            assert!(seen.insert(&mark.date), "no repeated holdout observation");
        }
        for t in &fold.validation_result.trades {
            assert!(
                t.signal_date < t.date
                    && t.date >= fold.validation.first_date
                    && t.date <= fold.validation.last_date
            );
        }
    }
    assert_eq!(seen.len(), r.summary.validation_bars);
    let mean = r
        .folds
        .iter()
        .map(|f| f.validation_result.return_pct)
        .sum::<f64>()
        / 3.;
    assert!((r.summary.mean_return_pct - mean).abs() < 1e-10);
}

#[test]
fn one_changed_first_holdout_close_never_changes_its_fit_or_trades_at_its_own_open() {
    let g = grid();
    let p = plan(5, 2, 2);
    let mut bars = sample([10_000; 9]);
    let before = evaluate(&bars, &g, p).unwrap();
    assert_eq!(
        before.folds[0].selected_id, "fast",
        "lexical tie, not file order"
    );
    assert!(before.folds[0].validation_result.trades.is_empty());
    // A newly bullish close has no power to buy that morning.
    change_close(&mut bars[5], 12_000);
    let mutated = evaluate(&bars, &g, p).unwrap();
    let f = &mutated.folds[0];
    assert_eq!(before.folds[0].training_ranking, f.training_ranking);
    assert_eq!(before.folds[0].selected_id, f.selected_id);
    assert_eq!(
        before.folds[0].validation_result.equity[0].cash_paise,
        f.validation_result.equity[0].cash_paise
    );
    assert_eq!(f.validation_result.equity[0].shares, 0);
    assert_eq!(f.validation_result.trades.len(), 1);
    let t = &f.validation_result.trades[0];
    assert_eq!(t.signal_date, bars[5].date);
    assert_eq!(t.date, bars[6].date);
    assert_eq!(t.side, Buy);
    assert_eq!(f.validation_result.pending_side, Some(Sell));
    assert_eq!(f.validation_result.closed_trades, 0);
    // It is legitimate for that completed close to enter the next fit.
    assert_ne!(
        before.folds[1].training_ranking,
        mutated.folds[1].training_ranking
    );
}

#[test]
fn final_training_signal_uses_only_next_open_and_rounds_both_cost_legs() {
    let mut g = grid();
    for r in &mut g.strategies {
        r.config.fee_bps = 10;
        r.config.slippage_bps = 5;
    }
    let p = plan(5, 2, 2);
    let mut bars = sample([
        10_000, 10_000, 10_000, 10_000, 11_000, 10_000, 12_000, 9_000, 10_000,
    ]);
    let original = evaluate(&bars, &g, p).unwrap();
    let f = &original.folds[0];
    let r = &f.validation_result;
    assert_eq!(r.trades.len(), 2);
    let first = &r.trades[0];
    assert_eq!(
        (&first.signal_date, &first.date),
        (&bars[4].date, &bars[5].date)
    );
    assert_eq!(
        (
            first.side,
            first.open_paise,
            first.fill_paise,
            first.shares,
            first.fee_paise
        ),
        (Buy, 10_000, 10_005, 99, 991)
    );
    let second = &r.trades[1];
    assert_eq!(
        (second.side, second.fill_paise, second.fee_paise),
        (Sell, 11_994, 1_188)
    );
    assert_eq!((r.fees_paise, r.slippage_paise), (2_179, 1_089));
    assert_eq!(
        (r.ending_equity_paise, r.ending_cash_paise, r.ending_shares),
        (1_194_732, 1_194_732, 0)
    );
    assert_eq!(r.pending_side, Some(Buy));
    assert_eq!(r.closed_trades, 1);
    assert_eq!(f.buy_and_hold.trades, std::slice::from_ref(first));
    assert_eq!(f.buy_and_hold.ending_equity_paise, 1_196_514);
    assert_eq!(f.buy_and_hold.ending_shares, 99);
    // Same open, very different close, volume and intraday range.
    change_close(&mut bars[5], 13_000);
    bars[5].volume = 500_000;
    let mutated = evaluate(&bars, &g, p).unwrap();
    let altered = &mutated.folds[0];
    assert_eq!(f.training_ranking, altered.training_ranking);
    assert_eq!(f.selected_id, altered.selected_id);
    assert_eq!(
        altered.validation_result.trades,
        std::slice::from_ref(first)
    );
    assert_eq!(altered.validation_result.pending_side, Some(Sell));
    assert_eq!(altered.validation_result.ending_shares, 99);
    assert_eq!(altered.validation_result.ending_equity_paise, 1_196_514);
    assert_eq!(altered.validation_result.closed_trades, 0);
    assert_eq!(
        mutated.summary.fills,
        mutated
            .folds
            .iter()
            .map(|f| f.validation_result.trades.len())
            .sum::<usize>()
    );
}

#[test]
fn training_positions_and_stale_signals_never_leak_into_fresh_accounts() {
    let bars = sample([
        10_000, 12_000, 12_000, 12_000, 12_000, 12_000, 12_000, 12_000, 12_000,
    ]);
    let mut g = grid();
    let p = plan(5, 2, 2);
    let r = evaluate(&bars, &g, p).unwrap();
    for f in &r.folds {
        assert!(f.training_ranking.iter().all(|s| s.ending_shares > 0));
        assert_eq!(f.selected_id, "fast");
        assert_eq!(f.validation_result.ending_cash_paise, 1_000_000);
        assert_eq!(f.validation_result.ending_shares, 0);
        assert!(f.validation_result.trades.is_empty());
        assert!(f.validation_result.pending_side.is_none());
        assert_eq!(f.buy_and_hold.trades.len(), 1);
    }
    g.strategies.reverse();
    assert_eq!(r.folds, evaluate(&bars, &g, p).unwrap().folds);
}

#[test]
fn training_costs_can_change_the_winner_before_validation() {
    let mut bars = sample([
        10_000, 10_001, 10_000, 10_001, 10_500, 10_500, 10_500, 10_500,
    ]);
    change_close(&mut bars[2], 10_001);
    let mut g = grid();
    g.strategies[0].strategy = Strategy::Momentum {
        period: 1,
        threshold_bps: 9_000,
    };
    let p = plan(4, 2, 2);
    let free = evaluate(&bars, &g, p).unwrap();
    assert_eq!(free.folds[0].selected_id, "fast");
    assert_eq!(
        free.folds[0].training_ranking[0].ending_equity_paise,
        1_000_100
    );
    for r in &mut g.strategies {
        r.config.fee_bps = 10;
    }
    let cost = evaluate(&bars, &g, p).unwrap();
    assert_eq!(cost.folds[0].selected_id, "slow");
    assert_eq!(
        cost.folds[0].training_ranking[1].ending_equity_paise,
        999_109
    );
    assert_eq!(cost.folds[0].training_ranking[1].fees_paise, 990);
}

#[test]
fn appending_future_bars_or_mutating_one_later_bar_never_changes_prior_folds() {
    let g = grid();
    let p = plan(5, 3, 3);
    let mut bars = sample((0..20).map(|i| 100 + i * 31 % 17));
    let prefix = evaluate(&bars[..11], &g, p).unwrap();
    let all = evaluate(&bars, &g, p).unwrap();
    assert_eq!(prefix.folds, all.folds[..2]);
    change_close(&mut bars[13], 10_000);
    let changed = evaluate(&bars, &g, p).unwrap();
    assert_eq!(prefix.folds, changed.folds[..2]);
    assert_eq!(
        all.folds[2].training_ranking,
        changed.folds[2].training_ranking
    );
    assert_eq!(all.folds[2].selected_id, changed.folds[2].selected_id);
}

#[test]
fn reject_overlap_incomplete_experiments_bad_dates_mixed_symbols_and_oversized_work() {
    let g = grid();
    let bars = sample([100; 12]);
    for p in [
        plan(5, 3, 2),
        plan(0, 3, 3),
        plan(3, 2, 2),
        plan(5, 0, 2),
        plan(5, 1, 0),
        plan(8, 3, 3),
        plan(5, 3, usize::MAX),
        plan(usize::MAX, 1, 1),
        plan(5, usize::MAX, usize::MAX),
    ] {
        assert!(evaluate(&bars, &g, p).is_err(), "{p:?}");
    }
    let p = plan(5, 3, 3);
    for case in 0..4 {
        let mut bad = bars.clone();
        match case {
            0 => bad[6].date = bad[5].date.clone(),
            1 => bad[10].instrument = "NSE:OTHER".into(),
            2 => bad.swap(1, 2),
            _ => bad[11].date = "2000-02-30".into(), // malformed unscored tail
        }
        assert!(evaluate(&bad, &g, p).is_err());
    }
    assert!(
        evaluate(&sample([100; 70]), &g, plan(5, 1, 1))
            .unwrap_err()
            .to_string()
            .contains("64")
    );
    let too_many = sample(std::iter::repeat_n(100, 3_000));
    let e = evaluate(&too_many, &g, plan(2_400, 10, 10)).unwrap_err();
    assert!(e.to_string().contains("simulated bar visits"), "{e}");
}

#[test]
fn candidate_grid_must_be_small_unique_same_family_and_same_execution() {
    let bars = sample([10_000; 20]);
    for case in 0..11 {
        let mut g = grid();
        let r = &mut g.strategies[0];
        match case {
            0 => g.strategies.truncate(1),
            1 => r.id = "fast".into(),
            2 => r.strategy = momentum(1),
            3 => r.strategy = Strategy::BuyAndHold,
            4 => r.config.fee_bps = 100,
            5 => r.config.slippage_bps = 100,
            6 => r.config.initial_cash_paise = 5,
            7 => r.config.allocation_bps = 5_000,
            8 => r.strategy = momentum(0),
            9 => r.strategy = momentum(513),
            _ => {
                g.strategies = (0..=MAX_CANDIDATES)
                    .map(|i| recipe(&format!("candidate-{i}"), momentum(i + 1)))
                    .collect()
            }
        }
        assert!(evaluate(&bars, &g, plan(12, 4, 4)).is_err(), "case {case}");
    }
}

#[test]
fn one_paisa_of_training_equity_breaks_an_apparent_float_tie() {
    let p = 10_000_000_000_000_000;
    assert_eq!(p as f64, (p + 1) as f64);
    let mut bars = sample([p - 1, p, p, p + 1, p + 1, p + 1, p + 1, p + 1]);
    change_close(&mut bars[2], p + 1);
    let mut g = grid();
    for r in &mut g.strategies {
        r.config.initial_cash_paise = p;
    }
    g.strategies[0].strategy = momentum(1);
    g.strategies[1].strategy = Strategy::Momentum {
        period: 1,
        threshold_bps: 9_000,
    };
    let r = evaluate(&bars, &g, plan(4, 2, 2)).unwrap();
    assert_eq!(r.folds[0].selected_id, "slow");
    assert_eq!(r.folds[0].training_ranking[0].ending_equity_paise, p + 1);
    assert_eq!(r.folds[0].training_ranking[1].ending_equity_paise, p);
}

// Vary one integer parameter in the preset for test coverage only. Runtime
// evaluation never manufactures alternatives or searches a parameter space.
fn alternate(s: Strategy) -> Option<Strategy> {
    let value = serde_json::to_value(s).unwrap();
    for (name, item) in value.as_object().unwrap() {
        let Some(n) = item.as_u64() else { continue };
        for next in [n + 1, n.saturating_sub(1)] {
            let mut candidate = value.clone();
            candidate[name] = next.into();
            if let Ok(other) = serde_json::from_value::<Strategy>(candidate)
                && other != s
                && other.minimum_bars().is_ok()
            {
                return Some(other);
            }
        }
    }
    None
}

#[test]
fn all_parameterized_presets_warm_through_training_before_holdout_execution() {
    use artha_analytics::strategies::{PriceCandle, daily_signals};
    let mut bars = sample((0..220).map(|i| 10_000 + (i * 53 % 71) * 10));
    for (i, b) in bars.iter_mut().enumerate() {
        b.high_paise += 40;
        b.low_paise -= 40;
        b.volume += (i * 7 % 13) as u64;
    }
    let candles = bars
        .iter()
        .map(|b| PriceCandle {
            date: b.date.clone(),
            open: b.open_paise,
            close: b.close_paise,
            high: b.high_paise,
            low: b.low_paise,
            volume: Some(b.volume),
        })
        .collect::<Vec<_>>();
    for s in Strategy::presets() {
        if matches!(s, Strategy::BuyAndHold | Strategy::Engulfing) {
            continue;
        }
        let other = alternate(s).unwrap_or_else(|| panic!("no valid neighbor for {}", s.name()));
        let mut g = grid();
        g.strategies = vec![recipe("preset", s), recipe("alternate", other)];
        let report = evaluate(&bars, &g, plan(160, 20, 20)).unwrap();
        for f in report.folds {
            let end = f.validation.end_exclusive;
            let signals = daily_signals(&candles[..end], f.selected_strategy).unwrap();
            // Independent signal adapter, flat at cutoff. For these inputs
            // capital can always cover at least one share.
            let mut entries = Vec::new();
            let mut flat = true;
            for i in f.validation.start_index..end {
                if let (Some(side @ Buy), true) | (Some(side @ Sell), false) =
                    (signals[i - 1], flat)
                {
                    entries.push((side, &bars[i - 1].date, &bars[i].date));
                    flat = !flat;
                }
            }
            let fills = f
                .validation_result
                .trades
                .iter()
                .map(|t| (t.side, &t.signal_date, &t.date))
                .collect::<Vec<_>>();
            assert_eq!(fills, entries, "{} fold {}", s.name(), f.number);
        }
    }
}
