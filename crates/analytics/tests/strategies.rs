//! All numbers below are synthetic. No providers or user workspaces.
use artha_analytics::{
    BacktestConfig,
    Side::{self, Buy, Sell},
    backtest, indicators,
    strategies::{
        MAX_PERIOD, PriceCandle, SimulationConfig,
        Strategy::{self, *},
        daily_signals, simulate,
    },
};
use artha_domain::Bar;

fn sample(prices: impl IntoIterator<Item = i64>) -> Vec<Bar> {
    prices
        .into_iter()
        .enumerate()
        .map(|(i, p)| Bar {
            instrument: "NSE:FIXTURE".into(),
            date: format!("2025-{:02}-{:02}", i / 28 + 1, i % 28 + 1),
            open_paise: p,
            high_paise: p,
            low_paise: p,
            close_paise: p,
            volume: 100,
        })
        .collect()
}

fn candles(bars: &[Bar]) -> Vec<PriceCandle> {
    bars.iter()
        .map(|b| PriceCandle {
            date: b.date.clone(),
            open: b.open_paise,
            high: b.high_paise,
            low: b.low_paise,
            close: b.close_paise,
            volume: Some(b.volume),
        })
        .collect()
}

fn open(bar: &mut Bar, price: i64) {
    bar.open_paise = price;
    bar.low_paise = price.min(bar.close_paise);
    bar.high_paise = price.max(bar.close_paise);
}

fn near(left: f64, right: f64) {
    assert!((left - right).abs() < 1e-9, "{left} != {right}");
}

fn signals(strategy: Strategy, prices: &[i64]) -> Vec<Option<Side>> {
    daily_signals(&candles(&sample(prices.iter().copied())), strategy).unwrap()
}

#[test]
fn each_rule_has_explicit_entry_and_exit_observations() {
    let b = Some(Buy);
    let s = Some(Sell);
    let n = None;
    assert_eq!(signals(BuyAndHold, &[100, 110, 120]), [b, n, n]);
    for rule in [SmaCross { fast: 1, slow: 2 }, EmaCross { fast: 1, slow: 2 }] {
        assert_eq!(
            signals(rule, &[100, 90, 110, 130, 100, 80]),
            [n, n, b, n, s, n]
        );
        assert_eq!(signals(rule, &[100, 100, 101, 102]), [n, n, b, n]);
        // Already above at the first pair: not a crossover.
        assert_eq!(signals(rule, &[1, 2, 3, 4]), [n, n, n, n]);
    }
    assert_eq!(
        signals(Donchian { entry: 2, exit: 1 }, &[100, 110, 120, 119, 120]),
        [n, n, b, s, n]
    );
    // Two losses seed at 0, then Wilder up=15 and down=5 => RSI=75.
    assert_eq!(
        signals(
            Rsi {
                period: 2,
                oversold: 25,
                overbought: 75
            },
            &[100, 90, 80, 110, 90]
        ),
        [n, n, b, s, n]
    );
    // Mean=90, population sigma=sqrt(200). 70 is below a 1-sigma lower band.
    assert_eq!(
        signals(
            Bollinger {
                period: 3,
                width_bps: 10_000
            },
            &[100, 100, 70, 100, 90]
        ),
        [n, n, b, s, s]
    );
    // MACD at observations 2 and 3 is 0 and 20/3; EMA signal seeds at 10/3.
    assert_eq!(
        signals(
            Macd {
                fast: 1,
                slow: 2,
                signal: 2
            },
            &[100, 100, 120, 110, 100]
        ),
        [n, n, b, s, s]
    );
    assert_eq!(
        signals(
            Momentum {
                period: 1,
                threshold_bps: 1_000
            },
            &[100, 110, 122, 110, 90, 100]
        ),
        [n, n, b, n, s, b]
    );
    // ATR(2) seeds at zero, then 5. Upper was 100, lower trails at 105.
    assert_eq!(
        signals(
            Supertrend {
                period: 2,
                multiplier_bps: 10_000
            },
            &[100, 100, 110, 108, 90, 100]
        ),
        [n, n, b, b, s, s]
    );
    assert_eq!(
        signals(
            Stochastic {
                period: 2,
                oversold: 20,
                overbought: 80
            },
            &[100, 90, 100, 100]
        ),
        [n, b, s, n]
    );
    // EMA and ATR seeds: 110 and 10; 130 > 110 + 0.5*10.
    assert_eq!(
        signals(
            Keltner {
                period: 3,
                multiplier_bps: 5_000
            },
            &[100, 100, 130, 90, 100]
        ),
        [n, n, b, s, n]
    );
    let mut series = candles(&sample([100, 100, 120, 102, 130]));
    series[2].volume = Some(150);
    let rule = VolumeBreakout {
        period: 2,
        volume_bps: 15_000,
    };
    assert_eq!(daily_signals(&series, rule).unwrap(), [n, n, b, s, n]);
    series[2].volume = Some(149);
    assert_eq!(daily_signals(&series, rule).unwrap()[2], n);
}

