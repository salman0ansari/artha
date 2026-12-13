use anyhow::Result;
use artha_data::{CSV_HEADER, DEMO_SOURCE, Database, ImportReport};
use artha_domain::Bar;
use std::{fs, io::Read};
use tempfile::tempdir;

const ROW: &str = "NSE:ALPHA,2025-01-03,12.50,12.55,12.10,12.22,1200,fixture-A";

fn csv(rows: &str) -> String {
    format!("{CSV_HEADER}\n{rows}\n")
}

fn sample() -> Bar {
    Bar {
        instrument: "NSE:ALPHA".into(),
        date: "2025-01-03".into(),
        open_paise: 1250,
        high_paise: 1255,
        low_paise: 1210,
        close_paise: 1222,
        volume: 1200,
    }
}

#[test]
fn idempotent_rows_keep_each_source_and_sort_by_trading_day() -> Result<()> {
    let db = Database::memory()?;
    let data = format!(
        "\u{feff}{CSV_HEADER}\r\n{ROW}\r\n\"nse:alpha\",2025-01-02,1,1.2,1,1.1,0,\"file, \"\"example\"\"\"\r\n{ROW}\r\n"
    );
    assert_eq!(
        db.import_csv(data.as_bytes())?,
        ImportReport {
            inserted: 2,
            duplicates: 1
        }
    );
    assert_eq!(
        db.import_bars(&[sample()], "fixture-B")?,
        ImportReport {
            inserted: 0,
            duplicates: 1
        }
    );
    assert_eq!(
        db.import_csv(data.as_bytes())?,
        ImportReport {
            inserted: 0,
            duplicates: 3
        }
    );
    assert_eq!(db.instruments()?, ["NSE:ALPHA"]);
    let bars = db.bars("nse:ALPHA")?;
    assert_eq!(bars[0].date, "2025-01-02");
    assert_eq!(bars[0].close_paise, 110);
    assert_eq!(bars[1], sample());
    assert_eq!(
        db.sources("NSE:ALPHA")?,
        ["file, \"example\"", "fixture-A", "fixture-B"]
    );
    assert_eq!(
        db.bar_sources("nse:alpha", "2025-01-03")?,
        ["fixture-A", "fixture-B"]
    );
    assert!(db.bars("BSE:900001")?.is_empty());
    Ok(())
}

#[test]
fn conflict_rolls_back_insert_and_added_provenance() -> Result<()> {
    let db = Database::memory()?;
    db.import_csv(csv(ROW).as_bytes())?;
    let other = ROW.replace("NSE:ALPHA", "NSE:BETA");
    let old = ROW.replace("fixture-A", "fixture-B");
    for change in [ROW.replace("1200", "1201"), ROW.replace("12.22", "12.23")] {
        let batch = csv(&format!("{other}\n{old}\n{change}"));
        let err = db.import_csv(batch.as_bytes()).unwrap_err();
        assert!(err.to_string().contains("conflicting OHLCV at data row 3"));
        assert_eq!(db.instruments()?, ["NSE:ALPHA"]);
        assert_eq!(db.sources("NSE:ALPHA")?, ["fixture-A"]);
        assert_eq!(db.bars("NSE:ALPHA")?, [sample()]);
    }
    Ok(())
}

#[test]
fn reject_malformed_inexact_and_overflow_data_atomically() -> Result<()> {
    let db = Database::memory()?;
    let invalid = [
        ROW.replace("2025-01-03", "2025-02-29"),
        ROW.replace("NSE:ALPHA", "BSE:ALPHA"),
        ROW.replace("12.10", "0"),
        ROW.replace("12.50", "13"),
        ROW.replace("12.50", "12.501"),
        ROW.replace("12.50", "7e4"),
        ROW.replace("1200", "-3"),
        ROW.replace("1200", "9223372036854775808"),
        ROW.replace("1200", "1200.00"),
        ROW.replace("fixture-A", ""),
        ROW.replace("fixture-A", "\"unclosed"),
        ROW.replace("fixture-A", "raw\"quote"),
        ROW.replace("fixture-A", "\"x\"y"),
        ROW.replace("fixture-A", "unescaped,comma"),
        ROW.replace("fixture-A", "bad\nlabel"),
        ROW.replace("fixture-A", DEMO_SOURCE),
        ROW.replace("fixture-A", "  sYNTHETIC Demo  "),
        ROW.replace("fixture-A", "bad\tlabel"),
        ROW.replace("fixture-A", &"x".repeat(300)),
        "x".repeat(17 * 1024),
    ];
    for row in invalid {
        assert!(
            db.import_csv(csv(&format!("{ROW}\n{row}")).as_bytes())
                .is_err()
        );
        assert!(db.instruments()?.is_empty());
    }
    let mut broken = csv(ROW).into_bytes();
    broken.push(0xff);
    assert!(db.import_csv(&broken[..]).is_err());
    assert!(db.import_csv(format!("{CSV_HEADER}\n").as_bytes()).is_err());
    assert!(db.import_csv(ROW.as_bytes()).is_err());
    assert!(db.instruments()?.is_empty());
    Ok(())
}

