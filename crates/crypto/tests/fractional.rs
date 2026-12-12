use anyhow::Result;
use artha_analytics::{Side, strategies::Strategy};
use artha_crypto::{
    CSV_HEADER, DEMO_CSV, Decimal, Series,
    backtest::{SimulationConfig, simulate},
    read_csv,
};
use std::fmt::Write;

fn decimal(s: &str) -> Decimal {
    s.parse().unwrap()
}

fn config(quote: &str, cash: &str, places: u8, lot: &str) -> SimulationConfig {
    SimulationConfig {
        initial_cash: decimal(cash),
        quote_asset: quote.into(),
        quote_decimals: places,
        lot_size: decimal(lot),
        allocation_bps: 10_000,
        fee_bps: 0,
        slippage_bps: 0,
    }
}

fn history(pair: &str, rows: &[(u8, &str, &str)]) -> Series {
    let mut text = format!("{CSV_HEADER}\n");
    for &(day, open, close) in rows {
        let high = decimal(open).max(decimal(close));
        let low = decimal(open).min(decimal(close));
        writeln!(
            text,
            "DEMO,{pair},1d,2025-02-{day:02}T00:00:00Z,{open},{high},{low},{close},1,synthetic"
        )
        .unwrap();
    }
    read_csv(text.as_bytes()).unwrap().remove(0)
}

const MOMENTUM: Strategy = Strategy::Momentum {
    period: 1,
    threshold_bps: 0,
};

#[test]
fn fractional_inr_round_trip_and_missing_sessions_are_accounted_for() -> Result<()> {
    let market = history(
        "BTC/INR",
        &[
            (1, "5100000", "5200000"),
            (2, "5200000", "5600000"),
            (4, "5600123.45", "5567890.71"),
            (5, "5700123.44", "5700000"),
        ],
    );
    let mut cfg = config("INR", "10000", 2, "0.0001");
    cfg.allocation_bps = 5_000;
    cfg.fee_bps = 75;
    cfg.slippage_bps = 100;
    let report = simulate(&market, MOMENTUM, &cfg)?;
    assert_eq!(report.instrument, "DEMO:BTC/INR@1d");
    assert_eq!(report.missing_intervals, 1);
    let r = &report.result;
    assert_eq!(r.equity.len(), 4);
    assert_eq!(r.trades.len(), 2);
    let buy = &r.trades[0];
    assert_eq!(buy.signal_date, "2025-02-02");
    assert_eq!(buy.date, "2025-02-04");
    assert_eq!(buy.side, Side::Buy);
    // 0.0009 BTC would cost 5128.70 including fees, over the 5000 cap.
    assert_eq!(buy.quantity, decimal("0.0008"));
    assert_eq!(buy.open, decimal("5600123.45"));
    assert_eq!(buy.fill, decimal("5656124.6845"));
    assert_eq!(buy.gross, decimal("4524.90"));
    assert_eq!(buy.fee, decimal("33.94"));
    assert_eq!(buy.slippage, decimal("44.80"));
    assert_eq!(r.equity[2].cash, decimal("5441.16"));
    assert_eq!(r.equity[2].equity, decimal("9895.47"));
    let sell = &r.trades[1];
    assert_eq!(sell.side, Side::Sell);
    assert_eq!(sell.signal_date, "2025-02-04");
    assert_eq!(sell.date, "2025-02-05");
    assert_eq!(sell.quantity, buy.quantity);
    assert_eq!(sell.fill, decimal("5643122.2056"));
    assert_eq!(sell.gross, decimal("4514.49"));
    assert_eq!(sell.fee, decimal("33.86"));
    assert_eq!(sell.slippage, decimal("45.60"));
    assert_eq!(r.turnover, decimal("9039.39"));
    assert_eq!(r.fees, decimal("67.80"));
    assert_eq!(r.slippage, decimal("90.40"));
    assert_eq!(r.ending_cash, decimal("9921.79"));
    assert_eq!(r.ending_equity, r.ending_cash);
    assert_eq!(r.ending_quantity, decimal("0"));
    assert_eq!(r.pending_side, Some(Side::Buy));
    assert_eq!(r.closed_trades, 1);
    assert_eq!(r.winning_trades, 0);
    assert_eq!(r.exposure_pct, 25.0);
    assert!((r.return_pct + 0.7821).abs() < 1e-12);
    assert!((r.max_drawdown_pct - 1.0453).abs() < 1e-12);
    Ok(())
}