#[test]
fn breakout_uses_prior_ranges_and_atr_includes_gaps() {
    let mut bars = candles(&sample([100, 100, 120, 90, 80]));
    let rule = Donchian { entry: 2, exit: 1 };
    assert_eq!(daily_signals(&bars, rule).unwrap()[2], Some(Buy));
    bars[1].high = 120;
    assert_eq!(daily_signals(&bars, rule).unwrap()[2], None);
    bars[1].high = 119;
    bars[2].high = 1000;
    bars[2].low = 85;
    let adjusted = daily_signals(&bars, rule).unwrap();
    assert_eq!(adjusted[2], Some(Buy));
    assert_eq!(adjusted[3], None);
    // Gap of 30 with zero intrabar ranges contributes 10 to ATR(3).
    // An implementation ignoring gaps would buy here.
    assert_eq!(
        signals(
            Keltner {
                period: 3,
                multiplier_bps: 20_000
            },
            &[100, 100, 130, 130]
        )[2],
        None
    );
}

#[test]
fn rsi_and_macd_match_existing_indicator_reference() {
    let bars = sample((0..150).map(|i| 1000 + (i * i + 7 * i) % 113));
    let data = candles(&bars);
    let rsi = daily_signals(
        &data,
        Rsi {
            period: 14,
            oversold: 45,
            overbought: 55,
        },
    )
    .unwrap();
    let macd = daily_signals(
        &data,
        Macd {
            fast: 12,
            slow: 26,
            signal: 9,
        },
    )
    .unwrap();
    for (i, row) in indicators(&bars).unwrap().iter().enumerate() {
        let expected_rsi = match row.rsi_14 {
            Some(x) if x <= 45.0 => Some(Buy),
            Some(x) if x >= 55.0 => Some(Sell),
            _ => None,
        };
        assert_eq!(rsi[i], expected_rsi);
        let expected_macd = match row.macd_paise.zip(row.signal_paise) {
            Some((line, signal)) if line > 0.0 && line > signal => Some(Buy),
            Some((line, signal)) if line <= 0.0 || line < signal => Some(Sell),
            _ => None,
        };
        assert_eq!(macd[i], expected_macd);
    }
}

