//! Independent synthetic basket histories. No providers or financial accounts.
use artha_analytics::{
    Side::{Buy, Sell},
    basket::{
        BasketBenchmark, BasketConfig, BasketResult,
        BasketStrategy::{self, EqualWeight, Momentum},
        MAX_ASSETS, MAX_OBSERVATIONS, Shortfall, simulate_basket,
    },
    strategies::SimulationConfig,
};
use artha_domain::Bar;

fn series(key: &str, prices: impl IntoIterator<Item = i64>) -> Vec<Bar> {
    prices
        .into_iter()
        .enumerate()
        .map(|(i, p)| Bar {
            instrument: format!("NSE:{key}"),
            date: format!("2025-{:02}-{:02}", i / 28 + 1, i % 28 + 1),
            open_paise: p,
            high_paise: p,
            low_paise: p,
            close_paise: p,
            volume: 1000,
        })
        .collect()
}

fn open(bar: &mut Bar, p: i64) {
    bar.open_paise = p;
    bar.low_paise = bar.close_paise.min(p);
    bar.high_paise = bar.close_paise.max(p);
}

fn config(cash: i64, every: usize) -> BasketConfig {
    BasketConfig {
        execution: SimulationConfig {
            initial_cash_paise: cash,
            ..Default::default()
        },
        rebalance_every: every,
    }
}

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-9, "{a} != {b}");
}

fn sample() -> Vec<Vec<Bar>> {
    vec![
        series("A", [100, 120, 100, 110, 90, 105]),
        series("B", [100, 110, 150, 120, 140, 130]),
        series("C", [100, 90, 80, 130, 130, 150]),
    ]
}

#[test]
fn ranking_uses_same_cutoff_and_sells_before_buying_on_the_next_open() {
    let rows = sample();
    let report = simulate_basket(
        &rows,
        Momentum {
            lookback: 1,
            top: 1,
        },
        &config(1200, 2),
    )
    .unwrap();
    assert_eq!(report.universe, ["NSE:A", "NSE:B", "NSE:C"]);
    assert_eq!(report.first_signal_date, rows[0][1].date);
    assert_eq!(report.first_execution_date, rows[0][2].date);
    assert_eq!(report.benchmark, BasketBenchmark::EqualWeightBuyAndHold);
    let r = &report.result;
    assert_eq!(r.decisions.len(), 3);
    let d = &r.decisions[0];
    assert_eq!(d.lookback_start.as_ref().unwrap(), &rows[0][0].date);
    assert_eq!(d.signal_date, rows[0][1].date);
    assert_eq!(d.ranking[0].instrument, "NSE:A");
    assert!(d.ranking[0].selected);
    assert!(!d.ranking[1].selected);
    close(d.ranking[0].return_pct.unwrap(), 20.0);
    assert_eq!(d.execution.as_ref().unwrap().date, rows[0][2].date);
    assert_eq!(r.decisions[1].ranking[0].instrument, "NSE:C");
    assert_eq!(r.decisions[1].ranking[0].start_close_paise, Some(80));
    close(r.decisions[1].ranking[0].return_pct.unwrap(), 62.5);
    assert_eq!(r.decisions[2].ranking[0].instrument, "NSE:A");
    assert!(r.decisions[2].execution.is_none());
    let actual = r
        .trades
        .iter()
        .map(|t| {
            (
                t.instrument.as_str(),
                t.trade.side,
                t.trade.shares,
                t.trade.fill_paise,
            )
        })
        .collect::<Vec<_>>();
    assert_eq!(
        actual,
        [
            ("NSE:A", Buy, 12, 100),
            ("NSE:A", Sell, 12, 90),
            ("NSE:C", Buy, 8, 130)
        ]
    );
    assert_eq!(
        (r.ending_cash_paise, r.ending_equity_paise, r.turnover_paise),
        (40, 1240, 3320)
    );
    assert_eq!(r.ending_positions.len(), 1);
    assert_eq!(r.ending_positions[0].instrument, "NSE:C");
    assert_eq!(r.ending_positions[0].market_value_paise, 1200);
    close(r.max_drawdown_pct, 100.0 * 240.0 / 1320.0);
    close(r.exposure_pct, 100.0 * 4.0 / 6.0);
    // Same first eligible open: 4 A, 2 B, 5 C and 100 cash held to the end.
    let b = &report.buy_and_hold;
    assert_eq!(b.decisions.len(), 1);
    assert_eq!(b.trades.len(), 3);
    assert!(
        b.trades
            .iter()
            .all(|t| t.trade.date == report.first_execution_date)
    );
    assert_eq!((b.ending_equity_paise, b.ending_cash_paise), (1530, 100));
    close(report.excess_return_pp, -100.0 * 290.0 / 1200.0);
}

