use artha_analytics::{BacktestConfig, ScreenFilter, Side, backtest, indicators, screen};
use artha_domain::Bar;

fn sample(values: impl IntoIterator<Item = i64>) -> Vec<Bar> {
    values
        .into_iter()
        .enumerate()
        .map(|(i, p)| Bar {
            instrument: "NSE:FIXTURE".into(),
            date: format!("2025-{:02}-{:02}", i / 28 + 1, i % 28 + 1),
            open_paise: p,
            low_paise: p,
            high_paise: p,
            close_paise: p,
            volume: 100 + i as u64,
        })
        .collect()
}

fn with_open(bar: &mut Bar, open: i64) {
    bar.open_paise = open;
    bar.low_paise = open.min(bar.close_paise);
    bar.high_paise = open.max(bar.close_paise);
}

fn near(actual: f64, expected: f64) {
    assert!(
        (actual - expected).abs() < 1e-9,
        "got {actual}; expected {expected}"
    );
}

#[test]
fn warmup_and_linear_history_match_closed_forms() {
    assert!(indicators(&[]).unwrap().is_empty());
    let line = indicators(&sample(100..155)).unwrap();
    assert_eq!(line.len(), 55);
    assert!(line[0].return_1_pct.is_none());
    near(line[1].return_1_pct.unwrap(), 1.0);
    assert!(line[4].return_5_pct.is_none());
    near(line[5].return_5_pct.unwrap(), 5.0);
    assert!(line[19].return_20_pct.is_none());
    near(line[20].return_20_pct.unwrap(), 20.0);
    assert!(line[18].sma_20_paise.is_none() && line[18].ema_20_paise.is_none());
    near(line[19].sma_20_paise.unwrap(), 109.5);
    near(line[20].ema_20_paise.unwrap(), 110.5);
    assert!(line[48].sma_50_paise.is_none());
    near(line[49].sma_50_paise.unwrap(), 124.5);
    assert!(line[24].macd_paise.is_none());
    near(line[25].macd_paise.unwrap(), 7.0);
    assert!(line[32].signal_paise.is_none() && line[32].histogram_paise.is_none());
    near(line[33].signal_paise.unwrap(), 7.0);
    near(line[33].histogram_paise.unwrap(), 0.0);
    assert!(line[13].rsi_14.is_none());
    near(line[14].rsi_14.unwrap(), 100.0);
}

#[test]
fn wilder_smoothing_uses_price_changes_including_the_seed() {
    let rising = sample([
        100, 102, 101, 103, 102, 104, 103, 105, 104, 106, 105, 107, 106, 108, 107, 110,
    ]);
    let result = indicators(&rising).unwrap();
    near(result[14].rsi_14.unwrap(), 100.0 * 14.0 / 21.0);
    near(result[15].rsi_14.unwrap(), 100.0 * 16.0 / 22.5);
    let falling = indicators(&sample((1..=15).rev())).unwrap();
    near(falling[14].rsi_14.unwrap(), 0.0);
    let flat = indicators(&sample([500; 55])).unwrap();
    assert!(flat.iter().all(|row| row.rsi_14.is_none()));
    near(flat[54].histogram_paise.unwrap(), 0.0);
}

#[test]
fn extreme_positive_prices_stay_finite_and_small_deltas_survive() {
    let near_limit = sample((i64::MAX - 54)..=i64::MAX);
    let rows = indicators(&near_limit).unwrap();
    near(rows[54].macd_paise.unwrap(), 7.0);
    let filter = ScreenFilter {
        above_sma_20: true,
        ..Default::default()
    };
    assert_eq!(screen(&near_limit, &filter).unwrap().len(), 1);
    let alternating = sample((0..80).map(|n| if n % 2 == 0 { 1 } else { i64::MAX }));
    for row in indicators(&alternating).unwrap() {
        let values = [
            row.return_1_pct,
            row.return_5_pct,
            row.return_20_pct,
            row.sma_20_paise,
            row.sma_50_paise,
            row.ema_20_paise,
            row.rsi_14,
            row.macd_paise,
            row.signal_paise,
            row.histogram_paise,
        ];
        assert!(values.into_iter().flatten().all(f64::is_finite));
    }
}

