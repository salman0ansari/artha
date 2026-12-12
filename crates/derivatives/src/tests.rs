use super::*;
use std::io::Write;
use tempfile::NamedTempFile;

const FIXTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/options.csv");
const DAY: &str = "2025-08-15";
const ROW: &str =
    "NSE:ALPHA,2025-08-15,2025-08-15,100,2026-08-15,100,call,,,10.45,123,21,Synthetic";

fn near(actual: f64, expected: f64) {
    assert!((actual - expected).abs() < 1e-9, "{actual} != {expected}");
}

fn query(rows: &str) -> Result<Chain> {
    let mut file = NamedTempFile::new()?;
    write!(file, "\u{feff}{CSV_HEADER}\r\n{rows}\r\n")?;
    option_chain(file.path(), "NSE:ALPHA", DAY, 0.0, 0.0)
}

fn contract(row: &str) -> Contract {
    let mut chain = query(row).unwrap();
    let row = chain.rows.pop().unwrap();
    row.call.or(row.put).unwrap()
}

fn unavailable(row: &str, reason: Reason) {
    let c = contract(row);
    assert_eq!(c.reason, Some(reason), "{row}");
    assert!(c.model.is_none());
}

// Full-precision premiums here test the inverse and sensitivities independently
// of CSV tick rounding. Benchmarks computed separately using a normal CDF.
#[test]
fn black_scholes_at_the_money_reference() {
    let rates = model::Rates {
        risk_free: 0.05,
        dividend: 0.0,
    };
    let c = model::solve(Side::Call, 100.0, 100.0, 365, rates, 10.450583572185565).unwrap();
    let p = model::solve(Side::Put, 100.0, 100.0, 365, rates, 5.573526022256971).unwrap();
    for g in [c, p] {
        near(g.iv_pct, 20.0);
        near(g.gamma, 0.018762017345846895);
        near(g.vega_per_pct, 0.3752403469169379);
    }
    near(c.delta, 0.6368306511756191);
    near(c.theta_per_day, -0.01757267820941972);
    near(c.rho_per_pct, 0.5323248154537634);
    near(p.delta, -0.3631693488243809);
    near(p.theta_per_day, -0.004542138147766099);
    near(p.rho_per_pct, -0.4189046090469506);
}

#[test]
fn dividend_yield_and_short_tenor_reference() {
    let rates = model::Rates {
        risk_free: 0.054,
        dividend: 0.018,
    };
    let p = model::solve(Side::Put, 92.0, 105.0, 91, rates, 13.986811490850158).unwrap();
    near(p.iv_pct, 32.1);
    near(p.delta, -0.7510506612391428);
    near(p.gamma, 0.021250119249010536);
    near(p.theta_per_day, -0.01650345622007639);
    near(p.vega_per_pct, 0.1439430121466415);
    near(p.rho_per_pct, -0.20713961593319088);
}

#[test]
fn dated_chain_is_paired_sorted_and_never_looks_ahead() {
    let chain = option_chain(FIXTURE, " nse:alpha ", DAY, 5.0, 0.0).unwrap();
    let rows = &chain.rows;
    assert_eq!(chain.instrument, "NSE:ALPHA");
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].expiry, "2025-09-30");
    assert!(rows[0].put.is_none());
    assert_eq!(
        rows[0].call.as_ref().unwrap().reason,
        Some(Reason::StaleSpot)
    );
    assert_eq!(rows[1].strike_paise, 9000);
    assert_eq!(
        rows[1].call.as_ref().unwrap().reason,
        Some(Reason::BelowLowerBound)
    );
    assert_eq!(
        rows[1].put.as_ref().unwrap().reason,
        Some(Reason::WideSpread)
    );
    assert_eq!(rows[2].strike_paise, 10000);
    let c = rows[2].call.as_ref().unwrap();
    assert_eq!(c.observed_on, DAY);
    assert_eq!(c.open_interest, Some(1200));
    assert_eq!(c.volume, Some(42));
    assert_eq!(c.source, "Synthetic daily options");
    assert!(c.reason.is_none());
    let g = c.model.unwrap();
    near(g.iv_pct, 19.998_444_801_094_38);
    near(g.premium_inr, 10.45);
    assert_eq!(g.days_to_expiry, 365);
    near(
        rows[2].put.as_ref().unwrap().model.unwrap().iv_pct,
        19.99060318060324,
    );
    assert_eq!(rows[3].strike_paise, 11000);
    assert_eq!(
        rows[3].call.as_ref().unwrap().reason,
        Some(Reason::StaleQuote)
    );
    assert_eq!(
        rows[3].put.as_ref().unwrap().reason,
        Some(Reason::MissingPremium)
    );
    let json = serde_json::to_value(&chain).unwrap();
    assert_eq!(json["rows"][1]["put"]["reason"], "wide_spread");
    assert!(json["rows"][1]["put"]["model"].is_null());
    assert_eq!(json["risk_free_pct"], 5.0);
    assert_eq!(json["dividend_pct"], 0.0);
    let prior = option_chain(FIXTURE, "NSE:ALPHA", "2025-08-13", 5.0, 0.0).unwrap();
    assert!(prior.rows.is_empty());
    let bse = option_chain(FIXTURE, "bse:900001", DAY, 5.0, 0.0).unwrap();
    assert_eq!(bse.rows.len(), 1);
    assert!(bse.rows[0].put.as_ref().unwrap().model.is_some());
}