#[test]
fn scheduled_equal_weight_trims_only_drift_and_never_churns_a_flat_book() {
    let input = vec![series("A", [100, 100, 200, 200]), series("B", [100; 4])];
    let report = simulate_basket(&input, EqualWeight, &config(1000, 1)).unwrap();
    let r = &report.result;
    let fills = r
        .trades
        .iter()
        .map(|t| (t.instrument.as_str(), t.trade.side, t.trade.shares))
        .collect::<Vec<_>>();
    assert_eq!(
        fills,
        [
            ("NSE:A", Buy, 5),
            ("NSE:B", Buy, 5),
            ("NSE:A", Sell, 2),
            ("NSE:B", Buy, 2)
        ]
    );
    // At the second opening, NAV is 1500 and equal targets 750. The two
    // original legs are netted down to 3 A / 7 B without a full round trip.
    let second = r.decisions[1].execution.as_ref().unwrap();
    assert_eq!(
        (second.opening_equity_paise, second.target_per_asset_paise),
        (1500, 750)
    );
    assert_eq!((r.ending_cash_paise, r.ending_equity_paise), (200, 1500));
    assert_eq!(r.turnover_paise, 1600);
    assert_eq!(report.buy_and_hold.turnover_paise, 1000);
    close(report.excess_return_pp, 0.0);
    assert!(r.decisions[3].execution.is_none());
    let once = simulate_basket(&input, EqualWeight, &config(1000, 10)).unwrap();
    assert_eq!(once.result, once.buy_and_hold);
}

#[test]
fn entry_sizing_includes_slippage_and_fees_and_never_reassigns_dust() {
    let input = vec![series("A", [100, 100]), series("B", [200, 200])];
    let mut cfg = config(2000, 10);
    cfg.execution.fee_bps = 100;
    cfg.execution.slippage_bps = 100;
    cfg.execution.allocation_bps = 5000;
    let report = simulate_basket(&input, EqualWeight, &cfg).unwrap();
    let r = &report.result;
    // Each per-name budget is 500, yielding 4 x 101 + 5 and 2 x 202 + 5.
    assert_eq!((r.ending_cash_paise, r.ending_equity_paise), (1182, 1982));
    assert_eq!(
        (r.fees_paise, r.slippage_paise, r.turnover_paise),
        (10, 8, 808)
    );
    let t = &r.decisions[0].execution.as_ref().unwrap().targets;
    assert_eq!((t[0].target_shares, t[0].actual_shares), (5, 4));
    assert_eq!(t[0].shortfall, Some(Shortfall::InsufficientCashAfterCosts));
    assert_eq!(t[1].shortfall, None);
    assert_eq!(r.skipped_entries, 0);
    let report = simulate_basket(&input, EqualWeight, &config(300, 1)).unwrap();
    let r = &report.result;
    assert_eq!(r.skipped_entries, 1);
    assert_eq!(r.ending_positions.len(), 1);
    assert_eq!(r.ending_positions[0].shares, 1);
    assert_eq!(r.ending_cash_paise, 200);
    assert_eq!(
        r.decisions[0].execution.as_ref().unwrap().targets[1].shortfall,
        Some(Shortfall::TargetBelowOneShare)
    );
}

#[test]
fn selling_costs_scale_all_budgets_proportionally_not_by_input_order() {
    let mut rows = vec![
        series("A", [100, 200, 100, 100]),
        series("B", [100, 180, 100, 100]),
        series("C", [100, 100, 200, 100]),
        series("D", [100, 90, 190, 100]),
    ];
    for row in &mut rows {
        open(&mut row[2], 100);
    }
    let mut cfg = config(1000, 1);
    cfg.execution.fee_bps = 100;
    let rule = Momentum {
        lookback: 1,
        top: 2,
    };
    let report = simulate_basket(&rows, rule, &cfg).unwrap();
    let result = &report.result;
    let second = result.decisions[1].execution.as_ref().unwrap();
    // Initial fees 8, then two sales each net 396. 984 available for
    // two deficits of 496, reduced equally rather than 496 + 488.
    assert_eq!(
        (second.opening_equity_paise, second.target_per_asset_paise),
        (992, 496)
    );
    assert_eq!(
        second
            .targets
            .iter()
            .map(|t| t.buy_budget_paise)
            .collect::<Vec<_>>(),
        [492, 492]
    );
    assert_eq!(result.ending_cash_paise, 176);
    assert_eq!(result.ending_equity_paise, 976);
    assert_eq!(result.fees_paise, 24);
    rows.reverse();
    assert_eq!(simulate_basket(&rows, rule, &cfg).unwrap(), report);
}

