use crate::{EventKind, Scope, calendar, fundamentals};
use std::io::Write;
use tempfile::NamedTempFile;

const FILINGS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/fundamentals.csv");
const EVENTS: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/calendar.csv");
const CUTOFF: &str = "2025-08-15";
const THROUGH: &str = "2025-09-30";

fn csv(fixture: &str, rows: &str) -> NamedTempFile {
    let header = fixture.lines().next().unwrap();
    let mut file = NamedTempFile::new().unwrap();
    writeln!(file, "\u{feff}{header}\r\n{rows}").unwrap();
    file
}

#[test]
fn filings_are_visible_by_filing_day_not_period_end_or_file_order() {
    assert!(
        fundamentals(FILINGS, "NSE:ALPHA", "2025-05-09")
            .unwrap()
            .is_empty()
    );
    let rows = fundamentals(FILINGS, " nse:alpha ", "2025-08-10").unwrap();
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[0].scope, Scope::Consolidated);
    assert_eq!(rows[0].period_end, "2025-06-30");
    assert_eq!(rows[0].filed_on, "2025-08-10");
    assert_eq!(rows[0].net_margin_pct, Some(10.0));
    assert_eq!(rows[0].debt_to_equity, Some(0.5));
    assert_eq!(rows[0].current_ratio, Some(2.4));
    assert_eq!(rows[1].net_margin_pct, Some(-5.0));
    assert_eq!(rows[1].current_ratio, None);
    let revised = fundamentals(FILINGS, "NSE:ALPHA", "2025-09-01").unwrap();
    assert_eq!(revised.len(), 2);
    assert_eq!(revised[0].net_margin_pct, Some(7.5));
    assert_eq!(revised[0].source, "Synthetic ALPHA revision");
    assert_eq!(rows[1], revised[1]);
}

#[test]
fn periods_and_scopes_never_merge_and_revisions_do_not_backfill() {
    let file = csv(
        include_str!("../fixtures/fundamentals.csv"),
        "NSE:A,2024-04-01,2025-03-31,standalone,2025-04-10,400,100,,,,,Synthetic annual\n\
         NSE:A,2025-01-01,2025-03-31,standalone,2025-04-10,100,10,,,,,Synthetic quarter\n\
         NSE:A,2025-01-01,2025-03-31,consolidated,2025-04-10,110,22,,,,,Synthetic group\n\
         NSE:A,2025-01-01,2025-03-31,standalone,2025-04-11,95,,,,,,Synthetic correction",
    );
    let rows = fundamentals(file.path(), "NSE:A", CUTOFF).unwrap();
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].net_margin_pct, Some(20.0));
    assert_eq!(rows[1].revenue_paise, Some(9500));
    assert_eq!(rows[1].net_profit_paise, None);
    assert_eq!(rows[1].net_margin_pct, None);
    assert_eq!(rows[2].net_margin_pct, Some(25.0));
}

#[test]
fn exact_paise_missing_nonpositive_and_zero_numerators() {
    let rows = fundamentals(FILINGS, "BSE:900001", CUTOFF).unwrap();
    let json = serde_json::to_value(&rows[0]).unwrap();
    assert_eq!(json["revenue_paise"], 0);
    assert_eq!(json["equity_paise"], -10_000_000);
    for key in ["net_margin_pct", "debt_to_equity", "current_ratio"] {
        assert!(json[key].is_null());
    }
    let file = csv(
        include_str!("../fixtures/fundamentals.csv"),
        "NSE:A,2025-01-01,2025-03-31,standalone,2025-04-10,90071992547409.93,-0.01,0,1.5,0,12,Synthetic",
    );
    let rows = fundamentals(file.path(), "NSE:A", CUTOFF).unwrap();
    assert_eq!(rows[0].revenue_paise, Some(9_007_199_254_740_993));
    assert_eq!(rows[0].net_profit_paise, Some(-1));
    assert_eq!(rows[0].debt_to_equity, Some(0.0));
    assert_eq!(rows[0].current_ratio, Some(0.0));
}