#[test]
fn btc_is_a_quote_currency_not_inr_or_usd() -> Result<()> {
    let market = history("ETH/BTC", &[(1, "0.025", "0.028"), (2, "0.03", "0.031")]);
    let cfg = config("BTC", "0.1", 8, "0.001");
    let report = simulate(&market, Strategy::BuyAndHold, &cfg)?;
    assert_eq!(report.base, "ETH");
    assert_eq!(report.quote, "BTC");
    assert_eq!(report.result, report.buy_and_hold);
    assert_eq!(report.excess_return_pp, 0.0);
    let r = &report.result;
    assert_eq!(r.trades.len(), 1);
    assert_eq!(r.ending_quantity, decimal("3.333"));
    assert_eq!(r.ending_cash, decimal("0.00001"));
    assert_eq!(r.ending_equity, decimal("0.103333"));
    assert_eq!(r.closed_trades, 0);
    assert_eq!(r.turnover, decimal("0.09999"));
    let json = serde_json::to_value(&report)?;
    assert_eq!(json["result"]["ending_quantity"], "3.333");
    assert_eq!(json["result"]["ending_equity"], "0.103333");
    assert!(!json.to_string().contains("paise"));
    assert!(!json.to_string().contains("shares"));
    Ok(())
}

#[test]
fn adverse_price_rounding_and_per_leg_fees_reach_one_atom() -> Result<()> {
    let market = history(
        "A/B",
        &[
            (1, "0.9", "0.9"),
            (2, "1", "1.1"),
            (3, "1.00000001", "1"),
            (4, "1.00000001", "1"),
        ],
    );
    let mut cfg = config("B", "1.5", 8, "1");
    cfg.slippage_bps = 1;
    cfg.fee_bps = 1;
    let report = simulate(&market, MOMENTUM, &cfg)?;
    let [buy, sell] = report.result.trades.as_slice() else {
        panic!("expected two fills")
    };
    assert_eq!(buy.fill, decimal("1.00010002"));
    assert_eq!(buy.fee, decimal("0.00010002"));
    assert_eq!(sell.fill, decimal("0.9999"));
    assert_eq!(sell.fee, decimal("0.00009999"));
    assert_eq!(report.result.ending_cash, decimal("1.49959997"));
    Ok(())
}

#[test]
fn fill_size_never_uses_same_day_close_range_volume_or_later_data() -> Result<()> {
    let cfg = config("USDT", "100", 6, "0.00000001");
    let a = history("BTC/USDT", &[(1, "60000", "61000"), (2, "65000", "70000")]);
    let mut b = history(
        "BTC/USDT",
        &[
            (1, "60000", "61000"),
            (2, "65000", "40000"),
            (3, "40000", "50000"),
        ],
    );
    b.bars[1].volume = decimal("0");
    let first = simulate(&a, Strategy::BuyAndHold, &cfg)?;
    let later = simulate(&b, Strategy::BuyAndHold, &cfg)?;
    assert_eq!(first.result.trades, later.result.trades);
    assert_eq!(first.result.trades[0].quantity, decimal("0.00153846"));
    assert_ne!(first.result.ending_equity, later.result.ending_equity);
    assert_eq!(first.result.ending_quantity, later.result.ending_quantity);
    Ok(())
}

#[test]
fn valid_but_unaffordable_lots_do_not_generate_dust_or_debt() -> Result<()> {
    let bars = history(
        "BTC/INR",
        &[(1, "6000000", "6000000"), (2, "6000000", "6000000")],
    );
    let mut cfg = config("INR", "600", 2, "0.0001");
    let exact = simulate(&bars, Strategy::BuyAndHold, &cfg)?;
    assert_eq!(exact.result.ending_quantity, decimal("0.0001"));
    assert_eq!(exact.result.ending_cash, decimal("0"));
    cfg.fee_bps = 1;
    let short = simulate(&bars, Strategy::BuyAndHold, &cfg)?;
    assert_eq!(short.result.skipped_entries, 1);
    assert_eq!(short.result.ending_quantity, decimal("0"));
    assert_eq!(short.result.ending_equity, decimal("600"));
    assert!(short.result.trades.is_empty());
    Ok(())
}

