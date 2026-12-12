use artha_analytics::{ScreenFilter, ScreenQuery, screen, screen_query};
use artha_domain::Bar;

fn series(prices: impl IntoIterator<Item = i64>) -> Vec<Bar> {
    prices
        .into_iter()
        .enumerate()
        .map(|(i, p)| Bar {
            instrument: "NSE:TEST".into(),
            date: format!("2025-{:02}-{:02}", 1 + i / 28, 1 + i % 28),
            open_paise: p,
            high_paise: p,
            low_paise: p,
            close_paise: p,
            volume: 1000 + i as u64,
        })
        .collect()
}

fn passes(bars: &[Bar], text: &str) -> bool {
    let query = ScreenQuery::parse(text).unwrap();
    !screen_query(bars, &ScreenFilter::default(), &query)
        .unwrap()
        .is_empty()
}

#[test]
fn field_comparisons_use_session_returns_and_rupees() {
    let bars = series(100..150);
    assert!(passes(
        &bars,
        "  ClOsE=1.49\tAND\nclose>sma20   and SMA20 > sma50
        AND RSI14 >= 100 AND volume<=1049 AND volume != 1048
        AND return1_pct<return5_pct AND return5_pct<return20_pct "
    ));
    assert!(!passes(&bars, "close > 1.49"));
    assert!(!passes(&bars, "sma20 = 1.40"));
    assert!(!passes(&bars, "close > sma20 AND rsi14 < 100"));
    let falling = series([400, 395]);
    assert!(passes(&falling, "return1_pct = -1.25 AND close>=3.95"));
    assert!(!passes(&falling, "return1_pct != -1.25"));
}

#[test]
fn missing_values_never_pass_even_for_not_equal() {
    let short = series([100]);
    for text in [
        "close != sma20",
        "sma50 != 1",
        "rsi14 != 0",
        "return1_pct != 0",
    ] {
        assert!(!passes(&short, text), "{text}");
    }
    let flat = series([500; 20]);
    assert!(passes(&flat, "close = sma20 AND return1_pct = 0"));
    assert!(!passes(&flat, "rsi14 != 50"));
    assert!(!passes(&flat, "return1_pct != return20_pct"));
}

#[test]
fn integer_precision_survives_large_prices_and_sub_paisa_sma_differences() {
    let mut prices = [i64::MAX; 50];
    prices[0] -= 1;
    let mut bars = series(prices);
    bars[49].volume = i64::MAX as u64;
    assert!(passes(
        &bars,
        "close = 92233720368547758.07 AND close > 92233720368547758.06
        AND close = sma20 AND sma20 > sma50 AND volume > 9223372036854775806"
    ));
    assert!(!passes(&bars, "volume = 9223372036854775806"));
    assert!(!passes(&bars, "sma50 = close"));
}

#[test]
fn query_and_flags_compose_per_instrument_and_preserve_input_checks() {
    let mut bars = series(100..150);
    let mut other = series(200..220);
    for bar in &mut other {
        bar.instrument = "BSE:900000".into();
    }
    bars.extend(other);
    bars.reverse();
    let filter = ScreenFilter::default();
    assert_eq!(
        screen_query(&bars, &filter, &ScreenQuery::default()).unwrap(),
        screen(&bars, &filter).unwrap()
    );
    let query = ScreenQuery::parse("close > 2 AND close > sma20").unwrap();
    let matches = screen_query(&bars, &filter, &query).unwrap();
    assert_eq!(matches.len(), 1);
    assert_eq!(matches[0].instrument, "BSE:900000");
    assert_eq!(matches[0].latest.date, "2025-01-20");
    let filter = ScreenFilter {
        min_volume: Some(1020),
        ..filter
    };
    assert!(screen_query(&bars, &filter, &query).unwrap().is_empty());
    bars.push(bars[0].clone());
    assert!(screen_query(&bars, &filter, &query).is_err());
    let invalid = ScreenFilter {
        max_rsi: Some(-1.0),
        ..filter
    };
    assert!(invalid.validate().is_err());
    assert!(screen_query(&[], &invalid, &query).is_err());
}

#[test]
fn limits_apply_before_whitespace_normalization() {
    let at_limit = format!("{:512}", "volume = 0");
    assert!(ScreenQuery::parse(&at_limit).is_ok());
    assert!(ScreenQuery::parse(&(at_limit + " ")).is_err());
    assert!(ScreenQuery::parse(&["close >= 0"; 12].join(" AND ")).is_ok());
    assert!(ScreenQuery::parse(&["close >= 0"; 13].join(" AND ")).is_err());
    assert!(ScreenQuery::parse(&format!("return1_pct > {}", "9".repeat(400))).is_err());
}

#[test]
fn parser_rejects_bad_units_malformed_numbers_and_out_of_grammar_terms() {
    for bad in [
        "",
        "  ",
        "close",
        "> 10",
        "1 = 1",
        "close >= ",
        "close ! 2",
        "close == 2",
        "close <> 2",
        "close ≥ 2",
        "close > 1 OR volume = 2",
        "close>1 AND",
        "AND close>1",
        "close>1 and and close<2",
        "close>1and volume>2",
        "close>1; select 2",
        "close>1 --",
        "close>1\0",
        "(close>1)",
        "volume>=2+3",
        "close > volume",
        "rsi14 > return1_pct",
        "return5_pct > sma20",
        "volume > rsi14",
        "bad > 1",
        "close>1.234",
        "close>92233720368547758.08",
        "close>-1",
        "volume = 1.0",
        "volume = -1",
        "volume = 9223372036854775808",
        "rsi14 = -0.01",
        "rsi14 = 100.01",
        "rsi14 = NaN",
        "return1_pct = Infinity",
        "return5_pct = 1e1",
        "return5_pct = +1",
        "return5_pct = 1.",
        "return5_pct = .1",
        "return20_pct = 0.000000001",
        "return20_pct = --2",
        "return20_pct = 1.2.3",
    ] {
        assert!(ScreenQuery::parse(bad).is_err(), "accepted {bad:?}");
    }
}
