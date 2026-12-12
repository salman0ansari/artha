//! Entirely invented records. No exchange payload or network request.
use artha_domain::format_inr;
use artha_sources::{Error, parse_nse_udiff, read_nse_udiff};
use sha2::{Digest, Sha256};
use std::path::Path;

const FILE: &str = include_str!("fixtures/synthetic-nse-udiff.csv");

fn header() -> &'static str {
    FILE.lines().next().unwrap()
}

// A single EQ record without quoted commas, for one-column mutations.
fn alpha() -> &'static str {
    FILE.lines().last().unwrap()
}

fn replace_field(record: &str, column: &str, value: &str) -> String {
    let mut values: Vec<_> = record.split(',').collect();
    assert_eq!(values.len(), 34);
    let index = header().split(',').position(|s| s == column).unwrap();
    values[index] = value;
    values.join(",")
}

fn csv(records: &[&str]) -> String {
    format!("{}\n{}", header(), records.join("\n"))
}

#[test]
fn file_reader_reports_exact_ohlcv_exclusions_and_provenance() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/synthetic-nse-udiff.csv");
    let snapshot = read_nse_udiff(file).unwrap();
    assert_eq!(snapshot, parse_nse_udiff(FILE.as_bytes()).unwrap());
    assert_eq!(snapshot.trade_date, "2025-01-02");
    assert_eq!((snapshot.skipped_non_eq, snapshot.skipped_untraded), (1, 1));
    let batch = &snapshot.batch;
    assert_eq!(batch.rows.len(), 2);
    let first = &batch.rows[0];
    assert_eq!(first.instrument, "NSE:ALPHA");
    assert_eq!(first.date, snapshot.trade_date);
    assert_eq!(
        (
            first.open_paise,
            first.high_paise,
            first.low_paise,
            first.close_paise,
            first.volume
        ),
        (10000, 10250, 9995, 10125, 250)
    );
    assert_eq!(batch.rows[1].instrument, "NSE:Z&Z");
    assert_eq!(
        (batch.rows[1].close_paise, batch.rows[1].volume),
        (2060, 40)
    );
    let sha = format!("{:x}", Sha256::digest(FILE.as_bytes()));
    assert_eq!(batch.sha256, sha);
    assert_eq!(
        batch.source,
        format!("nse-udiff-local:CM:EQ:2025-01-02:sha256:{sha}")
    );

    let json = serde_json::to_value(&snapshot).unwrap();
    assert_eq!(json["trade_date"], "2025-01-02");
    assert_eq!(json["source"], batch.source);
    assert_eq!(json["sha256"], batch.sha256);
    assert_eq!(json["rows"][0]["close_paise"], 10125);
    assert!(json.get("batch").is_none());
}

#[test]
fn digest_covers_excluded_rows_and_original_encoding_not_just_bars() {
    let original = parse_nse_udiff(FILE.as_bytes()).unwrap();
    for input in [
        FILE.replace("Synthetic Alternate", "Excluded"),
        FILE.replace("T0,", "BE,"),
        format!("\u{feff}{}", FILE.replace('\n', "\r\n")),
        FILE.trim_end().to_owned(),
        FILE.replace(",ALPHA,EQ,", ",\"ALPHA\",\"EQ\","),
    ] {
        let changed = parse_nse_udiff(input.as_bytes()).unwrap();
        assert_eq!(original.batch.rows, changed.batch.rows);
        assert_ne!(original.batch.sha256, changed.batch.sha256);
        assert_eq!(
            changed.batch.sha256,
            format!("{:x}", Sha256::digest(input.as_bytes()))
        );
    }
}

#[test]
fn reject_archives_old_headers_header_drift_and_empty_results() {
    for raw in [
        &b""[..],
        b"PK\x03\x04",
        b"\x1f\x8b",
        b"SYMBOL,SERIES,OPEN",
        &FILE.as_bytes()[1..],
        &[0xff],
    ] {
        assert_eq!(parse_nse_udiff(raw), Err(Error::UdiffHeader));
    }
    for raw in [
        FILE.replacen("ClsPric", "LastPric", 1),
        FILE.replacen("TradDt,BizDt", "BizDt,TradDt", 1),
        FILE.replacen("Rsvd04", "Rsvd04,Added", 1),
        format!("\u{feff}\u{feff}{FILE}"),
    ] {
        assert_eq!(parse_nse_udiff(raw.as_bytes()), Err(Error::UdiffHeader));
    }
    assert_eq!(parse_nse_udiff(header().as_bytes()), Err(Error::Empty));
    let no_bars = csv(&[FILE.lines().nth(2).unwrap(), FILE.lines().nth(3).unwrap()]);
    assert_eq!(parse_nse_udiff(no_bars.as_bytes()), Err(Error::Empty));
}

