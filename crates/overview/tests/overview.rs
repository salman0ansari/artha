//! Invented records only. No external datasets, credentials or network.
use anyhow::Result;
use artha_domain::Bar;
use artha_overview::{Breadth, ObservationKind, SessionStatus, observations, overview};
use std::{io::Write, path::Path};
use tempfile::NamedTempFile;

const SECTORS: &str = "instrument,effective_on,published_on,sector,source";
const OBS: &str = "kind,series,observed_on,published_on,unit,value,source";
const AS_OF: &str = "2025-05-09";
const BEFORE: &str = "2025-05-07";
const AFTER: &str = "2025-05-12";

fn file(raw: &str) -> Result<NamedTempFile> {
    let mut file = NamedTempFile::new()?;
    file.write_all(raw.as_bytes())?;
    Ok(file)
}

fn bar(key: &str, day: &str, price: i64) -> Bar {
    Bar {
        instrument: key.into(),
        date: day.into(),
        open_paise: price,
        high_paise: price,
        low_paise: price,
        close_paise: price,
        volume: 101,
    }
}

fn mapping(keys: &[&str]) -> Result<NamedTempFile> {
    let lines = keys
        .iter()
        .map(|k| format!("{k},{BEFORE},{BEFORE},Example,Fixture"))
        .collect::<Vec<_>>()
        .join("\n");
    file(&format!("{SECTORS}\n{lines}"))
}

#[test]
fn common_sessions_coverage_and_ranking_are_explicit() -> Result<()> {
    let sectors = file(&format!(
        "{SECTORS}
NSE:A,{BEFORE},{BEFORE},Industrials,Fixture
NSE:B,{BEFORE},{BEFORE},Industrials,Fixture
BSE:900001,{BEFORE},{BEFORE},Industrials,Fixture
NSE:C,{BEFORE},{BEFORE},Services,Fixture
NSE:D,{BEFORE},{BEFORE},Services,Fixture
NSE:E,{BEFORE},{BEFORE},Services,Fixture
NSE:F,{BEFORE},{BEFORE},Services,Fixture"
    ))?;
    let mut bars = vec![
        bar("NSE:A", AS_OF, 110),
        bar("NSE:A", BEFORE, 100),
        bar("BSE:900001", BEFORE, 150),
        bar("BSE:900001", AS_OF, 165),
        bar("NSE:B", BEFORE, 200),
        bar("NSE:B", AS_OF, 190),
        bar("NSE:C", BEFORE, 15),
        bar("NSE:C", AS_OF, 15),
        bar("NSE:D", BEFORE, 20),
        bar("NSE:E", AFTER, 50),
        bar("NSE:F", "2025-05-06", 10),
        bar("NSE:F", AS_OF, 20),
        bar("NSE:OUTSIDE", "2025-05-08", 31),
        bar("NSE:LATER", AFTER, 40),
    ];
    let report = overview(&bars, sectors.path(), AS_OF)?;
    assert_eq!(report.previous_session.as_deref(), Some(BEFORE));
    assert_eq!(report.unmapped, ["NSE:OUTSIDE"]);
    assert_eq!(
        report.breadth,
        Breadth {
            total: 7,
            advanced: 2,
            declined: 1,
            unchanged: 1,
            missing: 1,
            stale: 1,
            no_baseline: 1,
            equal_weight_return_pct: Some(3.75),
        }
    );
    assert_eq!(report.breadth.compared(), 4);
    assert_eq!(report.sectors[0].breadth.equal_weight_return_pct, Some(5.0));
    assert_eq!(report.sectors[1].breadth.equal_weight_return_pct, Some(0.0));
    let rows = &report.rows;
    assert_eq!(rows[0].instrument, "BSE:900001");
    assert_eq!(
        rows.iter().map(|r| r.rank).collect::<Vec<_>>(),
        [Some(1), Some(1), Some(3), Some(4), None, None, None]
    );
    assert_eq!(rows[4].status, SessionStatus::Stale);
    assert_eq!(rows[4].last_date.as_deref(), Some(BEFORE));
    assert_eq!(rows[5].status, SessionStatus::Missing);
    assert_eq!(rows[5].last_close_paise, None);
    assert_eq!(rows[6].status, SessionStatus::NoBaseline);
    assert_eq!(rows[6].previous_close_paise, None);
    assert!(rows[4..].iter().all(|r| r.return_pct.is_none()));
    bars.reverse();
    assert_eq!(report, overview(&bars, sectors.path(), AS_OF)?);
    Ok(())
}

