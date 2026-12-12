//! Volatility, multi-stage smoothing and completed-candle reference checks.
use artha_analytics::{
    Side::{self, Buy, Sell},
    strategies::{
        PriceCandle,
        Strategy::{self, *},
        daily_signals,
    },
};

fn bars(prices: &[i64]) -> Vec<PriceCandle> {
    prices
        .iter()
        .enumerate()
        .map(|(i, &p)| PriceCandle {
            date: format!("2025-{:02}-{:02}", i / 28 + 1, i % 28 + 1),
            open: p,
            high: p + 1,
            low: p - 1,
            close: p,
            volume: Some(100),
        })
        .collect()
}

fn run(rule: Strategy, prices: &[i64]) -> Vec<Option<Side>> {
    daily_signals(&bars(prices), rule).unwrap()
}

fn bodies(prices: &[(i64, i64)]) -> Vec<PriceCandle> {
    let closes = prices.iter().map(|pair| pair.1).collect::<Vec<_>>();
    let mut data = bars(&closes);
    for (bar, &(open, close)) in data.iter_mut().zip(prices) {
        bar.open = open;
        bar.low = open.min(close);
        bar.high = open.max(close);
    }
    data
}

#[test]
fn vortex_keeps_true_range_and_the_chandelier_references_yesterdays_stop() {
    // Vortex positive and negative moves on each rise are 12 and 8.
    // True range is 11, so the spread is 4/11, below a 40% filter.
    let trend = [100, 110, 120, 110, 100];
    assert_eq!(
        run(
            Vortex {
                period: 2,
                min_spread_bps: 500
            },
            &trend
        ),
        [None, None, Some(Buy), None, Some(Sell)]
    );
    assert_eq!(
        run(
            Vortex {
                period: 2,
                min_spread_bps: 4_000
            },
            &trend
        ),
        [None; 5]
    );
    // With +/-1 intrabar ranges ATR(2) is 2, 6.5, 4.75. The trailing
    // stop reaches 111-4.75=106.25 before the closing drop to 106.
    let rule = Chandelier {
        period: 2,
        multiplier_bps: 10_000,
    };
    assert_eq!(
        run(rule, &[100, 100, 110, 108, 106]),
        [None, None, Some(Buy), None, Some(Sell)]
    );
    assert_eq!(run(rule, &[100, 100, 110, 108, 107])[4], None);
}

#[test]
fn squeeze_needs_prior_compression_and_ulcer_needs_a_full_drawdown_window() {
    let rule = Squeeze {
        period: 3,
        width_bps: 20_000,
        multiplier_bps: 10_000,
    };
    let mut data = bars(&[100, 100, 100, 130, 90]);
    assert_eq!(
        daily_signals(&data, rule).unwrap(),
        [None, None, None, Some(Buy), Some(Sell)]
    );
    // With no initial ranges both envelopes have zero width. A subsequent
    // breakout alone cannot count as a release from a strict squeeze.
    for bar in &mut data[..3] {
        bar.low = 100;
        bar.high = 100;
    }
    assert_eq!(daily_signals(&data, rule).unwrap()[3], None);
    let recover = [100, 90, 95, 100, 90, 95];
    // First two rolling drawdowns are 1000 and 0 bps; RMS is 707.1068.
    assert_eq!(
        run(
            UlcerTrend {
                period: 2,
                max_rms_bps: 707
            },
            &recover
        ),
        [None, None, Some(Sell), Some(Buy), Some(Sell), Some(Sell)]
    );
    assert_eq!(
        run(
            UlcerTrend {
                period: 2,
                max_rms_bps: 708
            },
            &recover
        )[2],
        Some(Buy)
    );
}

fn ema(xs: &[f64], n: usize) -> Vec<f64> {
    let mut value = xs[..n].iter().sum::<f64>() / n as f64;
    let mut result = vec![value];
    for x in &xs[n..] {
        value = (value * (n - 1) as f64 + 2.0 * x) / (n + 1) as f64;
        result.push(value);
    }
    result
}

fn wma(xs: &[f64], n: usize) -> Vec<f64> {
    xs.windows(n)
        .map(|w| {
            w.iter()
                .enumerate()
                .map(|(i, x)| (i + 1) as f64 * x)
                .sum::<f64>()
                * 2.0
                / (n * (n + 1)) as f64
        })
        .collect()
}