#[test]
fn screens_are_stable_per_instrument_and_missing_measurements_do_not_pass() {
    let mut bars = sample(100..120);
    let mut other = sample([100]);
    other[0].instrument = "BSE:999999".into();
    bars.extend(other);
    bars.reverse();
    let list = screen(&bars, &ScreenFilter::default()).unwrap();
    assert_eq!(list.len(), 2);
    assert_eq!(list[0].instrument, "BSE:999999");
    assert_eq!(list[0].latest.date, "2025-01-01");
    assert_eq!(list[1].latest.date, "2025-01-20");
    let filter = ScreenFilter {
        min_volume: Some(119),
        min_return_pct: Some(0.0),
        max_return_pct: Some(1.0),
        min_rsi: Some(100.0),
        max_rsi: Some(100.0),
        above_sma_20: true,
    };
    assert_eq!(screen(&bars, &filter).unwrap(), list[1..]);
    assert!(
        screen(
            &bars,
            &ScreenFilter {
                min_volume: Some(120),
                ..filter
            }
        )
        .unwrap()
        .is_empty()
    );
    let flat = sample([100; 20]);
    assert!(
        screen(
            &flat,
            &ScreenFilter {
                min_rsi: Some(0.0),
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
    assert!(
        screen(
            &flat,
            &ScreenFilter {
                above_sma_20: true,
                ..Default::default()
            }
        )
        .unwrap()
        .is_empty()
    );
}

#[test]
fn bad_bounds_and_invalid_histories_fail_instead_of_silent_repair() {
    for filter in [
        ScreenFilter {
            min_rsi: Some(f64::NAN),
            ..Default::default()
        },
        ScreenFilter {
            max_return_pct: Some(f64::INFINITY),
            ..Default::default()
        },
        ScreenFilter {
            max_rsi: Some(101.0),
            ..Default::default()
        },
        ScreenFilter {
            min_return_pct: Some(4.0),
            max_return_pct: Some(2.0),
            ..Default::default()
        },
    ] {
        assert!(screen(&[], &filter).is_err());
    }
    let mut bars = sample([3, 2, 1]);
    bars.reverse();
    assert!(indicators(&bars).is_err());
    bars.reverse();
    bars[1].instrument = "NSE:OTHER".into();
    assert!(indicators(&bars).is_err());
    bars.push(bars[1].clone());
    assert!(screen(&bars, &ScreenFilter::default()).is_err());
    let bad = sample([99, 0, 98]);
    assert!(indicators(&bad).is_err());
    assert!(screen(&bad, &ScreenFilter::default()).is_err());
}

fn scenario() -> (Vec<Bar>, BacktestConfig) {
    let mut bars = sample([100, 90, 110, 130, 100, 80]);
    with_open(&mut bars[3], 120);
    with_open(&mut bars[5], 95);
    (
        bars,
        BacktestConfig {
            fast: 1,
            slow: 2,
            initial_cash_paise: 1000,
            ..Default::default()
        },
    )
}

#[test]
fn fills_at_next_open_and_marks_remaining_shares_instead_of_forcing_a_sale() {
    let (bars, cfg) = scenario();
    let result = backtest(&bars, &cfg).unwrap();
    assert_eq!(result.trades.len(), 2);
    let (buy, sell) = (&result.trades[0], &result.trades[1]);
    assert_eq!(buy.signal_date, bars[2].date);
    assert_eq!(buy.date, bars[3].date);
    assert_eq!((buy.side, buy.shares, buy.fill_paise), (Side::Buy, 8, 120));
    assert_eq!(sell.signal_date, bars[4].date);
    assert_eq!(sell.date, bars[5].date);
    assert_eq!(
        (sell.side, sell.shares, sell.fill_paise),
        (Side::Sell, 8, 95)
    );
    assert_eq!(result.ending_equity_paise, 800);
    near(result.return_pct, -20.0);
    near(result.max_drawdown_pct, 100.0 * 280.0 / 1080.0);
    let cutoff = backtest(&bars[..5], &cfg).unwrap();
    assert_eq!(cutoff.pending_side, Some(Side::Sell));
    assert_eq!(cutoff.ending_equity_paise, 840);
    assert_eq!(cutoff.trades.len(), 1);
    assert_eq!(cutoff.equity, result.equity[..5]);
}

#[test]
fn costs_use_adverse_rounding_and_reduce_affordable_quantity() {
    let (bars, mut cfg) = scenario();
    cfg.fee_bps = 100;
    cfg.slippage_bps = 100;
    let result = backtest(&bars, &cfg).unwrap();
    assert_eq!(result.trades[0].fill_paise, 122);
    assert_eq!(result.trades[0].fee_paise, 10);
    assert_eq!(result.trades[1].fill_paise, 94);
    assert_eq!(result.trades[1].fee_paise, 8);
    assert_eq!(result.ending_equity_paise, 758);
    near(result.return_pct, -24.2);
    cfg.initial_cash_paise = 122;
    let skipped = backtest(&bars, &cfg).unwrap();
    assert_eq!(skipped.skipped_entries, 1);
    assert!(skipped.trades.is_empty());
    assert_eq!(skipped.ending_equity_paise, 122);
}

#[test]
fn changing_a_future_close_cannot_change_an_earlier_fill_or_indicator() {
    let (mut bars, cfg) = scenario();
    let baseline = backtest(&bars, &cfg).unwrap();
    let prior = indicators(&bars).unwrap();
    bars[3].close_paise = 10;
    bars[3].low_paise = 10;
    bars[3].volume = 1;
    let changed = backtest(&bars, &cfg).unwrap();
    assert_eq!(baseline.trades[0], changed.trades[0]);
    assert_eq!(baseline.equity[..3], changed.equity[..3]);
    assert_eq!(prior[..3], indicators(&bars).unwrap()[..3]);
    assert!(
        backtest(&sample([1, 2, 3, 4]), &cfg)
            .unwrap()
            .trades
            .is_empty()
    );
}

#[test]
fn paper_config_overflow_and_bad_ohlc_fail_closed() {
    let (mut bars, cfg) = scenario();
    for bad in [
        BacktestConfig { fast: 0, ..cfg },
        BacktestConfig { fast: 2, ..cfg },
        BacktestConfig {
            slow: usize::MAX,
            ..cfg
        },
        BacktestConfig {
            initial_cash_paise: 0,
            ..cfg
        },
        BacktestConfig {
            fee_bps: 10_000,
            ..cfg
        },
        BacktestConfig {
            slippage_bps: 10_000,
            ..cfg
        },
    ] {
        assert!(backtest(&bars, &bad).is_err());
    }
    assert!(backtest(&bars[..3], &cfg).is_err());
    bars[0].high_paise = 1;
    assert!(backtest(&bars, &cfg).is_err());
    let mut huge = sample([100, 90, 110, i64::MAX]);
    with_open(&mut huge[3], 100);
    assert!(backtest(&huge, &cfg).is_err());
}

#[test]
fn independent_nonlinear_ema_macd_and_signal_reference() {
    let bars = sample((0..75).map(|n| 700 + (n * n + 17 * n) % 89));
    let actual = indicators(&bars).unwrap();
    // Direct recurrence on ordinary-sized prices as an independent reference.
    fn averages(xs: &[f64], n: usize) -> Vec<f64> {
        let mut a = xs[..n].iter().sum::<f64>() / n as f64;
        let mut result = vec![a];
        for &x in &xs[n..] {
            a = (a * (n - 1) as f64 + x * 2.0) / (n + 1) as f64;
            result.push(a);
        }
        result
    }
    let close: Vec<_> = bars.iter().map(|bar| bar.close_paise as f64).collect();
    let fast = averages(&close, 12);
    let macd: Vec<_> = averages(&close, 26)
        .iter()
        .enumerate()
        .map(|(i, s)| fast[i + 14] - s)
        .collect();
    for (row, expected) in actual[19..].iter().zip(averages(&close, 20)) {
        near(row.ema_20_paise.unwrap(), expected);
    }
    for (row, &expected) in actual[25..].iter().zip(&macd) {
        near(row.macd_paise.unwrap(), expected);
    }
    for (row, expected) in actual[33..].iter().zip(averages(&macd, 9)) {
        near(row.signal_paise.unwrap(), expected);
        near(
            row.histogram_paise.unwrap(),
            row.macd_paise.unwrap() - expected,
        );
    }
}

#[test]
fn exact_tie_can_cross_but_never_fills_at_signal_close() {
    let cfg = BacktestConfig {
        fast: 1,
        slow: 2,
        initial_cash_paise: i64::MAX,
        ..Default::default()
    };
    let p = i64::MAX - 10;
    let result = backtest(&sample([p, p, p + 1, p + 2]), &cfg).unwrap();
    assert_eq!(result.trades.len(), 1);
    assert_eq!(result.trades[0].fill_paise, p + 2);
    assert_eq!(result.ending_equity_paise, i64::MAX);
}

#[test]
fn extending_a_series_preserves_every_previously_observed_prefix() {
    let bars = sample((0..80).map(|n| 100 + (13 * n) % 31));
    let config = BacktestConfig {
        fast: 3,
        slow: 7,
        fee_bps: 12,
        slippage_bps: 5,
        ..Default::default()
    };
    let complete = backtest(&bars, &config).unwrap();
    let stats = indicators(&bars).unwrap();
    assert!(complete.trades.len() > 4);
    for end in 9..bars.len() {
        let short = backtest(&bars[..end], &config).unwrap();
        assert_eq!(short.equity, complete.equity[..end]);
        let expected = complete
            .trades
            .iter()
            .take_while(|trade| trade.date <= bars[end - 1].date)
            .count();
        assert_eq!(short.trades, complete.trades[..expected]);
        assert_eq!(indicators(&bars[..end]).unwrap(), stats[..end]);
    }
}