#[test]
fn io_failure_after_a_complete_row_cannot_commit_partial_data() -> Result<()> {
    struct FailingReader;
    impl Read for FailingReader {
        fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
            Err(std::io::Error::other("fixture read error"))
        }
    }
    let db = Database::memory()?;
    let input = csv(ROW);
    let err = db
        .import_csv(input.as_bytes().chain(FailingReader))
        .unwrap_err();
    assert!(format!("{err:#}").contains("fixture read error"));
    assert!(db.instruments()?.is_empty());
    Ok(())
}

#[test]
fn tail_query_and_streaming_scan_agree_with_per_symbol_history() -> Result<()> {
    let db = Database::memory()?;
    db.for_each_history(|_| panic!("an empty workspace has no groups"))?;
    let rows = [
        ROW.replace("ALPHA", "BETA"),
        ROW.to_owned(),
        ROW.replace("NSE:ALPHA", "BSE:900001"),
        ROW.replace("01-03", "01-01"),
        ROW.replace("01-03", "01-02"),
    ];
    db.import_csv(csv(&rows.join("\n")).as_bytes())?;
    let alpha = db.bars("NSE:ALPHA")?;
    for limit in [0, 1, 2, 3, 4, usize::MAX] {
        let recent = db.recent_bars("nse:alpha", limit)?;
        assert_eq!(recent, alpha[alpha.len().saturating_sub(limit)..]);
    }
    assert!(db.recent_bars("BSE:999999", 1)?.is_empty());
    assert!(db.recent_bars("UNKNOWN", 1).is_err());
    let mut calls = 0;
    let result = db.for_each_history(|_| {
        calls += 1;
        anyhow::bail!("stop early")
    });
    assert_eq!(result.unwrap_err().to_string(), "stop early");
    assert_eq!(calls, 1);
    let mut groups = Vec::new();
    db.for_each_history(|bars| {
        groups.push(bars.to_vec());
        Ok(())
    })?;
    assert_eq!(
        groups,
        [db.bars("BSE:900001")?, alpha, db.bars("NSE:BETA")?]
    );
    assert!(db.watch_add("after scan", "NSE:BETA")?);
    Ok(())
}

#[test]
fn entire_history_scan_uses_one_snapshot_even_if_a_writer_commits() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("market.sqlite3");
    let initial = csv(&format!("{ROW}\n{}", ROW.replace("ALPHA", "BETA")));
    Database::open(&path)?.import_csv(initial.as_bytes())?;
    // WAL lets the second connection commit before the scan is finished.
    rusqlite::Connection::open(&path)?.pragma_update(None, "journal_mode", "WAL")?;
    let reader = Database::open(&path)?;
    let writer = Database::open(&path)?;
    let mut visited = Vec::new();
    reader.for_each_history(|bars| {
        if visited.is_empty() {
            let extra = csv(&ROW.replace("ALPHA", "GAMMA"));
            writer.import_csv(extra.as_bytes())?;
        }
        visited.push(bars[0].instrument.clone());
        assert_eq!(reader.instruments()?.len(), 2);
        Ok(())
    })?;
    assert_eq!(visited, ["NSE:ALPHA", "NSE:BETA"]);
    assert_eq!(
        reader.instruments()?,
        ["NSE:ALPHA", "NSE:BETA", "NSE:GAMMA"]
    );
    Ok(())
}

#[test]
fn demo_is_synthetic_deterministic_and_separate() -> Result<()> {
    let db = Database::memory()?;
    assert!(db.instruments()?.is_empty());
    assert_eq!(db.load_demo()?.inserted, 360);
    let first = db.bars("NSE:ALPHA")?;
    assert_eq!(db.load_demo()?.duplicates, 360);
    assert_eq!(first, db.bars("NSE:ALPHA")?);
    assert_eq!(
        db.instruments()?,
        ["BSE:900001", "NSE:ALPHA", "NSE:BETA", "NSE:GAMMA"]
    );
    for key in db.instruments()? {
        assert_eq!(db.bars(&key)?.len(), 90);
        assert_eq!(db.sources(&key)?, [DEMO_SOURCE]);
    }
    assert!(db.import_csv(csv(ROW).as_bytes()).is_err());
    let real = Database::memory()?;
    real.import_bars(&[sample()], "fixture")?;
    assert!(real.load_demo().is_err());
    assert_eq!(real.instruments()?, ["NSE:ALPHA"]);
    Ok(())
}