fn direction(x: f64) -> Option<Side> {
    if x > 1e-9 {
        Some(Buy)
    } else if x < -1e-9 {
        Some(Sell)
    } else {
        None
    }
}

#[test]
fn centered_hull_trix_and_coppock_match_independent_absolute_price_references() {
    let prices = (0..80)
        .map(|i| 300 + (i * i + 17 * i) % 97)
        .collect::<Vec<_>>();
    let xs = prices.iter().map(|&x| x as f64).collect::<Vec<_>>();
    // Odd Hull length: floor(15/2)=7, round(sqrt(15))=4.
    let fast = wma(&xs, 7);
    let slow = wma(&xs, 15);
    let raw = slow
        .iter()
        .enumerate()
        .map(|(i, s)| 2.0 * fast[8 + i] - s)
        .collect::<Vec<_>>();
    let hull = wma(&raw, 4);
    let triple = ema(&ema(&ema(&xs, 5), 5), 5);
    for (rule, reference) in [(Hull { period: 15 }, hull), (Trix { period: 5 }, triple)] {
        let actual = run(rule, &prices);
        let expected = reference
            .windows(2)
            .map(|w| direction(w[1] - w[0]))
            .collect::<Vec<_>>();
        assert!(expected.contains(&Some(Buy)) && expected.contains(&Some(Sell)));
        assert_eq!(
            actual[prices.len() - expected.len()..],
            expected,
            "{}",
            rule.name()
        );
    }
    let returns = (14..xs.len())
        .map(|i| xs[i] / xs[i - 11] + xs[i] / xs[i - 14] - 2.0)
        .collect::<Vec<_>>();
    let expected = wma(&returns, 10)
        .into_iter()
        .map(direction)
        .collect::<Vec<_>>();
    let actual = run(
        Coppock {
            short: 11,
            long: 14,
            smoothing: 10,
        },
        &prices,
    );
    assert!(expected.contains(&Some(Buy)) && expected.contains(&Some(Sell)));
    assert_eq!(actual[23..], expected);
}

#[test]
fn connors_uses_prior_return_ranks_and_fisher_requires_a_turn_from_an_extreme() {
    let rule = ConnorsRsi {
        price_period: 1,
        streak_period: 1,
        rank_period: 2,
        oversold: 10,
        overbought: 90,
    };
    // Rank is zero on the third negative change, then 100 and 50.
    assert_eq!(
        run(rule, &[100, 90, 81, 72, 90, 100]),
        [None, None, None, Some(Buy), Some(Sell), None]
    );
    // Repeated -10% returns tie exactly; strictly lower prior returns = 0.
    assert_eq!(run(rule, &[1000, 900, 810, 729, 720])[3], Some(Buy));
    let fisher = Fisher {
        period: 2,
        threshold_milli: 500,
    };
    // Initial values are -0.343, -0.791, -0.435, +0.096, +0.643, +0.349.
    assert_eq!(
        run(fisher, &[100, 90, 80, 90, 100, 110, 100, 90]),
        [None, None, None, Some(Buy), None, None, Some(Sell), None]
    );
    // A zero-range median window breaks the history.
    assert_eq!(run(fisher, &[100, 90, 80, 80, 90])[4], None);
}

#[test]
fn force_and_ease_weight_volume_in_opposite_directions_and_zero_is_not_a_divisor() {
    let force = ForceIndex { period: 2 };
    let ease = EaseOfMovement { period: 2 };
    let mut series = bars(&[100, 110, 105, 100, 105, 110, 120]);
    for rule in [force, ease] {
        let result = daily_signals(&series, rule).unwrap();
        assert_eq!(result[..4], [None, None, Some(Buy), Some(Sell)]);
    }
    series[2].volume = Some(300);
    assert_eq!(daily_signals(&series, force).unwrap()[2], Some(Sell));
    assert_eq!(daily_signals(&series, ease).unwrap()[2], Some(Buy));
    series[2].volume = Some(10);
    assert_eq!(daily_signals(&series, ease).unwrap()[2], Some(Sell));
    series[3].volume = Some(0);
    assert_eq!(
        daily_signals(&series, ease).unwrap()[3..6],
        [None, None, Some(Buy)]
    );
}