#[test]
fn exact_ratio_ranking_handles_ties_negative_returns_and_large_prices() {
    let cfg = config(1000, 1);
    let rule = Momentum {
        lookback: 1,
        top: 1,
    };
    let rows = vec![
        series("Z", [200, 180, 170]),
        series("A", [100, 90, 88]),
        series("B", [100, 80, 83]),
    ];
    let r = simulate_basket(&rows, rule, &cfg).unwrap().result;
    assert_eq!(r.trades[0].instrument, "NSE:A");
    close(r.decisions[0].ranking[0].return_pct.unwrap(), -10.0);
    let p = i64::MAX;
    let large = vec![series("A", [p - 1, p, p]), series("B", [p - 2, p - 1, p])];
    let r = simulate_basket(&large, rule, &cfg).unwrap().result;
    let order = &r.decisions[0].ranking;
    // Both displayed percentages round to the same float. The exact
    // cross-product differs by one and favors B, not lexical A.
    assert_eq!(order[0].return_pct, order[1].return_pct);
    assert_eq!(order[0].instrument, "NSE:B");
    assert!(r.trades.is_empty());
    assert_eq!(r.skipped_entries, 1);
}

#[test]
fn different_calendars_or_missing_histories_fail_closed_and_shared_gaps_are_not_filled() {
    let cfg = config(1000, 2);
    for missing in [0, 1, 2] {
        for index in [0, 2, 5] {
            let mut data = sample();
            let removed = data[missing].remove(index);
            let err = simulate_basket(&data, EqualWeight, &cfg)
                .unwrap_err()
                .to_string();
            assert!(
                err.contains(&removed.instrument) && err.contains(&removed.date),
                "{err}"
            );
        }
    }
    let mut data = sample();
    for history in &mut data {
        history.remove(2);
    }
    let report = simulate_basket(
        &data,
        Momentum {
            lookback: 1,
            top: 1,
        },
        &cfg,
    )
    .unwrap();
    assert_eq!(report.first_signal_date, "2025-01-02");
    assert_eq!(report.first_execution_date, "2025-01-04");
    assert_eq!(report.result.equity.len(), 5);
    for i in 0..7 {
        let mut data = sample();
        match i {
            0 => data[1].reverse(),
            1 => data[1][3].date = data[1][2].date.clone(),
            2 => data[1][3].instrument = "NSE:MIXED".to_string(),
            3 => data[1][3].low_paise = 0,
            4 => data[1].clear(),
            5 => data[1] = data[0].clone(),
            _ => data[1][3].instrument = "nse:b".into(),
        }
        assert!(simulate_basket(&data, EqualWeight, &cfg).is_err());
    }
}

#[test]
fn future_close_high_low_volume_or_appending_rows_cannot_change_existing_fills() {
    let rows = sample();
    let rule = Momentum {
        lookback: 1,
        top: 1,
    };
    let cfg = config(1200, 2);
    let all = simulate_basket(&rows, rule, &cfg).unwrap();
    let mut changed = rows.clone();
    for row in &mut changed {
        row[2].close_paise = 1;
        row[2].high_paise = 10_000;
        row[2].low_paise = 1;
        row[2].volume = 0;
    }
    let other = simulate_basket(&changed, rule, &cfg).unwrap();
    assert_eq!(all.result.trades[0], other.result.trades[0]);
    assert_eq!(all.result.decisions[0], other.result.decisions[0]);
    assert_eq!(all.buy_and_hold.trades, other.buy_and_hold.trades);
    for len in 3..6 {
        let cut = rows.iter().map(|s| s[..len].to_vec()).collect::<Vec<_>>();
        let part = simulate_basket(&cut, rule, &cfg).unwrap();
        assert_eq!(part.result.equity, all.result.equity[..len]);
        assert_eq!(part.buy_and_hold.equity, all.buy_and_hold.equity[..len]);
        let count = all
            .result
            .trades
            .iter()
            .take_while(|t| t.trade.date <= part.last_date)
            .count();
        assert_eq!(part.result.trades, all.result.trades[..count]);
        for (i, d) in part.result.decisions.iter().enumerate() {
            assert_eq!(d.ranking, all.result.decisions[i].ranking);
            if d.signal_date == part.last_date {
                assert!(d.execution.is_none());
            }
        }
    }
}