#[test]
fn only_final_same_day_nse_cash_rows_even_if_the_series_would_be_excluded() {
    let alternate = FILE.lines().nth(2).unwrap();
    for (column, value) in [
        ("Sgmt", "FO"),
        ("Src", "BSE"),
        ("FinInstrmTp", "STF"),
        ("TradDt", "2025-01-03"),
        ("BizDt", "2025-01-01"),
        ("SsnId", "I1"),
        ("SsnId", "F2"),
        ("SsnId", ""),
        ("XpryDt", "2025-02-27"),
        ("FininstrmActlXpryDt", "2025-02-27"),
        ("StrkPric", "100"),
        ("OptnTp", "CE"),
        ("SctySrs", ""),
        ("SctySrs", "eq"),
    ] {
        let bad = csv(&[alpha(), &replace_field(alternate, column, value)]);
        assert!(
            matches!(parse_nse_udiff(bad.as_bytes()), Err(Error::Udiff(3, _))),
            "{column}"
        );
    }
    let mixed = csv(&[alternate, &alpha().replace("2025-01-02", "2025-01-03")]);
    assert!(matches!(
        parse_nse_udiff(mixed.as_bytes()),
        Err(Error::Udiff(3, _))
    ));
    for date in ["2025-02-29", "2025-1-02", "0000-01-01", "2025-01-02Z"] {
        assert!(parse_nse_udiff(FILE.replace("2025-01-02", date).as_bytes()).is_err());
    }
    assert!(parse_nse_udiff(FILE.replace("2025-01-02", "2024-02-29").as_bytes()).is_ok());
}

#[test]
fn reject_invalid_or_ambiguous_identity_including_untraded_eq() {
    for (column, value) in [
        ("FinInstrmId", "0"),
        ("FinInstrmId", "12345678901"),
        ("FinInstrmId", "1E3"),
        ("ISIN", "inZ000000001"),
        ("ISIN", "USZ000000001"),
        ("ISIN", "INZ00000000Z"),
        ("TckrSymb", "alpha"),
        ("TckrSymb", "BSE:123456"),
        ("TckrSymb", "A/B"),
        ("TckrSymb", "A B"),
        ("TckrSymb", ""),
        ("TckrSymb", "=ALPHA"),
    ] {
        let bad = csv(&[&replace_field(alpha(), column, value)]);
        assert!(
            matches!(parse_nse_udiff(bad.as_bytes()), Err(Error::Udiff(2, _))),
            "{column}"
        );
    }
    let untraded = FILE.lines().nth(3).unwrap();
    for (column, value) in [
        ("FinInstrmId", "099001"),
        ("ISIN", "INZ000000001"),
        ("TckrSymb", "ALPHA"),
    ] {
        let bad = csv(&[alpha(), &replace_field(untraded, column, value)]);
        assert_eq!(
            parse_nse_udiff(bad.as_bytes()),
            Err(Error::Udiff(3, "duplicate EQ symbol, token or ISIN"))
        );
    }
    let repeated = csv(&[alpha(), alpha()]);
    assert!(matches!(
        parse_nse_udiff(repeated.as_bytes()),
        Err(Error::Udiff(3, _))
    ));
}

#[test]
fn exact_paise_round_trip_including_values_beyond_binary_float_precision() {
    for paise in [1, 10, 101, 10_001, 9_007_199_254_740_993, i64::MAX] {
        let padded = format!("{}0000", format_inr(paise));
        let mut record = alpha().to_owned();
        for column in ["OpnPric", "HghPric", "LwPric", "ClsPric"] {
            record = replace_field(&record, column, &padded);
        }
        let snap = parse_nse_udiff(csv(&[&record]).as_bytes()).unwrap();
        let bar = &snap.batch.rows[0];
        assert_eq!(
            [
                bar.open_paise,
                bar.high_paise,
                bar.low_paise,
                bar.close_paise
            ],
            [paise; 4]
        );
    }
}

