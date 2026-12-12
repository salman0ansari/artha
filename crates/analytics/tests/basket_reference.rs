//! A named reference changes only the additional buy-and-hold comparison.
use artha_analytics::{
    basket::{
        BasketConfig,
        BasketStrategy::{EqualWeight, Momentum},
        simulate_basket, simulate_basket_against,
    },
    strategies::{SimulationConfig, Strategy, simulate},
};
use artha_domain::Bar;

fn series(symbol: &str, prices: &[i64]) -> Vec<Bar> {
    prices
        .iter()
        .enumerate()
        .map(|(i, &p)| Bar {
            instrument: format!("NSE:{symbol}"),
            date: format!("2025-01-{:02}", i + 1),
            open_paise: p,
            low_paise: p,
            high_paise: p,
            close_paise: p,
            volume: 100,
        })
        .collect()
}

fn samples() -> (Vec<Vec<Bar>>, Vec<Bar>, BasketConfig) {
    let universe = vec![
        series("A", &[100, 120, 100, 110, 90, 105]),
        series("B", &[100, 110, 150, 120, 140, 130]),
        series("C", &[100, 90, 80, 130, 130, 150]),
    ];
    let reference = series("REFERENCE", &[100, 150, 200, 180, 180, 130]);
    let config = BasketConfig {
        execution: SimulationConfig {
            initial_cash_paise: 1200,
            ..Default::default()
        },
        rebalance_every: 2,
    };
    (universe, reference, config)
}

#[test]
fn named_reference_is_not_ranked_and_starts_at_the_same_eligible_open() {
    let (rows, reference, cfg) = samples();
    let rule = Momentum {
        lookback: 1,
        top: 1,
    };
    let direct = simulate_basket(&rows, rule, &cfg).unwrap();
    let compared = simulate_basket_against(&rows, &reference, rule, &cfg).unwrap();
    // REFERENCE's 50% gain would lead the first rank if it were included.
    assert_eq!(compared.basket, direct);
    assert_eq!(
        compared.basket.result.decisions[0].ranking[0].instrument,
        "NSE:A"
    );
    assert_eq!(compared.benchmark_instrument, "NSE:REFERENCE");
    let b = &compared.named_buy_and_hold;
    assert_eq!(b.decisions.len(), 1);
    assert_eq!(b.trades.len(), 1);
    let fill = &b.trades[0].trade;
    assert_eq!(fill.signal_date, direct.first_signal_date);
    assert_eq!(fill.date, direct.first_execution_date);
    assert_eq!((fill.shares, fill.fill_paise), (6, 200));
    assert_eq!(b.equity[1].cash_paise, 1200);
    assert_eq!((b.ending_equity_paise, b.ending_cash_paise), (780, 0));
    assert_eq!(b.ending_positions[0].shares, 6);
    assert!((compared.excess_vs_named_pp - 100.0 * 460.0 / 1200.0).abs() < 1e-9);
    // The ordinary same-universe benchmark is still independent and present.
    assert_eq!(compared.basket.buy_and_hold.ending_equity_paise, 1530);
}

#[test]
fn named_reference_requires_every_date_and_rejects_conflicting_member_series() {
    let (rows, reference, cfg) = samples();
    for index in [0, 1, 2, 4, 5] {
        let mut bad = reference.clone();
        let absent = bad.remove(index);
        let issue = simulate_basket_against(&rows, &bad, EqualWeight, &cfg)
            .unwrap_err()
            .to_string();
        assert!(
            issue.contains(&absent.date) && issue.contains(&absent.instrument),
            "{issue}"
        );
    }
    let mut bad = reference.clone();
    bad.reverse();
    assert!(simulate_basket_against(&rows, &bad, EqualWeight, &cfg).is_err());
    assert!(simulate_basket_against(&rows, &[], EqualWeight, &cfg).is_err());
    let mut extra = reference.clone();
    let mut extra_bar = reference[5].clone();
    extra_bar.date = "2025-01-07".into();
    extra.push(extra_bar);
    assert!(simulate_basket_against(&rows, &extra, EqualWeight, &cfg).is_err());
    // Even a hidden difference in volume cannot silently masquerade as
    // a second copy of an existing universe symbol.
    let mut conflicting = rows[1].clone();
    conflicting[4].volume += 1;
    assert!(simulate_basket_against(&rows, &conflicting, EqualWeight, &cfg).is_err());
    let member = simulate_basket_against(&rows, &rows[1], EqualWeight, &cfg).unwrap();
    assert_eq!(member.basket.universe.len(), 3);
    assert_eq!(member.benchmark_instrument, "NSE:B");
}

#[test]
fn reference_uses_identical_exact_costs_cash_and_marking_as_a_single_leg() {
    let (rows, mut reference, mut cfg) = samples();
    cfg.execution.fee_bps = 50;
    cfg.execution.slippage_bps = 75;
    cfg.execution.allocation_bps = 6500;
    let rule = Momentum {
        lookback: 2,
        top: 1,
    };
    let comparison = simulate_basket_against(&rows, &reference, rule, &cfg).unwrap();
    let baseline = &comparison.named_buy_and_hold;
    // Trim the standalone series to the basket's first eligible closing
    // decision, without changing the observed dates or prices.
    let one = simulate(&reference[2..], Strategy::BuyAndHold, &cfg.execution)
        .unwrap()
        .result;
    assert_eq!(baseline.trades[0].trade, one.trades[0]);
    assert_eq!(baseline.ending_equity_paise, one.ending_equity_paise);
    assert_eq!(baseline.ending_cash_paise, one.ending_cash_paise);
    assert_eq!(baseline.fees_paise, one.fees_paise);
    assert_eq!(baseline.slippage_paise, one.slippage_paise);
    assert_eq!(baseline.max_drawdown_pct, one.max_drawdown_pct);
    reference[3].close_paise = 1;
    reference[3].low_paise = 1;
    reference[3].high_paise = 10_000;
    let other = simulate_basket_against(&rows, &reference, rule, &cfg).unwrap();
    assert_eq!(other.basket, comparison.basket);
    assert_eq!(other.named_buy_and_hold.trades, baseline.trades);
    assert_ne!(other.named_buy_and_hold.equity[3], baseline.equity[3]);
}

#[test]
fn a_reference_that_costs_too_much_stays_in_cash_without_retrying() {
    let (rows, mut reference, cfg) = samples();
    reference[1].open_paise = 5000;
    reference[1].high_paise = 5000;
    let named = simulate_basket_against(&rows, &reference, EqualWeight, &cfg)
        .unwrap()
        .named_buy_and_hold;
    assert_eq!(named.skipped_entries, 1);
    assert!(named.trades.is_empty());
    assert_eq!(named.ending_equity_paise, 1200);
    assert_eq!(named.exposure_pct, 0.0);
}
