use anyhow::Result;
use artha_crypto::{CSV_HEADER, DEMO_CSV, Decimal, Series, load_csv, read_csv};
use std::{io::Read, path::Path};

const ROW: &str = "DEMO,BTC/INR,1d,2024-02-29T00:00:00Z,100.01,110,95,101.02,0.00000001,synthetic";

fn parse(rows: &str) -> Result<Vec<Series>> {
    read_csv(format!("{CSV_HEADER}\n{rows}").as_bytes())
}

#[test]
fn fixture_round_trips_exact_fields_and_keeps_currencies_separate() -> Result<()> {
    let markets = read_csv(DEMO_CSV.as_bytes())?;
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/crypto.csv");
    assert_eq!(load_csv(&path)?, markets);
    assert!(load_csv(path.parent().unwrap()).is_err());
    assert_eq!(
        markets.iter().map(Series::key).collect::<Vec<_>>(),
        ["DEMO:BTC/INR@1d", "DEMO:BTC/USDT@1d", "DEMO:ETH/BTC@1h"]
    );
    assert_eq!(
        markets.iter().map(|s| s.bars.len()).collect::<Vec<_>>(),
        [90, 90, 46]
    );
    assert!(markets.iter().all(|s| s.source == "synthetic"));
    let cross = &markets[2];
    let data = serde_json::to_value(cross)?;
    assert_eq!(data["base"], "ETH");
    assert_eq!(data["quote"], "BTC");
    assert_eq!(data["bars"][0]["open"], cross.bars[0].open.to_string());
    assert_eq!(data["bars"][0]["volume"], cross.bars[0].volume.to_string());
    assert!(!data.to_string().contains("paise"));
    assert_eq!(cross.missing_intervals, 2);
    assert_eq!(cross.bars[20].start_utc, "2025-02-01T22:00:00Z");
    assert_eq!(cross.bars[20].missing_before, 2);
    assert_eq!(markets[0].inr_daily()?.len(), 90);
    assert!(markets[1].inr_daily().is_err());
    assert!(cross.inr_daily().is_err());
    Ok(())
}