#[test]
fn half_paise_midpoint_and_count_absence_are_preserved() {
    let row = ROW.replace(
        ",,,10.45,123,21,Synthetic",
        ",10.44,10.45,,0,,\"Synthetic, \"\"EOD\"\"\"",
    );
    let c = contract(&row);
    near(c.model.unwrap().premium_inr, 10.445);
    assert_eq!(c.open_interest, Some(0));
    assert_eq!(c.volume, None);
    assert_eq!(c.source, "Synthetic, \"EOD\"");
    let threshold = contract(&ROW.replace(",,,10.45,", ",9,11,,"));
    near(threshold.model.unwrap().premium_inr, 10.0);
    let leap = ROW
        .replace("2025-08-15", "2024-01-01")
        .replace("2026-08-15", "2025-01-01");
    let mut file = NamedTempFile::new().unwrap();
    write!(file, "{CSV_HEADER}\n{leap}").unwrap();
    let chain = option_chain(file.path(), "NSE:ALPHA", "2024-01-01", 5.0, 0.0).unwrap();
    assert_eq!(
        chain.rows[0]
            .call
            .as_ref()
            .unwrap()
            .model
            .unwrap()
            .days_to_expiry,
        366
    );
}

#[test]
fn incomplete_bad_or_illiquid_quotes_have_no_model() {
    for (book, reason) in [
        (",10.45,,,", Reason::MissingPremium),
        (",0,10,,", Reason::NonPositivePremium),
        (",,,0,", Reason::NonPositivePremium),
        (",10.5,10.4,,", Reason::CrossedMarket),
        (",9,11.01,,", Reason::WideSpread),
    ] {
        unavailable(&ROW.replace(",,,10.45,", book), reason);
    }
    unavailable(
        &ROW.replace("2025-08-15,100,", "2025-08-15,,"),
        Reason::MissingSpot,
    );
    unavailable(
        &ROW.replace("2025-08-15,100,", ",100,"),
        Reason::MissingSpot,
    );
    unavailable(
        &ROW.replace(",100,call", ",0,call"),
        Reason::NonPositiveUnderlyingOrStrike,
    );
    unavailable(&ROW.replace("2026-08-15", DAY), Reason::ExpiredOrSameDay);
    unavailable(
        &ROW.replace("2026-08-15", "2025-08-10"),
        Reason::ExpiredOrSameDay,
    );
}

#[test]
fn bounds_and_domain_do_not_return_synthetic_zero_or_clipped_iv() {
    for (replacement, reason) in [
        ("80,call,,,19", Reason::BelowLowerBound),
        ("80,call,,,20", Reason::AtLowerBound),
        ("120,put,,,19", Reason::BelowLowerBound),
        ("120,put,,,120", Reason::AtOrAboveUpperBound),
        ("100,call,,,100.01", Reason::AtOrAboveUpperBound),
        ("100,call,,,99.99", Reason::VolatilityOutOfRange),
        ("92233720368547758.07,call,,,1", Reason::ModelDomain),
    ] {
        unavailable(&ROW.replace("100,call,,,10.45", replacement), reason);
    }
    unavailable(
        &ROW.replace("2026-08-15", "2100-08-15"),
        Reason::ModelDomain,
    );
}

#[test]
fn malformed_or_ambiguous_input_is_rejected_even_outside_the_selection() {
    for bad in [
        ROW.replace("NSE:ALPHA", "BSE:1"),
        ROW.replace("2026-08-15", "2026-02-29"),
        ROW.replace("2025-08-15,100,", "2025-08-16,100,"),
        ROW.replace("call", "future"),
        ROW.replace(",,,10.45", ",10,11,10.45"),
        ROW.replace("10.45", "NaN"),
        ROW.replace("10.45", "1.234"),
        ROW.replace("10.45", "-5"),
        ROW.replace("123", "18446744073709551616"),
        ROW.replace("123", "+1"),
        ROW.replace("Synthetic", ""),
        ROW.replace("Synthetic", "Synthetic,extra"),
        ROW.replace("Synthetic", "\"broken"),
        ROW.replace("Synthetic", "A\u{1b}"),
        ROW.replace("Synthetic", &"a".repeat(4096)),
        ROW.replace("ALPHA", "alpha").replace("call", "CE"),
        ROW.replace("call", "put").replace(",100,2026", ",101,2026"),
        ROW.replace("2025-08-15", "2025-12-01")
            .replace("10.45", "bad"),
    ] {
        let err = query(&format!("{ROW}\n{bad}")).unwrap_err();
        assert!(err.to_string().contains("line 3"), "{err:#}");
    }
}

#[test]
fn explicit_rates_dates_and_file_bounds_are_checked() {
    for (r, q) in [
        (f64::NAN, 0.0),
        (101.0, 0.0),
        (-101.0, 0.0),
        (5.0, f64::INFINITY),
        (5.0, -1.0),
    ] {
        assert!(option_chain(FIXTURE, "NSE:ALPHA", DAY, r, q).is_err());
    }
    assert!(option_chain(FIXTURE, "NSE:ALPHA", "2025-2-1", 5.0, 0.0).is_err());
    assert!(option_chain(".", "BSE:900001", DAY, 5.0, 0.0).is_err());
    let mut file = NamedTempFile::new().unwrap();
    writeln!(file, "{CSV_HEADER}").unwrap();
    assert!(option_chain(file.path(), "NSE:A", DAY, 0.0, 0.0).is_err());
    file.write_all(&[0xff]).unwrap();
    assert!(option_chain(file.path(), "NSE:A", DAY, 0.0, 0.0).is_err());
    file.as_file().set_len(8 * 1024 * 1024 + 1).unwrap();
    let err = option_chain(file.path(), "NSE:A", DAY, 0.0, 0.0).unwrap_err();
    assert!(err.to_string().contains("8 MiB"));
}