#[test]
fn next_observed_open_sizing_costs_marks_and_benchmark_are_reconcilable() {
    let mut bars = sample([100, 110, 130, 90, 130]);
    open(&mut bars[2], 120);
    open(&mut bars[4], 95);
    bars[2].date = "2025-01-15".into();
    bars[3].date = "2025-02-10".into();
    bars[4].date = "2025-03-04".into();
    let config = SimulationConfig {
        initial_cash_paise: 1000,
        allocation_bps: 5_000,
        fee_bps: 100,
        slippage_bps: 100,
    };
    let strategy = Momentum {
        period: 1,
        threshold_bps: 0,
    };
    let report = simulate(&bars, strategy, &config).unwrap();
    let r = &report.result;
    assert_eq!(r.trades.len(), 2);
    assert_eq!(
        (r.trades[0].signal_date.as_str(), r.trades[0].date.as_str()),
        ("2025-01-02", "2025-01-15")
    );
    assert_eq!(
        (
            r.trades[0].fill_paise,
            r.trades[0].shares,
            r.trades[0].fee_paise
        ),
        (122, 4, 5)
    );
    assert_eq!(
        (
            r.trades[1].fill_paise,
            r.trades[1].shares,
            r.trades[1].fee_paise
        ),
        (94, 4, 4)
    );
    assert_eq!(
        (r.turnover_paise, r.fees_paise, r.slippage_paise),
        (864, 9, 12)
    );
    assert_eq!(
        (r.ending_cash_paise, r.ending_shares, r.ending_equity_paise),
        (879, 0, 879)
    );
    assert_eq!(
        (r.closed_trades, r.winning_trades, r.pending_side),
        (1, 0, Some(Buy))
    );
    near(r.exposure_pct, 40.0);
    near(r.return_pct, -12.1);
    near(r.max_drawdown_pct, 100.0 * 160.0 / 1027.0);
    assert_eq!(report.buy_and_hold.trades[0].date, bars[1].date);
    assert_eq!(report.buy_and_hold.ending_equity_paise, 1067);
    near(report.excess_return_pp, -18.8);
    assert_eq!(
        simulate(&bars, BuyAndHold, &config).unwrap().result,
        report.buy_and_hold
    );
    let cut = simulate(&bars[..4], strategy, &config).unwrap().result;
    assert_eq!(cut.pending_side, Some(Sell));
    assert_eq!(
        (
            cut.ending_shares,
            cut.ending_cash_paise,
            cut.ending_equity_paise
        ),
        (4, 507, 867)
    );
    assert_eq!(cut.trades.len(), 1);
    assert_eq!(cut.closed_trades, 0);
    // Same open, vastly different future range and volume. Entry is identical.
    bars[2].volume = 0;
    bars[2].close_paise = 2;
    bars[2].low_paise = 1;
    bars[2].high_paise = 20_000;
    assert_eq!(
        simulate(&bars, strategy, &config).unwrap().result.trades[0],
        r.trades[0]
    );
}

#[test]
fn zero_sized_entries_do_not_borrow_and_wins_are_net_of_both_fees() {
    let mut bars = sample([99, 100, 80, 120]);
    open(&mut bars[2], 100);
    let rule = Momentum {
        period: 1,
        threshold_bps: 0,
    };
    let mut cfg = SimulationConfig {
        initial_cash_paise: 100,
        fee_bps: 1,
        ..Default::default()
    };
    let skipped = simulate(&bars, rule, &cfg).unwrap().result;
    assert_eq!(skipped.skipped_entries, 1);
    assert!(skipped.trades.is_empty());
    assert_eq!(skipped.ending_equity_paise, 100);
    cfg.initial_cash_paise = 101;
    let win = simulate(&bars, rule, &cfg).unwrap().result;
    assert_eq!(
        (win.closed_trades, win.winning_trades, win.ending_cash_paise),
        (1, 1, 119)
    );
    open(&mut bars[3], 102);
    let flat = simulate(&bars, rule, &cfg).unwrap().result;
    assert_eq!(
        (
            flat.closed_trades,
            flat.winning_trades,
            flat.ending_cash_paise
        ),
        (1, 0, 101)
    );
}

#[test]
fn legacy_sma_replays_exactly_the_same_fills_and_equity() {
    let bars = sample((0..150).map(|i| 200 + ((i * i + 7 * i) % 113)));
    let old = BacktestConfig {
        fast: 3,
        slow: 10,
        fee_bps: 17,
        slippage_bps: 11,
        ..Default::default()
    };
    let cfg = SimulationConfig {
        fee_bps: old.fee_bps,
        slippage_bps: old.slippage_bps,
        ..Default::default()
    };
    let legacy = backtest(&bars, &old).unwrap();
    let new = simulate(
        &bars,
        SmaCross {
            fast: old.fast,
            slow: old.slow,
        },
        &cfg,
    )
    .unwrap()
    .result;
    assert!(new.trades.len() > 4);
    assert_eq!(new.trades, legacy.trades);
    assert_eq!(new.equity, legacy.equity);
    assert_eq!(new.pending_side, legacy.pending_side);
    assert_eq!(new.skipped_entries, legacy.skipped_entries);
    near(new.return_pct, legacy.return_pct);
    near(new.max_drawdown_pct, legacy.max_drawdown_pct);
}

