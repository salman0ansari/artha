//! Small numerical fixtures with explicit levels, signs and tie conventions.
use artha_analytics::{
    Side::{self, Buy, Sell},
    strategies::{
        MAX_PERIOD, PriceCandle,
        Strategy::{self, *},
        daily_signals,
    },
};

fn prices(values: &[i64]) -> Vec<PriceCandle> {
    values
        .iter()
        .enumerate()
        .map(|(i, &price)| PriceCandle {
            date: format!("2025-01-{:02}", i + 1),
            open: price,
            high: price,
            low: price,
            close: price,
            volume: Some(100),
        })
        .collect()
}
fn run(strategy: Strategy, values: &[i64]) -> Vec<Option<Side>> {
    daily_signals(&prices(values), strategy).unwrap()
}

#[test]
fn adx_seeds_from_directional_changes_not_initial_intrabar_range() {
    let rule = Adx {
        period: 2,
        min_adx: 75,
    };
    // First two DX values are 100; first reversal smooths +DM=5,-DM=15.
    // DX=50, ADX=75 with negative DI leadership.
    assert_eq!(
        run(rule, &[100, 110, 120, 130, 100, 90]),
        [None, None, None, Some(Buy), Some(Sell), Some(Sell)]
    );
    // Weak ADX blocks a long even when +DM wins the last directional ratio.
    assert_eq!(run(rule, &[100, 110, 100, 110, 120])[3], Some(Sell));
    let mut flat = prices(&[100, 100, 100, 100, 100]);
    for (i, bar) in flat.iter_mut().enumerate() {
        bar.high += i as i64;
        bar.low -= i as i64;
    }
    assert!(!daily_signals(&flat, rule).unwrap().contains(&Some(Buy)));
}

#[test]
fn aroon_uses_most_recent_extrema_and_ichimoku_uses_the_visible_cloud() {
    let rule = Aroon {
        period: 2,
        threshold: 100,
    };
    assert_eq!(
        run(rule, &[100, 110, 120, 100, 80, 100]),
        [None, None, Some(Buy), None, Some(Sell), None]
    );
    assert_eq!(run(rule, &[100, 120, 120, 100])[2], Some(Buy)); // tied high is recent
    let cloud = Ichimoku {
        conversion: 1,
        base: 2,
        span: 3,
    };
    assert_eq!(
        run(cloud, &[100, 100, 100, 110, 120, 90, 80]),
        [None, None, None, None, Some(Buy), Some(Sell), Some(Sell)]
    );
    // At observation 5 the visible spans are 180 and 140, not today's
    // unshifted 137.5 and 140. A close of 150 must not enter.
    assert_eq!(run(cloud, &[100, 180, 180, 100, 150, 150])[4], None);
}

#[test]
fn kama_efficiency_and_sar_prior_two_bar_clamps_are_causal() {
    // The seed is 100. Net and total move 30 => weight=(2/3)^2, so
    // KAMA becomes 113 1/3. A falling close of 116 still raises the average.
    let rule = Kama {
        period: 2,
        fast: 2,
        slow: 4,
    };
    assert_eq!(
        run(rule, &[100, 100, 130, 116, 111]),
        [None, None, Some(Buy), Some(Buy), Some(Sell)]
    );
    let sar = ParabolicSar {
        step_bps: 200,
        max_bps: 2_000,
    };
    // Stop clamps to the low of observation 1, then reaches 100.8.
    assert_eq!(
        run(sar, &[100, 110, 120, 100, 85]),
        [None, None, Some(Buy), Some(Sell), Some(Sell)]
    );
    assert_eq!(run(sar, &[100, 110, 120, 101])[3], Some(Buy));
    assert_eq!(
        run(sar, &[120, 110, 100, 130]),
        [None, None, Some(Sell), Some(Buy)]
    );
}

#[test]
fn regression_filter_distinguishes_a_strong_line_from_a_positive_slope() {
    let data = [100, 110, 120, 120, 110];
    // [110,120,120] has positive slope and R²=0.75. A 1 bp change in
    // the minimum fit rejects the same slope.
    let at = Regression {
        period: 3,
        min_r2_bps: 7_500,
    };
    assert_eq!(
        run(at, &data),
        [None, None, Some(Buy), Some(Buy), Some(Sell)]
    );
    assert_eq!(
        run(
            Regression {
                period: 3,
                min_r2_bps: 7_501
            },
            &data
        )[3],
        Some(Sell)
    );
    assert_eq!(
        run(
            Regression {
                period: 3,
                min_r2_bps: 10_000
            },
            &data
        )[2],
        Some(Buy)
    );
}