#[test]
fn no_matching_session_never_means_zero_or_silent_fallback() -> Result<()> {
    let map = mapping(&["NSE:A", "NSE:B"])?;
    let report = overview(&[bar("NSE:A", BEFORE, 100)], map.path(), AS_OF)?;
    assert_eq!(report.breadth.stale, 1);
    assert_eq!(report.breadth.missing, 1);
    assert_eq!(report.breadth.compared(), 0);
    assert_eq!(report.breadth.equal_weight_return_pct, None);
    assert_eq!(report.sectors[0].breadth.equal_weight_return_pct, None);
    let json = serde_json::to_value(&report)?;
    assert!(json["breadth"]["equal_weight_return_pct"].is_null());
    let first = overview(&[bar("NSE:A", AS_OF, 100)], map.path(), AS_OF)?;
    assert_eq!(first.previous_session, None);
    assert_eq!(first.breadth.no_baseline, 1);
    assert_eq!(overview(&[], map.path(), AS_OF)?.breadth.missing, 2);
    Ok(())
}

#[test]
fn ranks_rely_on_integer_ratios_not_rounded_percentages() -> Result<()> {
    let map = mapping(&["NSE:A", "NSE:B", "NSE:C"])?;
    let bars = [
        bar("NSE:A", BEFORE, 1),
        bar("NSE:A", AS_OF, i64::MAX - 1),
        bar("NSE:B", BEFORE, 1),
        bar("NSE:B", AS_OF, i64::MAX),
        bar("NSE:C", BEFORE, i64::MAX - 1),
        bar("NSE:C", AS_OF, i64::MAX),
    ];
    let rows = overview(&bars, map.path(), AS_OF)?.rows;
    assert_eq!(rows[0].return_pct, rows[1].return_pct);
    assert_eq!(rows[0].instrument, "NSE:B");
    assert_eq!(rows[1].rank, Some(2));
    assert_eq!(rows[2].status, SessionStatus::Advanced);
    assert!(rows[2].return_pct.unwrap() > 0.0);
    Ok(())
}

#[test]
fn effective_dates_publication_revisions_and_removals_do_not_leak() -> Result<()> {
    let sectors = file(&format!(
        "{SECTORS}
NSE:A,{BEFORE},{AFTER},Revised,Revision
nse:a,{BEFORE},{BEFORE},Original,Initial
NSE:A,2025-06-01,{BEFORE},Later,Announcement
NSE:B,{BEFORE},{BEFORE},Other,Initial
NSE:B,{AS_OF},{AS_OF},-,Removal"
    ))?;
    let bars = [bar("NSE:B", BEFORE, 20)];
    let report = overview(&bars, sectors.path(), AS_OF)?;
    assert_eq!(report.rows.len(), 1);
    assert_eq!(report.rows[0].sector, "Original");
    assert_eq!(report.rows[0].source, "Initial");
    assert_eq!(report.rows[0].instrument, "NSE:A");
    assert_eq!(report.unmapped, ["NSE:B"]);
    assert_eq!(report.previous_session, None);
    assert_eq!(
        overview(&bars, sectors.path(), AFTER)?.rows[0].sector,
        "Revised"
    );
    assert_eq!(
        overview(&bars, sectors.path(), "2025-06-01")?.rows[0].sector,
        "Later"
    );
    Ok(())
}

