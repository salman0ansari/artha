use anyhow::Result;
use artha_data::{CoverageStatus::*, Database};
use artha_domain::Bar;

fn bar(symbol: &str, date: &str) -> Bar {
    Bar {
        instrument: symbol.to_owned(),
        date: date.to_owned(),
        open_paise: 100,
        high_paise: 150,
        low_paise: 75,
        close_paise: 125,
        volume: 50,
    }
}

#[test]
fn watchlist_surfaces_stale_and_unpriced_before_current_rows() -> Result<()> {
    let db = Database::memory()?;
    db.import_bars(
        &[
            bar("NSE:ALPHA", "2025-01-02"),
            bar("NSE:ALPHA", "2025-01-03"),
            bar("NSE:BETA", "2025-01-02"),
            bar("NSE:DELTA", "2025-01-04"),
        ],
        "fixture-A",
    )?;
    db.import_bars(&[bar("NSE:BETA", "2025-01-02")], "fixture-B")?;
    for name in ["NSE:ALPHA", "NSE:BETA", "NSE:GAMMA"] {
        db.watch_add("Research", name)?;
    }

    let r = db.coverage(Some("2025-01-03"), Some("Research"), 2)?;
    assert_eq!(r.latest_stored_session.as_deref(), Some("2025-01-03"));
    assert_eq!(r.first_scoped_observation.as_deref(), Some("2025-01-02"));
    assert_eq!(r.last_scoped_observation.as_deref(), Some("2025-01-03"));
    assert_eq!(r.instruments, 3);
    assert_eq!(r.sessions, 3);
    assert_eq!(r.at_latest_stored_session, 1);
    assert_eq!(r.behind_latest_stored_session, 1);
    assert_eq!(r.missing_history, 1);
    assert_eq!(r.rows.len(), 2);
    assert_eq!(r.rows[0].status, MissingHistory);
    assert_eq!(r.rows[0].instrument, "NSE:GAMMA");
    assert_eq!(r.rows[1].status, BehindLatestStoredSession);
    assert_eq!(r.rows[1].latest_sources, ["fixture-A", "fixture-B"]);

    let latest = db.coverage(None, Some("Research"), 5)?;
    assert_eq!(latest.latest_stored_session.as_deref(), Some("2025-01-04"));
    assert_eq!(latest.at_latest_stored_session, 0);
    assert_eq!(latest.behind_latest_stored_session, 2);
    assert_eq!(
        latest.last_scoped_observation.as_deref(),
        Some("2025-01-03")
    );
    Ok(())
}

#[test]
fn coverage_does_not_leak_future_rows_or_provenance() -> Result<()> {
    let db = Database::memory()?;
    db.import_bars(&[bar("NSE:ALPHA", "2025-01-02")], "older")?;
    db.import_bars(&[bar("NSE:ALPHA", "2025-01-06")], "newer")?;
    db.import_bars(&[bar("NSE:BETA", "2025-01-06")], "newer")?;
    let r = db.coverage(Some("2025-01-04"), None, 1)?;
    assert_eq!(r.instruments, 1);
    assert_eq!(r.latest_stored_session.as_deref(), Some("2025-01-02"));
    assert_eq!(r.rows[0].latest_sources, ["older"]);
    assert_eq!(r.rows[0].status, AtLatestStoredSession);
    let empty = db.coverage(Some("2025-01-01"), None, 1)?;
    assert_eq!(empty.instruments, 0);
    assert!(empty.latest_stored_session.is_none());
    assert!(db.coverage(None, Some("unknown"), 5).is_err());
    assert!(db.coverage(Some("2025-02-29"), None, 5).is_err());
    assert!(db.coverage(None, None, 0).is_err());
    assert!(db.coverage(None, None, 1001).is_err());
    Ok(())
}

#[test]
fn latest_source_output_is_bounded_and_marks_truncation() -> Result<()> {
    let db = Database::memory()?;
    for idx in 0..18 {
        db.import_bars(&[bar("NSE:ALPHA", "2025-01-02")], &format!("test-{idx:02}"))?;
    }
    let r = db.coverage(None, None, 1)?;
    assert_eq!(r.rows[0].latest_sources.len(), 16);
    assert_eq!(r.rows[0].latest_sources[0], "test-00");
    assert!(r.rows[0].latest_sources_truncated);
    Ok(())
}

#[test]
fn scoped_coverage_keeps_members_without_observations_at_the_cutoff() -> Result<()> {
    let db = Database::memory()?;
    db.import_bars(
        &[
            bar("NSE:ALPHA", "2025-01-02"),
            bar("NSE:ALPHA", "2025-01-03"),
            bar("NSE:ALPHA", "2025-01-09"),
            bar("NSE:LATER", "2025-01-06"),
            bar("NSE:OTHER", "2025-01-04"),
        ],
        "daily",
    )?;
    db.import_bars(&[bar("NSE:ALPHA", "2025-01-03")], "independent")?;
    for name in ["NSE:ALPHA", "NSE:LATER", "NSE:EMPTY"] {
        db.watch_add("Primary", name)?;
    }
    db.watch_add("Secondary", "NSE:OTHER")?;

    let r = db.coverage(Some("2025-01-04"), Some("Primary"), 10)?;
    assert_eq!(r.latest_stored_session.as_deref(), Some("2025-01-04"));
    assert_eq!(r.first_scoped_observation.as_deref(), Some("2025-01-02"));
    assert_eq!(r.last_scoped_observation.as_deref(), Some("2025-01-03"));
    assert_eq!((r.instruments, r.sessions), (3, 2));
    assert_eq!(
        (
            r.at_latest_stored_session,
            r.behind_latest_stored_session,
            r.missing_history
        ),
        (0, 1, 2)
    );
    assert_eq!(
        r.rows
            .iter()
            .map(|row| row.instrument.as_str())
            .collect::<Vec<_>>(),
        ["NSE:EMPTY", "NSE:LATER", "NSE:ALPHA"]
    );
    for row in &r.rows[..2] {
        assert_eq!(row.status, MissingHistory);
        assert_eq!(row.sessions, 0);
        assert!(row.first_observation.is_none());
        assert!(row.last_observation.is_none());
        assert!(row.latest_sources.is_empty());
    }
    assert_eq!(r.rows[2].status, BehindLatestStoredSession);
    assert_eq!(r.rows[2].latest_sources, ["daily", "independent"]);

    let no_market_yet = db.coverage(Some("2025-01-01"), Some("Primary"), 1)?;
    assert_eq!((no_market_yet.instruments, no_market_yet.sessions), (3, 0));
    assert_eq!(no_market_yet.missing_history, 3);
    assert!(no_market_yet.latest_stored_session.is_none());
    assert_eq!(no_market_yet.rows.len(), 1);
    Ok(())
}
