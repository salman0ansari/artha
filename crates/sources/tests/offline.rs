//! Invented records only. No downloaded market data or credentials.
use artha_sources::{DailyRequest, Error, parse_amfi, parse_upstox, read_amfi, read_upstox};
use sha2::{Digest, Sha256};

const HEADER: &str = "Scheme Code;ISIN Div Payout/ ISIN Growth;ISIN Div Reinvestment;Scheme Name;Plan;Option;Net Asset Value;Date";
const ROW: &str = "999001;INZ000000000;-;Example Fund;Direct;Growth;11.234500;29-Feb-2024";
const DAILY: &str = r#"["2024-02-29T00:00:00+05:30",11.29,11.5,11,11.11,100,0]"#;

fn request() -> DailyRequest {
    DailyRequest::new(
        "nse:example",
        "NSE_EQ|INZ000000000",
        "2024-02-28",
        "2024-02-29",
    )
    .unwrap()
}

fn success(rows: &str) -> Vec<u8> {
    format!(r#"{{"status":"success","data":{{"candles":[{rows}]}}}}"#).into_bytes()
}

#[test]
fn documented_local_examples_read_as_regular_files() {
    let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let nav = read_amfi(fixtures.join("synthetic-nav.txt")).unwrap();
    assert_eq!(nav.rows.len(), 2);
    assert_eq!(nav.rows[0].nav_inr.as_deref(), Some("11.234500"));
    assert_eq!(nav.rows[1].nav_inr, None);
    let history = read_upstox(fixtures.join("synthetic-days.json"), &request()).unwrap();
    assert_eq!(history.rows.len(), 2);
    assert_eq!(history.rows[0].close_paise, 1124);
    assert_eq!(history.rows[1].close_paise, 1111);
}

#[test]
fn missing_nav_is_neither_zero_nor_an_omitted_scheme() {
    for absent in ["", "-", "NA", "N.A.", "N/A"] {
        let raw = format!("{HEADER}\n{}", ROW.replace("11.234500", absent));
        let batch = parse_amfi(raw.as_bytes()).unwrap();
        assert_eq!(batch.rows.len(), 1);
        assert_eq!(batch.rows[0].date, "2024-02-29");
        assert_eq!(batch.rows[0].nav_inr, None);
    }
}

#[test]
fn current_nav_preserves_writer_precision_plan_and_per_row_dates() {
    let raw = format!(
        "\u{feff}{HEADER}\r\n\r\nOpen Ended Schemes(Test)\r\n\r\n123 Example Mutual Fund\r\n{ROW}\r\n999002;-;-;Example Income Fund;Regular;Income;NA;28-Feb-2024\r\n"
    );
    let batch = parse_amfi(raw.as_bytes()).unwrap();
    assert_eq!(batch.rows.len(), 2);
    let first = &batch.rows[0];
    assert_eq!(first.scheme_code, "999001");
    assert_eq!(first.nav_inr.as_deref(), Some("11.234500"));
    assert_eq!(first.date, "2024-02-29");
    assert_eq!(first.isin_growth_or_payout.as_deref(), Some("INZ000000000"));
    assert!(first.isin_reinvestment.is_none());
    assert_eq!(first.option.as_deref(), Some("Growth"));
    assert_eq!(first.plan.as_deref(), Some("Direct"));
    assert_eq!(batch.rows[1].date, "2024-02-28");
    assert_eq!(batch.rows[1].nav_inr, None);
    let digest = format!("{:x}", Sha256::digest(raw.as_bytes()));
    assert_eq!(batch.source, format!("amfi-nav-local:sha256:{digest}"));
    assert_eq!(batch.sha256, digest);
}

#[test]
fn older_six_column_nav_never_invents_plan_or_option() {
    let raw = format!(
        "{}\n{}",
        HEADER.replace("Plan;Option;", ""),
        ROW.replace("Direct;Growth;11.234500", "0.0000")
    );
    let nav = parse_amfi(raw.as_bytes()).unwrap().rows.remove(0);
    assert_eq!(nav.nav_inr.as_deref(), Some("0.0000"));
    assert_eq!(nav.plan, None);
    assert_eq!(nav.option, None);
}

#[test]
fn reject_partial_or_ambiguous_nav_batch_without_echoing_fields() {
    assert_eq!(parse_amfi(b"unrecognized"), Err(Error::Header));
    assert_eq!(parse_amfi(HEADER.as_bytes()), Err(Error::Empty));
    assert_eq!(parse_amfi(&[0xff]), Err(Error::Header));
    for invalid in [
        ROW.to_owned(),
        ROW.replace("999001", "999002").replace("Feb", "Foo"),
        ROW.replace(';', ","),
        ROW.replace("11.234500", "1e2"),
        ROW.replace("Example", "secret\u{0000}"),
        ROW.replace("Growth;", ""),
    ] {
        let raw = format!("{HEADER}\n{ROW}\n{invalid}");
        assert_eq!(parse_amfi(raw.as_bytes()), Err(Error::Nav(3)));
    }
}

#[test]
fn bounded_local_files_and_direct_parsers() {
    assert_eq!(read_amfi(env!("CARGO_MANIFEST_DIR")), Err(Error::File));
    assert_eq!(
        read_upstox("never-created-private-input/path", &request()),
        Err(Error::File)
    );
    assert_eq!(
        parse_amfi(&vec![0; 16 * 1024 * 1024 + 1]),
        Err(Error::TooLarge)
    );
    assert_eq!(
        parse_upstox(&vec![0; 512 * 1024 + 1], &request()),
        Err(Error::TooLarge)
    );
}

#[test]
fn caller_supplied_mapping_has_a_bounded_equity_scope() {
    let valid = "NSE_EQ|INZ000000000";
    for key in [
        "NSE_INDEX|EXAMPLE",
        "BSE_EQ|INZ000000000",
        "NSE_EQ|INZ00000/000",
        "NSE_EQ|INZ000000000?token=unsafe",
        "NSE_EQ|INZ000000000#unsafe",
        "NSE_EQ|INZ00000000a",
        "NSE_EQ|INZ0000%2F00",
        "NSE_EQ|short",
    ] {
        assert!(DailyRequest::new("NSE:EXAMPLE", key, "2024-02-28", "2024-02-29").is_err());
    }
    for (start, end) in [
        ("2024-01-01", "2025-01-01"),
        ("2024-01-01", "2023-01-01"),
        ("2024-02-30", "2024-03-01"),
        ("2024-01-01", "2024-01-1"),
    ] {
        assert!(DailyRequest::new("NSE:EXAMPLE", valid, start, end).is_err());
    }
    assert!(
        DailyRequest::new(
            "BSE:900001",
            "BSE_EQ|INZ000000000",
            "2024-01-01",
            "2024-12-31"
        )
        .is_ok()
    );
}

#[test]
fn local_daily_candles_sort_on_ist_date_and_convert_decimal_tokens_exactly() {
    let raw = success(&format!("{DAILY},{}", DAILY.replace("29T", "28T")));
    let batch = parse_upstox(&raw, &request()).unwrap();
    assert_eq!(batch.rows.len(), 2);
    let first = &batch.rows[0];
    assert_eq!(first.instrument, "NSE:EXAMPLE");
    assert_eq!(first.date, "2024-02-28");
    assert_eq!(
        (
            first.open_paise,
            first.high_paise,
            first.low_paise,
            first.close_paise,
            first.volume
        ),
        (1129, 1150, 1100, 1111, 100)
    );
    assert_eq!(batch.rows[1].date, "2024-02-29");
    assert!(
        batch
            .source
            .starts_with("upstox-local:NSE_EQ|INZ000000000:days/1:2024-02-28:2024-02-29:sha256:")
    );
    assert_eq!(batch.sha256, format!("{:x}", Sha256::digest(raw)));
}

#[test]
fn reject_non_daily_invalid_or_ambiguous_history_in_full() {
    assert_eq!(parse_upstox(&success(""), &request()), Err(Error::Empty));
    assert_eq!(
        parse_upstox(&success(&format!("{DAILY},{DAILY}")), &request()),
        Err(Error::Candle(2))
    );
    for (before, after) in [
        ("29T", "26T"),
        ("T00", "T09"),
        ("+05:30", "Z"),
        ("11.29", "11.2901"),
        ("11.29", "\"11.29\""),
        ("11.29", "12"),
        ("11.29", "1e1"),
        (",100,", ",-1,"),
        (",100,", ",12.5,"),
        (",100,", ",18446744073709551615,"),
        (",0]", "]"),
    ] {
        assert!(parse_upstox(&success(&DAILY.replace(before, after)), &request()).is_err());
    }
    let raw = br#"{"status":"error","message":"private","data":{"candles":[]}}"#;
    assert_eq!(parse_upstox(raw, &request()), Err(Error::Response));
}