#[test]
fn never_round_or_silently_repair_bad_trades() {
    for bad in [
        "101.001",
        "101.000001",
        "101.0000000",
        "101.0 00",
        "101.",
        "101.2.0",
        "101e0",
        "92233720368547758.08",
        "+101",
        "-101",
        "",
        "0",
        "99",
        "103",
        "NaN",
    ] {
        let input = csv(&[&replace_field(alpha(), "ClsPric", bad)]);
        assert!(parse_nse_udiff(input.as_bytes()).is_err(), "{bad}");
    }
    for (column, value) in [
        ("TtlTradgVol", "0"),
        ("TtlTradgVol", "9223372036854775808"),
        ("TtlTradgVol", "3.5"),
        ("TtlTradgVol", "+10"),
        ("TtlTradgVol", "-3"),
        ("TtlNbOfTxsExctd", "0"),
        ("TtlNbOfTxsExctd", "1.0"),
        ("TtlNbOfTxsExctd", ""),
        ("OpnPric", "95"),
        ("LwPric", "0"),
        ("HghPric", "99.50"),
    ] {
        let input = csv(&[&replace_field(alpha(), column, value)]);
        assert!(parse_nse_udiff(input.as_bytes()).is_err(), "{column}");
    }
    let untraded = FILE.lines().nth(3).unwrap();
    let bogus = csv(&[alpha(), &replace_field(untraded, "OpnPric", "bad")]);
    assert!(parse_nse_udiff(bogus.as_bytes()).is_err());
    let empty_price = csv(&[alpha(), &replace_field(untraded, "OpnPric", "")]);
    assert_eq!(
        parse_nse_udiff(empty_price.as_bytes())
            .unwrap()
            .skipped_untraded,
        1
    );
}

#[test]
fn malformed_csv_never_returns_a_valid_prefix_or_echoes_private_fields() {
    let alternate = FILE.lines().nth(2).unwrap();
    for bad in [
        String::new(),
        header().to_owned(),
        format!("{alternate},"),
        alternate[..alternate.len() - 1].to_owned(),
        alternate.replace("Synthetic Alternate", "secret,extra"),
        alternate.replace("Synthetic Alternate", "secret\"quote"),
        alternate.replace("Synthetic Alternate", "\"secret\"tail"),
        alternate.replace("Synthetic Alternate", "\"secret"),
        alternate.replace("Synthetic Alternate", "\"secret\ncontinued\""),
        alternate.replace("Synthetic Alternate", "secret\0"),
        alternate.replace("Synthetic Alternate", "secret\r"),
        alternate.replace("Synthetic Alternate", "secret\t"),
        alternate.replace("Synthetic Alternate", "secret\u{202e}"),
    ] {
        let err = parse_nse_udiff(csv(&[alpha(), &bad, alpha()]).as_bytes()).unwrap_err();
        assert!(matches!(err, Error::Udiff(3, _)), "{bad:?}");
        assert!(!err.to_string().contains("secret"));
    }
}

#[test]
fn byte_record_and_line_bounds_include_excluded_rows() {
    assert_eq!(read_nse_udiff(env!("CARGO_MANIFEST_DIR")), Err(Error::File));
    assert_eq!(
        parse_nse_udiff(&vec![0; 16 * 1024 * 1024 + 1]),
        Err(Error::TooLarge)
    );

    let alternate = FILE.lines().nth(2).unwrap();
    let exact = format!("{alternate}{}", "x".repeat(4096 - alternate.len()));
    assert!(parse_nse_udiff(csv(&[alpha(), &exact]).as_bytes()).is_ok());
    assert_eq!(
        parse_nse_udiff(csv(&[alpha(), &format!("{exact}x")]).as_bytes()),
        Err(Error::TooLarge)
    );

    let mut input = csv(&[alpha()]);
    input.push_str(&format!("\n{alternate}").repeat(49_999));
    assert_eq!(
        parse_nse_udiff(input.as_bytes()).unwrap().skipped_non_eq,
        49_999
    );
    input.push_str(&format!("\n{alternate}"));
    assert_eq!(parse_nse_udiff(input.as_bytes()), Err(Error::TooLarge));
}

#[test]
fn single_byte_damage_never_panics_or_emits_an_invalid_bar() {
    let original = csv(&[alpha()]);
    let mut bytes = original.as_bytes().to_owned();
    for i in header().len()..bytes.len() {
        for replacement in [b',', b'"', 0, b'\n', b'\r', b' ', 0xff] {
            bytes[i] = replacement;
            if let Ok(snapshot) = parse_nse_udiff(&bytes) {
                assert_eq!(snapshot.batch.rows.len(), 1);
                assert!(snapshot.batch.rows[0].validate().is_ok());
                assert_eq!(
                    snapshot.batch.sha256,
                    format!("{:x}", Sha256::digest(&bytes))
                );
            }
        }
        bytes[i] = original.as_bytes()[i];
    }
}