#[test]
fn universe_bounds_and_checked_arithmetic_cannot_be_bypassed() {
    let cfg = config(1000, 2);
    for n in [0, 1, MAX_ASSETS + 1] {
        assert!(EqualWeight.minimum_bars(n).is_err());
    }
    for rule in [
        Momentum {
            lookback: 0,
            top: 1,
        },
        Momentum {
            lookback: usize::MAX,
            top: 1,
        },
        Momentum {
            lookback: 1,
            top: 0,
        },
        Momentum {
            lookback: 1,
            top: 3,
        },
        Momentum {
            lookback: 5,
            top: 1,
        },
    ] {
        assert!(simulate_basket(&sample(), rule, &cfg).is_err());
    }
    for n in [0, usize::MAX] {
        assert!(simulate_basket(&sample(), EqualWeight, &config(1000, n)).is_err());
    }
    assert!(simulate_basket(&sample(), EqualWeight, &config(0, 20)).is_err());
    let too_many = vec![
        vec![sample()[0][0].clone(); MAX_OBSERVATIONS],
        series("B", [1, 1]),
    ];
    assert!(
        simulate_basket(&too_many, EqualWeight, &cfg)
            .unwrap_err()
            .to_string()
            .contains("observations")
    );
    let overflow = vec![series("A", [1, 1, i64::MAX]), series("B", [1, 1, 1])];
    assert!(simulate_basket(&overflow, EqualWeight, &cfg).is_err());
    let flip = vec![series("A", [1, 2, 1, 1]), series("B", [1, 1, 1, 1])];
    let error = simulate_basket(
        &flip,
        Momentum {
            lookback: 1,
            top: 1,
        },
        &config(i64::MAX, 1),
    )
    .unwrap_err();
    assert!(error.to_string().contains("turnover"));
}

fn reconcile(data: &[Vec<Bar>], r: &BasketResult, cfg: &BasketConfig) {
    let mut cash = cfg.execution.initial_cash_paise;
    let mut qty = vec![0_i64; data.len()];
    let mut fees = 0;
    let mut turnover = 0;
    let mut slippage = 0;
    for (i, point) in r.equity.iter().enumerate() {
        let mut bought = false;
        for fill in r.trades.iter().filter(|t| t.trade.date == point.date) {
            let j = data
                .iter()
                .position(|s| s[0].instrument == fill.instrument)
                .unwrap();
            let t = &fill.trade;
            assert!(i > 0);
            assert_eq!(t.signal_date, data[j][i - 1].date);
            assert_eq!(t.open_paise, data[j][i].open_paise);
            let q = i64::try_from(t.shares).unwrap();
            assert!(q > 0);
            let gross = t.fill_paise * q;
            let expected_fee = (gross * i64::from(cfg.execution.fee_bps) + 9_999) / 10_000;
            assert_eq!(t.fee_paise, expected_fee);
            match t.side {
                Buy => {
                    bought = true;
                    qty[j] += q;
                    cash -= gross;
                    assert!(t.fill_paise >= t.open_paise);
                }
                Sell => {
                    assert!(!bought);
                    qty[j] -= q;
                    cash += gross;
                    assert!(t.fill_paise <= t.open_paise);
                }
            }
            fees += expected_fee;
            slippage += (t.fill_paise - t.open_paise).abs() * q;
            turnover += gross;
            cash -= expected_fee;
            assert!(cash >= 0 && qty[j] >= 0);
        }
        let market = data
            .iter()
            .zip(&qty)
            .map(|(s, q)| s[i].close_paise * q)
            .sum::<i64>();
        assert_eq!(point.cash_paise, cash);
        assert_eq!(point.equity_paise, cash + market);
        assert_eq!(point.open_positions, qty.iter().filter(|&&q| q > 0).count());
    }
    assert_eq!(
        (r.turnover_paise, r.fees_paise, r.slippage_paise),
        (turnover, fees, slippage)
    );
    assert_eq!(r.ending_equity_paise, r.equity.last().unwrap().equity_paise);
}

#[test]
fn multi_name_ledger_reconciles_every_exact_paisa_for_both_books() {
    let data = (0..6)
        .map(|j| {
            let mut row = series(
                &format!("ASSET{j}"),
                (0..120).map(|i| 100 + (i * i + 17 * i + 31 * i * j + 13 * j) % 193),
            );
            for (i, bar) in row.iter_mut().enumerate() {
                open(bar, 150 + (i as i64 * 7 + 3 * j) % 120);
            }
            row
        })
        .collect::<Vec<_>>();
    for strategy in [
        BasketStrategy::EqualWeight,
        Momentum {
            lookback: 7,
            top: 3,
        },
    ] {
        for every in [1, 5, 20] {
            let cfg = BasketConfig {
                execution: SimulationConfig {
                    initial_cash_paise: 123_456,
                    allocation_bps: 7700,
                    fee_bps: 17,
                    slippage_bps: 23,
                },
                rebalance_every: every,
            };
            let report = simulate_basket(&data, strategy, &cfg).unwrap();
            assert!(report.result.trades.len() > 10);
            reconcile(&data, &report.result, &cfg);
            reconcile(&data, &report.buy_and_hold, &cfg);
        }
    }
}