#[test]
fn all_presets_use_fractional_sizes_and_the_same_benchmark() -> Result<()> {
    let markets = read_csv(DEMO_CSV.as_bytes())?;
    for (series, mut cfg) in [
        (&markets[0], config("INR", "10000", 2, "0.00000001")),
        (&markets[1], config("USDT", "100", 6, "0.00000001")),
    ] {
        cfg.fee_bps = 10;
        cfg.slippage_bps = 15;
        let baseline = simulate(series, Strategy::BuyAndHold, &cfg)?;
        for strategy in Strategy::presets() {
            let report = simulate(series, strategy, &cfg)?;
            assert_eq!(report.buy_and_hold, baseline.result);
            assert_eq!(report.result.equity.len(), 90);
            assert_eq!(report.result, simulate(series, strategy, &cfg)?.result);
            assert!(report.result.return_pct.is_finite());
            assert!((0.0..=100.0).contains(&report.result.max_drawdown_pct));
            assert!(
                report
                    .result
                    .trades
                    .iter()
                    .all(|trade| trade.signal_date < trade.date
                        && trade.quantity.atoms() > 0
                        && trade.quantity < decimal("1"))
            );
        }
    }
    Ok(())
}

#[test]
fn rejects_wrong_denominations_bad_settings_and_unchecked_history() {
    let market = history("BTC/INR", &[(1, "100", "100"), (2, "100", "100")]);
    let cfg = config("INR", "100", 2, "0.0001");
    let bad = [
        config("USD", "100", 2, "0.0001"),
        config("INR", "100", 3, "0.0001"),
        config("INR", "100.001", 2, "0.0001"),
        config("INR", "0", 2, "0.0001"),
        config("INR", "100", 2, "0"),
        config("INR", "100", 2, "184467440737.09551616"),
        config("INR", "184467440737095516.16", 2, "1"),
        SimulationConfig {
            allocation_bps: 0,
            ..cfg.clone()
        },
        SimulationConfig {
            allocation_bps: 10_001,
            ..cfg.clone()
        },
        SimulationConfig {
            fee_bps: 10_000,
            ..cfg.clone()
        },
        SimulationConfig {
            slippage_bps: 10_000,
            ..cfg.clone()
        },
        SimulationConfig {
            quote_decimals: u8::MAX,
            ..cfg.clone()
        },
    ];
    for invalid in bad {
        assert!(
            simulate(&market, Strategy::BuyAndHold, &invalid).is_err(),
            "{invalid:?}"
        );
    }
    assert!(simulate(&market, MOMENTUM, &cfg).is_err());
    let mut altered = market.clone();
    altered.interval = "1h".into();
    assert!(simulate(&altered, Strategy::BuyAndHold, &cfg).is_err());
    let mut altered = market.clone();
    altered.bars[0].missing_before = 1;
    assert!(simulate(&altered, Strategy::BuyAndHold, &cfg).is_err());
    let mut altered = market.clone();
    altered.source.clear();
    assert!(simulate(&altered, Strategy::BuyAndHold, &cfg).is_err());
    let usd = history("BTC/USDT", &[(1, "100", "100"), (2, "100", "100")]);
    assert!(
        simulate(
            &usd,
            Strategy::BuyAndHold,
            &config("USD", "100", 2, "0.0001")
        )
        .is_err()
    );
}

#[test]
fn rejects_range_errors_instead_of_saturating_or_wrapping() -> Result<()> {
    let max = "184467440737.09551615";
    let cfg = config("USD", max, 8, "0.00000001");
    let flat = history("BTC/USD", &[(1, "1", "1"), (2, "1", "1")]);
    assert_eq!(
        simulate(&flat, Strategy::BuyAndHold, &cfg)?
            .result
            .ending_quantity,
        decimal(max)
    );
    for bars in [
        history("BTC/USD", &[(1, "1", "1"), (2, "1", "2")]),
        history("BTC/USD", &[(1, "1", "1"), (2, "0.00000001", "1")]),
        history(
            "BTC/USD",
            &[(1, "1", "1"), (2, "1", "92233720368.54775808")],
        ),
    ] {
        assert!(simulate(&bars, Strategy::BuyAndHold, &cfg).is_err());
    }
    let mut huge_volume = flat;
    huge_volume.bars[0].volume = decimal("184467440737.09551616");
    assert!(simulate(&huge_volume, Strategy::BuyAndHold, &cfg).is_err());
    let tiny = history(
        "BTC/USD",
        &[
            (1, "1", "1"),
            (2, "1", "2"),
            (3, "1", "1"),
            (4, "0.00000001", "1"),
        ],
    );
    let mut cfg = config("USD", "1", 8, "0.0001");
    cfg.slippage_bps = 1;
    assert!(simulate(&tiny, MOMENTUM, &cfg).is_err());
    Ok(())
}