#[test]
fn cci_and_ultimate_use_mean_deviation_and_ratio_of_sums() {
    // CCI=(70-90)/(.015*40/3)=-100; touching the threshold qualifies.
    let cci = Cci {
        period: 3,
        threshold: 100,
    };
    assert_eq!(
        run(cci, &[100, 100, 70, 100]),
        [None, None, Some(Buy), Some(Sell)]
    );
    assert_eq!(run(cci, &[100, 100, 100, 100]), [None; 4]);
    let ultimate = UltimateOscillator {
        short: 1,
        medium: 2,
        long: 3,
        oversold: 30,
        overbought: 80,
    };
    // At 90 the three ratios are 1, 2/3, 1/2; the weighted score is
    // 83 1/3. Averaging bar-by-bar percentages would not give this result.
    assert_eq!(
        run(ultimate, &[100, 90, 80, 70, 90, 100]),
        [None, None, None, Some(Buy), Some(Sell), Some(Sell)]
    );
    assert_eq!(run(ultimate, &[100, 90, 80, 70, 70])[4], None);
}

#[test]
fn money_flow_weights_price_and_volume_while_obv_only_signs_volume() {
    let rule = Mfi {
        period: 2,
        oversold: 20,
        overbought: 80,
    };
    assert_eq!(
        run(rule, &[100, 90, 80, 120, 130]),
        [None, None, Some(Buy), None, Some(Sell)]
    );
    let mut series = prices(&[100, 90, 80, 120, 130]);
    series[3].volume = Some(300);
    // Positive flow of 360 against negative 80 clears 80%.
    assert_eq!(daily_signals(&series, rule).unwrap()[3], Some(Sell));
    let obv = Obv { period: 2 };
    let mut series = prices(&[100, 105, 110, 108, 90]);
    series[3].volume = Some(200);
    // Over two changes price is still up at 108, but OBV is down 100.
    assert_eq!(
        daily_signals(&series, obv).unwrap(),
        [None, None, Some(Buy), Some(Sell), Some(Sell)]
    );
    for bar in &mut series {
        bar.volume = Some(0);
    }
    assert_eq!(daily_signals(&series, rule).unwrap(), [None; 5]);
    assert!(!daily_signals(&series, obv).unwrap().contains(&Some(Buy)));
}

#[test]
fn cmf_uses_close_location_and_vwma_distinguishes_missing_weight_from_a_tie() {
    let mut series = prices(&[110, 110, 90, 90]);
    for bar in &mut series {
        bar.high = 110;
        bar.low = 90;
    }
    assert_eq!(
        daily_signals(
            &series,
            Cmf {
                period: 2,
                threshold_bps: 500
            }
        )
        .unwrap(),
        [None, Some(Buy), None, Some(Sell)]
    );
    let rule = Vwma { period: 2 };
    assert_eq!(
        run(rule, &[100, 90, 110, 80]),
        [None, None, Some(Buy), Some(Sell)]
    );
    let mut series = prices(&[100, 90, 90, 110, 120, 100]);
    series[1].volume = Some(0);
    series[2].volume = Some(0);
    assert_eq!(
        daily_signals(&series, rule).unwrap(),
        [None, None, None, None, Some(Buy), Some(Sell)]
    );
    // Enough products to overflow a single u128 accumulator.
    let mut huge = prices(&[
        i64::MAX,
        i64::MAX,
        i64::MAX,
        i64::MAX,
        i64::MAX,
        1,
        i64::MAX,
        1,
    ]);
    for bar in &mut huge {
        bar.volume = Some(u64::MAX);
    }
    assert_eq!(
        daily_signals(&huge, Vwma { period: 6 }).unwrap(),
        [None, None, None, None, None, None, Some(Buy), Some(Sell)]
    );
}

#[test]
fn expanded_parameters_are_validated_before_any_histories_are_allocated() {
    for bad in [
        Adx {
            period: 1,
            min_adx: 20,
        },
        Adx {
            period: usize::MAX,
            min_adx: 20,
        },
        Aroon {
            period: 20,
            threshold: 101,
        },
        Ichimoku {
            conversion: 1,
            base: 10,
            span: 10,
        },
        Ichimoku {
            conversion: 1,
            base: 10,
            span: usize::MAX,
        },
        Cci {
            period: 2,
            threshold: 100,
        },
        Mfi {
            period: 7,
            oversold: 101,
            overbought: 102,
        },
        Obv { period: 0 },
        Vwma { period: 1 },
        Cmf {
            period: 20,
            threshold_bps: 10_000,
        },
        Kama {
            period: 10,
            fast: 2,
            slow: 2,
        },
        ParabolicSar {
            step_bps: 0,
            max_bps: 2_000,
        },
        ParabolicSar {
            step_bps: 2_000,
            max_bps: 200,
        },
        Regression {
            period: 3,
            min_r2_bps: 10_001,
        },
        UltimateOscillator {
            short: 1,
            medium: 2,
            long: MAX_PERIOD + 1,
            oversold: 20,
            overbought: 80,
        },
    ] {
        assert!(bad.minimum_bars().is_err(), "{}", bad.name());
    }
    // Stable IDs must remain unique for typed manifests.
    let ids = Strategy::presets()
        .iter()
        .map(|s| s.name())
        .collect::<std::collections::BTreeSet<_>>();
    assert_eq!(ids.len(), Strategy::presets().len());
}