#[test]
fn reject_bad_dates_symbols_amounts_and_ambiguous_revisions_even_off_screen() {
    let row = "NSE:A,2025-01-01,2025-03-31,standalone,2025-04-10,100,5,2,3,4,5,Synthetic";
    for bad in [
        row.replace("NSE:A", "BSE:1"),
        row.replace("2025-01-01", "2025-04-01"),
        row.replace("2025-04-10", "2025-02-10"),
        row.replace("2025-04-10", "2025-04-31"),
        row.replace("standalone", "unknown"),
        row.replace("100", "-100"),
        row.replace("100", "NaN"),
        row.replace("100", "41.999"),
        row.replace("100", "92233720368547758.08"),
        row.replace("100,5", "100,- 5"),
        row.replace("100,5,2,3,4,5", ",,,,,"),
        row.replace("Synthetic", ""),
        row.replace("NSE:A", "nse:a"),
    ] {
        let data = csv(
            include_str!("../fixtures/fundamentals.csv"),
            &format!("{row}\n{bad}"),
        );
        let error = fundamentals(data.path(), "NSE:OTHER", "2020-01-01").unwrap_err();
        assert!(error.to_string().contains("line 3"), "{error:?}");
    }
}

#[test]
fn calendar_applies_updates_before_date_filter_including_cancellation_day() {
    let prior = calendar(EVENTS, "2025-08-11", "2025-08-25").unwrap();
    assert_eq!(prior[0].event_date, "2025-08-25");
    assert!(
        calendar(EVENTS, "2025-08-12", "2025-08-25")
            .unwrap()
            .is_empty()
    );
    let rows = calendar(EVENTS, CUTOFF, THROUGH).unwrap();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].event_id, "alpha-brief");
    assert_eq!(rows[0].event_date, "2025-08-28");
    assert_eq!(rows[0].instrument.as_deref(), Some("NSE:ALPHA"));
    assert_eq!(rows[1].instrument.as_deref(), Some("BSE:900001"));
    assert_eq!(rows[2].title, "Price index, August");
    assert_eq!(rows[2].kind, EventKind::Macro);
    assert!(rows[2].instrument.is_none());
    let after = calendar(EVENTS, "2025-08-19", THROUGH).unwrap();
    assert_eq!(after.len(), 3);
    assert!(after.iter().all(|e| e.event_id != "bse-agm"));
    let later = calendar(EVENTS, "2025-08-22", THROUGH).unwrap();
    assert_eq!(later[2].event_id, "investor-day");
    assert_eq!(
        calendar(EVENTS, "2025-09-25", "2025-09-25").unwrap().len(),
        1
    );
}

#[test]
fn event_date_ties_and_escaped_utf8_labels() {
    let data = csv(
        include_str!("../fixtures/calendar.csv"),
        "b,2025-08-01,2025-08-30,scheduled,policy,,Policy,Synthetic\r\n\
         a,2025-08-01,2025-08-30,scheduled,macro,,\"आय, \"\"Q1\"\"\",Synthetic",
    );
    let rows = calendar(data.path(), CUTOFF, THROUGH).unwrap();
    assert_eq!(rows[0].event_id, "a");
    assert_eq!(rows[0].title, "आय, \"Q1\"");
    assert_eq!(rows[1].event_id, "b");
}

#[test]
fn calendar_rejects_invalid_rows_and_duplicate_ids_on_one_day() {
    let row = "a,2025-08-01,2025-08-30,scheduled,macro,,Prices,Synthetic";
    for bad in [
        row.replace("scheduled", "done"),
        row.replace("2025-08-30", "2025-07-30"),
        row.replace("macro", "earnings"),
        row.replace("macro,,", "macro,NSE:A,"),
        row.replace("macro", "unknown"),
        row.replace("2025-08-01", "2025-08-0x"),
        row.replace("Prices", &"x".repeat(257)),
        row.replace("Prices", "Other"),
    ] {
        let file = csv(
            include_str!("../fixtures/calendar.csv"),
            &format!("{row}\n{bad}"),
        );
        assert!(calendar(file.path(), CUTOFF, THROUGH).is_err());
    }
}

#[test]
fn invalid_queries_and_inputs_are_not_empty_results() {
    assert!(calendar(EVENTS, THROUGH, CUTOFF).is_err());
    assert!(calendar(EVENTS, "2025-02-29", THROUGH).is_err());
    assert!(fundamentals(FILINGS, "ALPHA", CUTOFF).is_err());
    assert!(fundamentals(FILINGS, "NSE:A", "2025-9-20").is_err());
    assert!(fundamentals(EVENTS, "NSE:A", CUTOFF).is_err());
    assert!(calendar(".", CUTOFF, THROUGH).is_err());
    let mut file = NamedTempFile::new().unwrap();
    assert!(calendar(file.path(), CUTOFF, THROUGH).is_err());
    file.write_all(&[0xff]).unwrap();
    assert!(calendar(file.path(), CUTOFF, THROUGH).is_err());
    file.as_file().set_len(8 * 1024 * 1024 + 1).unwrap();
    assert!(
        calendar(file.path(), CUTOFF, THROUGH)
            .unwrap_err()
            .to_string()
            .contains("8 MiB")
    );
}