#[test]
fn workspace_and_named_watchlists_survive_reopening() -> Result<()> {
    let temp = tempdir()?;
    let path = temp.path().join("private/artha.sqlite3");
    let list = "Client's list";
    let mut bar = sample();
    bar.volume = i64::MAX as u64;
    bar.high_paise = i64::MAX;
    {
        let db = Database::open(&path)?;
        assert!(db.watchlist(list)?.is_empty());
        assert!(db.watch_add(list, "nse:alpha")?);
        assert!(db.watch_add(list, "BSE:900001")?);
        assert!(!db.watch_add(list, "NSE:ALPHA")?);
        assert!(db.watch_add("Default", "NSE:ALPHA")?);
        assert!(!db.watch_remove(list, "NSE:BETA")?);
        assert!(db.watch_add("", "NSE:ALPHA").is_err());
        assert!(db.watch_add("bad\nname", "NSE:ALPHA").is_err());
        assert!(db.watch_add("unknown", "FAKE").is_err());
        assert!(db.instruments()?.is_empty());
        db.import_bars(std::slice::from_ref(&bar), "manual")?;
    }
    let reopened = Database::open(path)?;
    assert_eq!(reopened.watchlists()?, [list, "Default"]);
    assert_eq!(reopened.watchlist(list)?, ["BSE:900001", "NSE:ALPHA"]);
    assert!(reopened.watch_remove(list, "NSE:ALPHA")?);
    assert_eq!(reopened.watchlist("Default")?, ["NSE:ALPHA"]);
    assert_eq!(reopened.bars("NSE:ALPHA")?, [bar]);
    Ok(())
}

#[test]
fn unrelated_legacy_partial_and_newer_databases_are_not_overwritten() -> Result<()> {
    let dir = tempdir()?;
    for (kind, setup) in [
        ("other", "CREATE TABLE unrelated(id INTEGER)"),
        (
            "legacy",
            "PRAGMA application_id=0x41525448; PRAGMA user_version=0",
        ),
        (
            "partial",
            "PRAGMA application_id=0x41525448; PRAGMA user_version=1",
        ),
        (
            "newer",
            "PRAGMA application_id=0x41525448; PRAGMA user_version=2",
        ),
        (
            "foreign",
            "PRAGMA application_id=0x10203040; PRAGMA user_version=1",
        ),
    ] {
        let file = dir.path().join(kind);
        rusqlite::Connection::open(&file)?.execute_batch(setup)?;
        let before = fs::read(&file)?;
        assert!(Database::open(&file).is_err());
        assert_eq!(fs::read(&file)?, before);
    }
    let file = dir.path().join("wrong-columns");
    Database::open(&file)?.import_csv(csv(ROW).as_bytes())?;
    rusqlite::Connection::open(&file)?
        .execute_batch("ALTER TABLE bars RENAME COLUMN volume TO quantity")?;
    let before = fs::read(&file)?;
    assert!(Database::open(&file).is_err());
    assert_eq!(fs::read(&file)?, before);
    Ok(())
}

#[cfg(unix)]
#[test]
fn files_are_private_and_symlinks_are_rejected() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempdir()?;
    let workspace = dir.path().join("private/prices");
    drop(Database::open(&workspace)?);
    for path in [workspace.as_path(), workspace.parent().unwrap()] {
        assert_eq!(fs::metadata(path)?.permissions().mode() & 0o077, 0);
    }
    let link = dir.path().join("alias");
    symlink(&workspace, &link)?;
    assert!(Database::open(link).is_err());
    let hard = dir.path().join("hard");
    fs::hard_link(&workspace, &hard)?;
    assert!(Database::open(hard).is_err());
    assert!(Database::open(workspace).is_err());
    Ok(())
}

#[test]
fn cutoff_precedes_decoding_and_exposes_no_write_path() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("research.sqlite3");
    Database::open(&path)?.import_csv(csv(ROW).as_bytes())?;
    // A future damaged date would fail checked_bar if it reached the visitor.
    rusqlite::Connection::open(&path)?.execute(
        "INSERT INTO bars VALUES ('NSE:ALPHA','2025-02-30',10,10,10,10,10)",
        [],
    )?;
    let before = fs::read(&path)?;
    let db = Database::open_read_only(&path)?;
    assert!(db.watch_add("never created", "NSE:ALPHA").is_err());
    let mut visits = 0;
    db.for_each_history_through(Some("2025-01-03"), |history| {
        assert_eq!(history, [sample()]);
        visits += 1;
        Ok(())
    })?;
    assert_eq!(visits, 1);
    db.for_each_history_through(Some("2025-01-02"), |_| panic!("future rows visited"))?;
    for date in ["2025-02-29", "2025-03-01"] {
        let err = db.for_each_history_through(Some(date), |_| panic!("bad date"));
        assert!(err.unwrap_err().to_string().contains("YYYY-MM-DD"));
    }
    assert!(db.for_each_history(|_| Ok(())).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}