#[test]
fn ambiguous_or_invalid_rows_fail_even_when_outside_the_window() -> Result<()> {
    let valid = "NSE:A,2025-05-07,2025-05-07,Example,Fixture";
    for bad in [
        valid.to_lowercase(),
        valid.replace("NSE:A", "BSE:A"),
        valid.replace("05-07", "02-29"),
        valid.replace("Example", ""),
        valid.replace("Fixture", " "),
        format!("NSE:A,{AFTER},{AFTER},Example,unsafe\u{1b}"),
    ] {
        let input = file(&format!("{SECTORS}\n{valid}\n{bad}"))?;
        assert!(overview(&[], input.path(), AS_OF).is_err());
    }
    let map = mapping(&["NSE:A"])?;
    let duplicate = bar("NSE:OTHER", AFTER, 10);
    assert!(overview(&[duplicate.clone(), duplicate], map.path(), AS_OF).is_err());
    assert!(overview(&[bar("NSE:A", AFTER, 0)], map.path(), AS_OF).is_err());
    assert!(overview(&[], map.path(), "2025-5-09").is_err());
    Ok(())
}

#[test]
fn published_observations_keep_units_exact_values_and_separate_institutions() -> Result<()> {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let map = fixtures.join("sectors.csv");
    assert_eq!(overview(&[], map, AS_OF)?.breadth.total, 4);
    let path = fixtures.join("observations.csv");
    let rows = observations(&path, AS_OF)?;
    assert_eq!(rows.len(), 3);
    assert_eq!(rows[0].kind, ObservationKind::Fii);
    assert_eq!(rows[0].value_paise, Some(-1_234_567));
    assert_eq!(rows[1].kind, ObservationKind::Dii);
    assert_eq!(rows[1].value_paise, Some(765_432));
    assert_eq!(rows[2].value, "3.1250");
    assert_eq!(rows[2].value_paise, None);
    assert_eq!(observations(&path, AFTER)?[2].value, "3.1375");
    assert!(observations(&path, "2025-05-04")?.is_empty());
    Ok(())
}

#[test]
fn tsv_bom_crlf_quotes_and_exact_large_values() -> Result<()> {
    let header = OBS.replace(',', "\t");
    let input = file(&format!(
        "\u{feff}{header}\r\nmacro\tExample\t{BEFORE}\t{AS_OF}\tINR\t90071992547409.93\t\"Example, \"\"A\"\"\"\r\n"
    ))?;
    let rows = observations(input.path(), AS_OF)?;
    assert_eq!(rows[0].source, "Example, \"A\"");
    assert_eq!(rows[0].value_paise, Some(9_007_199_254_740_993));
    Ok(())
}

#[test]
fn reject_ambiguous_units_revisions_dates_and_numeric_coercion() -> Result<()> {
    let row = "fii,Example,2025-05-07,2025-05-09,INR,-12.50,Fixture";
    for bad in [
        row.to_owned(),
        row.replace("INR", "percent"),
        row.replace("05-09", "05-06"),
        row.replace("05-07", "02-29"),
        row.replace("fii", "other"),
        row.replace("Fixture", ""),
        row.replace("Example", ""),
    ] {
        let input = file(&format!("{OBS}\n{row}\n{bad}"))?;
        assert!(observations(input.path(), AS_OF).is_err());
    }
    for token in [
        "",
        "1.000",
        "- 1.2",
        "1e4",
        "-.3",
        "nan",
        "1.",
        "+1",
        "92233720368547758.08",
    ] {
        let input = file(&format!("{OBS}\n{}", row.replace("-12.50", token)))?;
        assert!(observations(input.path(), AS_OF).is_err());
    }
    let input = file(&format!(
        "{OBS}\nmacro,Rate,{BEFORE},{AS_OF},percent,4.5,Fixture\nmacro,Rate,{AS_OF},{AFTER},bps,450,Fixture"
    ))?;
    assert!(observations(input.path(), AS_OF).is_err());
    Ok(())
}