#[test]
fn every_rule_is_prefix_invariant_and_matches_its_neutral_signal_adapter() {
    let mut bars = sample((0..100).map(|i| 200 + ((i * i + 7 * i) % 113)));
    for (i, bar) in bars.iter_mut().enumerate() {
        bar.high_paise += (i % 17) as i64;
        bar.low_paise -= (i % 13) as i64;
        bar.volume = (i * i % 43) as u64;
    }
    let data = candles(&bars);
    let config = SimulationConfig {
        initial_cash_paise: 100_000,
        fee_bps: 18,
        slippage_bps: 25,
        allocation_bps: 6500,
    };
    for strategy in Strategy::presets() {
        let min = strategy.minimum_bars().unwrap();
        assert!(simulate(&bars[..min - 1], strategy, &config).is_err());
        assert!(daily_signals(&data[..min - 1], strategy).is_err());
        let all = simulate(&bars, strategy, &config).unwrap();
        let signals = daily_signals(&data, strategy).unwrap();
        assert!(
            signals[..min - 2].iter().all(Option::is_none),
            "early {}",
            strategy.name()
        );
        let mut long = false;
        let mut expected = vec![];
        for (i, &side) in signals.iter().enumerate().take(bars.len() - 1) {
            if matches!((side, long), (Some(Buy), false) | (Some(Sell), true)) {
                expected.push((side.unwrap(), &bars[i + 1].date));
                long = !long;
            }
        }
        let actual: Vec<_> = all
            .result
            .trades
            .iter()
            .map(|t| (t.side, &t.date))
            .collect();
        assert_eq!(actual, expected, "{}", strategy.name());
        for len in (min..bars.len()).step_by(5) {
            let part = simulate(&bars[..len], strategy, &config).unwrap();
            assert_eq!(part.result.equity, all.result.equity[..len]);
            assert_eq!(part.buy_and_hold.equity, all.buy_and_hold.equity[..len]);
            let count = all
                .result
                .trades
                .iter()
                .take_while(|t| t.date <= bars[len - 1].date)
                .count();
            assert_eq!(part.result.trades, all.result.trades[..count]);
            assert_eq!(
                daily_signals(&data[..len], strategy).unwrap(),
                signals[..len]
            );
        }
    }
}

#[test]
fn flat_or_missing_data_is_never_an_imaginary_breakout() {
    let mut bars = sample([100; 100]);
    for b in &mut bars {
        b.volume = 0;
    }
    let mut data = candles(&bars);
    data[5].volume = None;
    for rule in Strategy::presets() {
        let result = simulate(&bars, rule, &Default::default()).unwrap().result;
        if rule != BuyAndHold {
            assert!(result.trades.is_empty(), "{}", rule.name());
        }
        assert_eq!(daily_signals(&data, rule).is_err(), rule.requires_volume());
    }
    let mut series = candles(&sample([100, 100, 120, 130]));
    series[0].volume = Some(0);
    series[1].volume = Some(0);
    let rule = VolumeBreakout {
        period: 2,
        volume_bps: 10_000,
    };
    assert_eq!(daily_signals(&series, rule).unwrap()[2], None);
}