#[test]
fn dated_scan_visits_one_group_at_a_time_in_one_snapshot() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("snapshots.sqlite3");
    let mut rows = Vec::new();
    for i in (0..128).rev() {
        let row = ROW.replace("ALPHA", &format!("STOCK{i:03}"));
        rows.push(row.replace("01-03", "01-06"));
        rows.push(row.clone());
        rows.push(row.replace("01-03", "01-02"));
    }
    Database::open(&path)?.import_csv(csv(&rows.join("\n")).as_bytes())?;
    rusqlite::Connection::open(&path)?.pragma_update(None, "journal_mode", "WAL")?;
    // Dated file screens reject WAL before opening any sidecars. The same
    // scan on a normal connection lets us commit during the callback.
    assert!(Database::open_read_only(&path).is_err());
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    let reader = Database::open(&path)?;
    let writer = Database::open(&path)?;
    let mut visited = 0;
    reader.for_each_history_through(Some("2025-01-03"), |bars| {
        assert_eq!(bars.len(), 2);
        assert_eq!(bars[0].date, "2025-01-02");
        assert_eq!(bars[1].date, "2025-01-03");
        assert_eq!(bars[0].instrument, format!("NSE:STOCK{visited:03}"));
        assert_eq!(bars[0].instrument, bars[1].instrument);
        if visited == 0 {
            writer.import_csv(csv(&ROW.replace("ALPHA", "ZZZ")).as_bytes())?;
        }
        visited += 1;
        Ok(())
    })?;
    assert_eq!(visited, 128);
    assert_eq!(reader.instruments()?.len(), 129);
    Ok(())
}

#[test]
fn scoped_scan_pins_membership_and_prices_before_decoding() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("scope.sqlite3");
    let writer = Database::open(&path)?;
    for symbol in ["ALPHA", "BETA", "GAMMA", "DELTA"] {
        writer.import_csv(csv(&ROW.replace("ALPHA", symbol)).as_bytes())?;
    }
    for member in ["NSE:ALPHA", "NSE:BETA", "NSE:GAMMA", "NSE:ABSENT"] {
        writer.watch_add("Focus", member)?;
    }
    drop(writer);
    // An invalid date in an unrelated symbol and one in a future row
    // must never reach checked_bar during a scoped, dated scan.
    let conn = rusqlite::Connection::open(&path)?;
    conn.execute_batch(
        "INSERT INTO bars VALUES ('NSE:OTHER','2025-01-00',10,10,10,10,10);
         INSERT INTO bars VALUES ('NSE:ALPHA','2025-02-30',10,10,10,10,10);",
    )?;
    // WAL only for a concurrent writer in this data-layer test. The CLI
    // still uses open_read_only, which rejects WAL before creating sidecars.
    conn.pragma_update(None, "journal_mode", "WAL")?;
    drop(conn);
    let reader = Database::open(&path)?;
    let writer = Database::open(&path)?;
    let cutoff = Some("2025-01-03");
    let list = Some("Focus");
    assert!(
        reader
            .for_each_scoped_history(cutoff, None, |_| Ok(()))
            .is_err()
    );
    assert!(
        reader
            .for_each_scoped_history(None, list, |_| Ok(()))
            .is_err()
    );
    let mut visited = Vec::new();
    let members = reader.for_each_watchlist_history(cutoff, "Focus", |bars| {
        if visited.is_empty() {
            writer.watch_remove("Focus", "NSE:GAMMA")?;
            writer.watch_add("Focus", "NSE:DELTA")?;
            writer.watch_add("Focus", "NSE:UNPRICED")?;
            writer.import_csv(csv(&ROW.replace("ALPHA", "ABSENT")).as_bytes())?;
        }
        visited.push(bars[0].instrument.clone());
        Ok(())
    })?;
    assert_eq!(members, 4);
    assert_eq!(visited, ["NSE:ALPHA", "NSE:BETA", "NSE:GAMMA"]);
    visited.clear();
    reader.for_each_scoped_history(cutoff, list, |bars| {
        visited.push(bars[0].instrument.clone());
        Ok(())
    })?;
    assert_eq!(
        visited,
        ["NSE:ABSENT", "NSE:ALPHA", "NSE:BETA", "NSE:DELTA"]
    );
    assert_eq!(
        reader.for_each_watchlist_history(cutoff, "Focus", |_| Ok(()))?,
        5
    );
    assert!(
        reader
            .for_each_watchlist_history(cutoff, "Missing", |_| Ok(()))
            .is_err()
    );
    Ok(())
}