#[test]
fn prior_floor_pivots_and_expiring_inside_bars_do_not_read_the_future() {
    let mut highs = bars(&[100, 121, 90]);
    highs[0].high = 110;
    highs[0].low = 90;
    // At P=100 and width 20 the first three resistance levels are 110,120,130.
    for (level, side) in [(1, Some(Buy)), (2, Some(Buy)), (3, None)] {
        let signals = daily_signals(&highs, PivotBreakout { level }).unwrap();
        assert_eq!(signals[1], side);
        assert_eq!(signals[2], Some(Sell));
    }
    let mut data = bars(&[100, 100, 100, 111, 110]);
    data[0].high = 110;
    data[0].low = 90;
    data[1].high = 106;
    data[1].low = 94;
    assert_eq!(
        daily_signals(&data, InsideBar { expiry: 1 }).unwrap()[3],
        None
    );
    assert_eq!(
        daily_signals(&data, InsideBar { expiry: 2 }).unwrap()[3],
        Some(Buy)
    );
    data[3] = bars(&[100, 100, 100, 89])[3].clone();
    assert_eq!(
        daily_signals(&data, InsideBar { expiry: 2 }).unwrap()[3],
        Some(Sell)
    );
}

#[test]
fn candle_patterns_observe_the_current_open_only_after_the_close() {
    let data = bodies(&[(110, 100), (99, 111), (112, 98), (98, 112)]);
    assert_eq!(
        daily_signals(&data, Engulfing).unwrap(),
        [None, Some(Buy), Some(Sell), None]
    );
    let gaps = bodies(&[(100, 100), (90, 100), (110, 100), (90, 95)]);
    assert_eq!(
        daily_signals(&gaps, GapReversal { gap_bps: 1_000 }).unwrap(),
        [None, Some(Buy), Some(Sell), None]
    );
    assert_eq!(
        daily_signals(&gaps, GapReversal { gap_bps: 1_001 }).unwrap(),
        [None; 4]
    );
    let mut inputs = vec![(110, 100); 7];
    inputs.extend([(100, 110); 5]);
    inputs.extend([(110, 100); 5]);
    let signals = daily_signals(&bodies(&inputs), RelativeVigor { period: 1 }).unwrap();
    assert_eq!(signals[7], Some(Buy));
    assert_eq!(signals[12], Some(Sell));
    assert_eq!(signals.iter().flatten().count(), 2);
}

#[test]
fn additional_rules_reject_impossible_levels_and_extreme_windows() {
    for bad in [
        Vortex {
            period: 2,
            min_spread_bps: 10_000,
        },
        Chandelier {
            period: 0,
            multiplier_bps: 10_000,
        },
        Squeeze {
            period: 2,
            width_bps: 10_000,
            multiplier_bps: 20_000,
        },
        Hull { period: usize::MAX },
        Trix { period: usize::MAX },
        ConnorsRsi {
            price_period: 3,
            streak_period: 2,
            rank_period: usize::MAX,
            oversold: 10,
            overbought: 90,
        },
        ForceIndex { period: 0 },
        EaseOfMovement { period: 0 },
        PivotBreakout { level: 4 },
        Coppock {
            short: 5,
            long: 5,
            smoothing: 10,
        },
        InsideBar { expiry: usize::MAX },
        GapReversal { gap_bps: 0 },
        UlcerTrend {
            period: 1,
            max_rms_bps: 500,
        },
        Fisher {
            period: 10,
            threshold_milli: 8_000,
        },
        RelativeVigor { period: usize::MAX },
    ] {
        assert!(bad.minimum_bars().is_err(), "{}", bad.name());
    }
}

#[test]
fn every_preset_handles_uneven_extreme_scales_on_the_demo_length() {
    let mut series = bars(&[100; 90]);
    for (i, bar) in series.iter_mut().enumerate() {
        bar.volume = Some(if i % 3 == 1 { 0 } else { u64::MAX });
        bar.low = 1;
        bar.high = i64::MAX;
        bar.open = if i % 7 == 0 { 1 } else { i64::MAX };
        bar.close = if i % 5 == 0 { i64::MAX } else { 1 };
    }
    for rule in Strategy::presets() {
        let values = daily_signals(&series, rule).unwrap();
        assert_eq!(values.len(), series.len());
        assert!(
            values[..rule.minimum_bars().unwrap() - 2]
                .iter()
                .all(Option::is_none)
        );
    }
}