#[test]
fn decimals_do_not_pass_through_floats_or_silently_round() -> Result<()> {
    let max = "3402823669209384634633746074317.68211455";
    for (input, atoms, displayed) in [
        ("0", 0, "0"),
        ("0.00000001", 1, "0.00000001"),
        ("000012.50000000", 1_250_000_000, "12.5"),
        (
            "90071992.54740993",
            9_007_199_254_740_993,
            "90071992.54740993",
        ),
        (max, u128::MAX, max),
    ] {
        let value: Decimal = input.parse()?;
        assert_eq!(value.atoms(), atoms);
        assert_eq!(value.to_string(), displayed);
        assert_eq!(displayed.parse::<Decimal>()?, value);
        assert_eq!(serde_json::to_value(value)?, displayed);
        assert!(value.as_f64().is_finite());
    }
    for invalid in [
        "",
        "1.",
        ".1",
        "1e-8",
        "1.2.3",
        "+2",
        "-0",
        "0.000000001",
        "1.000000000",
        "0,1",
        " 1",
        "NaN",
        "infinity",
        "１２",
        "3402823669209384634633746074317.68211456",
        "3402823669209384634633746074318",
    ] {
        assert!(invalid.parse::<Decimal>().is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn exact_inr_mapping_preserves_daily_dates_and_base_atoms() -> Result<()> {
    let other = ROW.replace("02-29", "03-02").replace("0.00000001", "0");
    let market = &parse(&format!("{ROW}\n{other}"))?[0];
    let mapped = market.inr_daily()?;
    assert_eq!(mapped.len(), 2);
    assert_eq!(market.missing_intervals, 1);
    assert_eq!(mapped[0].date, "2024-02-29");
    assert_eq!(mapped[0].open_paise, 10_001);
    assert_eq!(mapped[0].high_paise, 11_000);
    assert_eq!(mapped[0].low_paise, 9_500);
    assert_eq!(mapped[0].close_paise, 10_102);
    assert_eq!(mapped[0].volume, Some(1));
    assert_eq!(mapped[1].date, "2024-03-02");
    assert_eq!(mapped[1].volume, Some(0));
    for row in [
        ROW.replace("/INR", "/USD"),
        ROW.replace("/INR", "/USDT"),
        ROW.replace("BTC/INR", "ETH/BTC"),
        ROW.replace(",1d,", ",1h,"),
        ROW.replace("100.01", "100.011"),
        ROW.replace("110", "110.00000001"),
        ROW.replace("95", "95.001"),
        ROW.replace("101.02", "101.029"),
        ROW.replace("110", "92233720368547758.08"),
        ROW.replace("0.00000001", "184467440737.09551616"),
    ] {
        assert!(parse(&row)?[0].inr_daily().is_err(), "{row}");
    }
    Ok(())
}

#[test]
fn rejects_mislabeled_or_mutated_inr_adapter_inputs() -> Result<()> {
    let original = &parse(ROW)?[0];
    let mut market = original.clone();
    market.pair = "BTC/USD".into();
    assert!(market.inr_daily().is_err());
    let mut market = original.clone();
    market.bars[0].epoch_seconds += 60;
    assert!(market.inr_daily().is_err());
    let mut market = original.clone();
    market.bars[0].start_utc = "bad".into();
    assert!(market.inr_daily().is_err());
    let mut market = original.clone();
    market.bars.push(market.bars[0].clone());
    assert!(market.inr_daily().is_err());
    Ok(())
}

#[test]
fn interleaved_pairs_venues_and_intervals_never_merge() -> Result<()> {
    let records = [
        ROW.to_owned(),
        ROW.replace("DEMO", "REGION-A_1"),
        ROW.replace("1d", "1h"),
        ROW.replace("BTC/INR", "BTC/USD"),
        ROW.replace("02-29", "03-01"),
    ];
    let markets = parse(&records.join("\n"))?;
    assert_eq!(markets.len(), 4);
    assert_eq!(markets[0].bars.len(), 2);
    assert!(markets[1..].iter().all(|s| s.bars.len() == 1));
    assert_eq!(markets[3].key(), "REGION-A_1:BTC/INR@1d");
    for pair in [
        "BTC",
        "btc/INR",
        "BTC/BTC",
        "/INR",
        "BTC/",
        "BTC/USD/T",
        "BTC:INR",
        "BTC/INR ",
        "BTC/Ü",
        "BTC/01234567891234567",
    ] {
        assert!(parse(&ROW.replace("BTC/INR", pair)).is_err(), "{pair}");
    }
    for venue in [
        "",
        "demo",
        "NSE",
        "BSE",
        "-A",
        "A_",
        "A:B",
        "A B",
        "A/B",
        "A@B",
        "ABCDEFGHIJKLMNOPQRSTUVWXYZ",
    ] {
        assert!(parse(&ROW.replace("DEMO", venue)).is_err(), "{venue}");
    }
    Ok(())
}

#[test]
fn timestamps_are_exact_and_session_free() -> Result<()> {
    let utc = "2024-02-29T00:00:00Z";
    for invalid in [
        "2024-02-29",
        "2024-02-29T00:00:00+00:00",
        "2024-02-29T05:30:00+05:30",
        "2024-02-29T00:00:00.1Z",
        "2024-02-29T00:00:00z",
        "2024-02-29 00:00:00Z",
        "2024-02-29T24:00:00Z",
        "2024-02-29T00:01:00Z",
        "2023-02-29T00:00:00Z",
        "0000-02-29T00:00:00Z",
        "2024-2-29T00:00:00Z",
        "2024-02-29T23:59:60Z",
    ] {
        assert!(parse(&ROW.replace(utc, invalid)).is_err(), "{invalid}");
    }
    let hour = ROW.replace("1d", "1h").replace(utc, "2024-03-02T23:00:00Z");
    let after = hour.replace("02T23", "03T01");
    let weekend = &parse(&format!("{hour}\n{after}"))?[0];
    assert_eq!(weekend.bars.len(), 2);
    assert_eq!(weekend.missing_intervals, 1);
    assert_eq!(
        weekend.bars[1].epoch_seconds - weekend.bars[0].epoch_seconds,
        7200
    );
    assert!(parse(&hour.replace("23:00", "23:30")).is_err());
    let second = ROW.replace("1d", "1s");
    assert_eq!(
        parse(&second.replace(utc, "1970-01-01T00:00:01Z"))?[0].bars[0].epoch_seconds,
        1
    );
    assert!(parse(&second.replace(utc, "2016-12-31T23:59:60Z")).is_err());
    for invalid in ["1D", "100h", "1M", "1w", "daily", "0s", ""] {
        assert!(parse(&ROW.replace("1d", invalid)).is_err(), "{invalid}");
    }
    Ok(())
}

#[test]
fn entire_file_fails_for_invalid_later_rows_or_mixed_provenance() {
    let other = ROW.replace("02-29", "03-01");
    for bad in [
        ROW.to_owned(),
        ROW.replace("02-29", "02-28"),
        ROW.replace("BTC/INR", "ETH/USD").replace("100.01", "-1"),
        other.replace("synthetic", "other label"),
        other.replace("100.01", "111"),
        other.replace("110", "99"),
        other.replace("101.02", "94"),
        other.replace(",95,", ",0,"),
        other.replace("0.00000001", "-1"),
        other.replace("0.00000001", "0.000000001"),
        other.replace("0.00000001", ""),
    ] {
        let err = parse(&format!("{ROW}\n{bad}")).unwrap_err();
        assert!(format!("{err:#}").contains("line 3"), "{err:#}");
    }
}

#[test]
fn bounded_csv_has_explicit_utf8_and_quoting_rules() -> Result<()> {
    let body = ROW.replace("synthetic", "\"example, \"\"A\"\"\"");
    let text = format!("\u{feff}{CSV_HEADER}\r\n{body}\r\n");
    assert_eq!(read_csv(text.as_bytes())?[0].source, "example, \"A\"");
    assert!(read_csv(&[0xff, 0xfe][..]).is_err());
    assert!(read_csv("wrong header\n".as_bytes()).is_err());
    assert!(read_csv(CSV_HEADER.as_bytes()).is_err());
    assert!(parse(&format!("{ROW}\n\n")).is_err());
    for bad in [
        "",
        "  ",
        "bad,label",
        "bad\"",
        "\"oops",
        "\"oops\"more",
        "\u{1b}",
        "x\u{202e}y",
        &"a".repeat(257),
        &"a".repeat(4097),
    ] {
        assert!(parse(&ROW.replace("synthetic", bad)).is_err());
    }
    struct Broken;
    impl Read for Broken {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("disk error"))
        }
    }
    let stream = format!("{CSV_HEADER}\n{ROW}\n");
    assert!(read_csv(stream.as_bytes().chain(Broken)).is_err());
    Ok(())
}

#[test]
fn inclusive_utc_window_does_not_carry_gaps_in_from_outside() -> Result<()> {
    let cross = &read_csv(DEMO_CSV.as_bytes())?[2];
    assert_eq!(cross.window(None, None)?, *cross);
    let day = cross.window(Some("2025-02-01"), Some("2025-02-01"))?;
    assert_eq!(day.bars.len(), 22);
    assert_eq!(day.missing_intervals, 2);
    let start = "2025-02-01T22:00:00Z";
    let single = cross.window(Some(start), Some(start))?;
    assert_eq!(single.bars.len(), 1);
    assert_eq!(single.bars[0].start_utc, start);
    assert_eq!(single.bars[0].missing_before, 0);
    assert_eq!(single.missing_intervals, 0);
    assert!(
        cross
            .window(Some("2025-02-02"), Some("2025-02-01"))
            .is_err()
    );
    assert!(
        cross
            .window(Some("2025-02-01T20:00:00Z"), Some("2025-02-01T21:00:00Z"))
            .is_err()
    );
    assert!(cross.window(None, Some("2025-02-30")).is_err());
    assert!(cross.window(Some("2025-03-01"), None).is_err());
    Ok(())
}