#[test]
fn reject_bad_parameters_before_window_arithmetic_or_allocation() {
    for bad in [
        SmaCross { fast: 0, slow: 2 },
        EmaCross {
            fast: 1,
            slow: usize::MAX,
        },
        Donchian { entry: 5, exit: 6 },
        Rsi {
            period: 2,
            oversold: 80,
            overbought: 30,
        },
        Stochastic {
            period: 2,
            oversold: 80,
            overbought: 110,
        },
        Bollinger {
            period: 5,
            width_bps: 20_000,
        },
        Macd {
            fast: 2,
            slow: 3,
            signal: usize::MAX,
        },
        Macd {
            fast: 2,
            slow: 3,
            signal: 1,
        },
        Momentum {
            period: 1,
            threshold_bps: 10_000,
        },
        Supertrend {
            period: 0,
            multiplier_bps: 10_000,
        },
        Keltner {
            period: 2,
            multiplier_bps: 0,
        },
        VolumeBreakout {
            period: MAX_PERIOD + 1,
            volume_bps: 10_000,
        },
        VolumeBreakout {
            period: 3,
            volume_bps: u32::MAX,
        },
    ] {
        assert!(bad.minimum_bars().is_err());
        assert!(simulate(&[], bad, &Default::default()).is_err());
    }
    for bad in [
        SimulationConfig {
            initial_cash_paise: 0,
            ..Default::default()
        },
        SimulationConfig {
            allocation_bps: 0,
            ..Default::default()
        },
        SimulationConfig {
            allocation_bps: 10_001,
            ..Default::default()
        },
        SimulationConfig {
            fee_bps: 10_000,
            ..Default::default()
        },
        SimulationConfig {
            slippage_bps: 10_000,
            ..Default::default()
        },
    ] {
        assert!(bad.validate().is_err());
        assert!(simulate(&sample([1, 2]), BuyAndHold, &bad).is_err());
    }
}

#[test]
fn canonical_bars_and_checked_money_fail_closed() {
    let cfg = SimulationConfig::default();
    for (index, mut bars) in (0..7).map(|idx| (idx, sample([1, 2, 3]))) {
        match index {
            0 => bars[1].instrument = "BSE:900001".into(),
            1 => bars[1].instrument = "nse:fixture".into(),
            2 => bars[1].date = "2025-01-01".into(),
            3 => bars.reverse(),
            4 => bars[1].low_paise = 0,
            5 => bars[1].open_paise = 3,
            _ => bars[1].date = "2025-02-30".into(),
        }
        assert!(simulate(&bars, BuyAndHold, &cfg).is_err());
        if index >= 2 {
            assert!(daily_signals(&candles(&bars), BuyAndHold).is_err());
        }
    }
    let overflow = sample([1, 1, i64::MAX]);
    assert!(simulate(&overflow, BuyAndHold, &cfg).is_err());
    let max = SimulationConfig {
        initial_cash_paise: i64::MAX,
        ..Default::default()
    };
    let error = simulate(
        &sample([1, 2, 1, 1]),
        Momentum {
            period: 1,
            threshold_bps: 0,
        },
        &max,
    )
    .unwrap_err();
    assert!(error.to_string().contains("turnover"));
    let slip = SimulationConfig {
        slippage_bps: 1,
        ..Default::default()
    };
    assert!(simulate(&sample([1, i64::MAX]), BuyAndHold, &slip).is_err());
    assert!(
        simulate(
            &sample([1, 2, 1, 1]),
            Momentum {
                period: 1,
                threshold_bps: 0
            },
            &slip
        )
        .is_err()
    );
}

#[test]
fn large_exact_prices_do_not_erase_incremental_moves() {
    let low = candles(&sample((0..100).map(|i| 100 + (i * i + 7 * i) % 113)));
    let mut high = low.clone();
    let offset = i64::MAX - 300;
    for b in &mut high {
        b.open += offset;
        b.close += offset;
        b.high += offset;
        b.low += offset;
        b.volume = Some(u64::MAX);
    }
    for rule in Strategy::presets() {
        // Price-weighted flow, gap and percentage-change rules need
        // multiplicative scaling rather than an additive translation.
        if matches!(
            rule,
            Mfi { .. }
                | ConnorsRsi { .. }
                | Coppock { .. }
                | GapReversal { .. }
                | UlcerTrend { .. }
        ) {
            let mut scaled = low.clone();
            for b in &mut scaled {
                let factor = i64::MAX / 300;
                b.open *= factor;
                b.close *= factor;
                b.high *= factor;
                b.low *= factor;
                b.volume = Some(u64::MAX);
            }
            assert_eq!(
                daily_signals(&low, rule).unwrap(),
                daily_signals(&scaled, rule).unwrap()
            );
            continue;
        }
        assert_eq!(
            daily_signals(&low, rule).unwrap(),
            daily_signals(&high, rule).unwrap(),
            "{}",
            rule.name()
        );
    }
}
