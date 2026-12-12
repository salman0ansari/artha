use anyhow::Result;
use artha_views::{ChartStyle, RANGES, SavedView, Views, views_path};
use rusqlite::Connection;
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};
use tempfile::tempdir;

fn preset(name: &str) -> SavedView {
    SavedView::new(name, " nse:alpha ", 60, ChartStyle::Candles).unwrap()
}

#[test]
fn exact_labels_sorted_and_never_overwritten_implicitly() -> Result<()> {
    let views = Views::memory()?;
    let focus = preset("Focus");
    let lower = preset("focus");
    let literal = preset("Desk's 50%_");
    let hindi = preset("बाजार");
    for view in [&hindi, &lower, &focus, &literal] {
        views.save(view)?;
        assert_eq!(views.open(&view.name)?, *view);
    }
    assert_eq!(
        views.list()?,
        [literal.clone(), focus.clone(), lower.clone(), hindi.clone()]
    );
    assert_eq!(focus.instrument, "NSE:ALPHA");
    let replacement = SavedView::new("Focus", "bse:900001", 20, ChartStyle::Line)?;
    assert!(views.save(&replacement).is_err());
    assert_eq!(views.open("Focus")?, focus);
    for wrong in ["FOCUS", "Foc", "Focus ", "Desk%", "%"] {
        assert!(views.open(wrong).is_err());
        assert!(views.delete(wrong).is_err());
    }
    views.update(&replacement)?;
    assert_eq!(views.open("Focus")?, replacement);
    assert_eq!(views.open("focus")?, lower);
    views.delete("Focus")?;
    assert!(views.update(&replacement).is_err());
    assert!(views.delete("Focus").is_err());
    assert_eq!(views.list()?, [literal, lower, hindi]);
    Ok(())
}

#[test]
fn validation_is_repeated_on_mutation() -> Result<()> {
    for value in ["candles", "line"] {
        let style: ChartStyle = value.parse()?;
        assert_eq!(style.to_string(), value);
        for sessions in RANGES {
            SavedView::new("Study 1", "NSE:A&B", sessions, style)?;
        }
    }
    assert!("unsupported".parse::<ChartStyle>().is_err());
    assert!(SavedView::new("Desk", "NSE:ALPHA", 0, ChartStyle::Line).is_err());
    assert!(SavedView::new("Desk", "NSE:ALPHA", 30, ChartStyle::Line).is_err());
    assert!(SavedView::new("Desk", "BSE:ABC", 60, ChartStyle::Line).is_err());
    for name in [
        "",
        " ",
        " Focus",
        "Focus ",
        "Two\nlines",
        "nul\0",
        "ab\u{202e}cd",
        "x\u{2028}y",
        "/tmp/secret",
        "C:\\Users\\private",
        "a/b",
        &"क".repeat(65),
    ] {
        assert!(SavedView::new(name, "NSE:ALPHA", 60, ChartStyle::Line).is_err());
    }
    let views = Views::memory()?;
    let original = preset(&"क".repeat(64));
    views.save(&original)?;
    let mut edited = original.clone();
    edited.sessions = usize::MAX;
    assert!(views.update(&edited).is_err());
    edited.sessions = 5;
    edited.instrument = "nse:alpha".into();
    assert!(views.update(&edited).is_err());
    edited.name = "Another".into();
    assert!(views.save(&edited).is_err());
    assert_eq!(views.list()?, [original]);
    Ok(())
}

#[test]
fn reopening_is_scoped_to_filename_and_keeps_market_bytes_private() -> Result<()> {
    let dir = tempdir()?;
    let market = dir.path().join("private-workspace.db");
    let other = market.with_extension("sqlite3");
    let path = views_path(&market)?;
    assert_eq!(path, dir.path().join("private-workspace.db.views.sqlite3"));
    assert!(Views::existing_for(&market)?.is_none());
    assert!(!path.exists());
    fs::write(&market, b"synthetic private data")?;
    let original = preset("Morning");
    Views::open_for(&market)?.save(&original)?;
    let views = Views::existing_for(&market)?.unwrap();
    assert_eq!(views.list()?, [original]);
    assert!(Views::open_for(&other)?.list()?.is_empty());
    assert!(!other.exists());
    let updated = SavedView::new("Morning", "NSE:BETA", 250, ChartStyle::Line)?;
    views.update(&updated)?;
    drop(views);
    assert_eq!(Views::open_for(&market)?.open("Morning")?, updated);
    Views::open_for(&market)?.delete("Morning")?;
    assert!(Views::open_for(&market)?.list()?.is_empty());
    assert_eq!(fs::read(market)?, b"synthetic private data");
    let contents = fs::read(path)?;
    let text = String::from_utf8_lossy(&contents);
    assert!(!text.contains("private-workspace"));
    assert!(!text.contains("synthetic private data"));
    Ok(())
}

#[test]
fn two_writers_cannot_clobber_an_existing_name() -> Result<()> {
    let dir = tempdir()?;
    let market = dir.path().join("local.db");
    let barrier = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for sessions in [5, 250] {
        let views = Views::open_for(&market)?;
        let barrier = Arc::clone(&barrier);
        handles.push(thread::spawn(move || {
            let mut v = preset("Focus");
            v.sessions = sessions;
            barrier.wait();
            views.save(&v).map(|()| v)
        }));
    }
    let mut winners = Vec::new();
    for handle in handles {
        match handle.join().unwrap() {
            Ok(v) => winners.push(v),
            Err(e) => assert!(e.to_string().contains("already exists")),
        }
    }
    assert_eq!(winners.len(), 1);
    assert_eq!(Views::open_for(&market)?.list()?, winners);
    Ok(())
}

#[test]
fn rejects_foreign_or_changed_files_without_replacing_them() -> Result<()> {
    for path in ["", ":memory:", "file:test?mode=memory"] {
        assert!(views_path(path).is_err());
    }
    let dir = tempdir()?;
    for name in ["empty", "text", "foreign", "future", "altered"] {
        let market = dir.path().join(name);
        let path = views_path(&market)?;
        let file = tempfile::NamedTempFile::new_in(dir.path())?;
        match name {
            "text" => fs::write(file.path(), b"not a database")?,
            "foreign" => Connection::open(file.path())?.execute_batch("CREATE TABLE unrelated(x)")?,
            "future" => Connection::open(file.path())?
                .execute_batch("PRAGMA application_id=0x41525657; PRAGMA user_version=99;")?,
            "altered" => Connection::open(file.path())?.execute_batch(
                "PRAGMA application_id=0x41525657; PRAGMA user_version=1;
                 CREATE TABLE saved_views(name TEXT PRIMARY KEY COLLATE NOCASE, instrument, sessions, style);",
            )?,
            _ => (),
        }
        file.persist_noclobber(&path)?;
        let before = fs::read(&path)?;
        assert!(Views::open_for(&market).is_err());
        assert_eq!(fs::read(path)?, before);
    }
    fs::write(dir.path().join("test.views.sqlite3-wal"), b"orphan")?;
    assert!(Views::open_for(dir.path().join("test")).is_err());
    assert!(!dir.path().join("test.views.sqlite3").exists());
    Ok(())
}

#[test]
fn noncanonical_stored_keys_never_silently_select_a_different_symbol() -> Result<()> {
    let dir = tempdir()?;
    let market = dir.path().join("market");
    Views::open_for(&market)?.save(&preset("Desk"))?;
    Connection::open(views_path(&market)?)?
        .execute("UPDATE saved_views SET instrument='nse:other'", [])?;
    let views = Views::open_for(&market)?;
    assert!(views.open("Desk").is_err());
    assert!(views.list().is_err());
    Ok(())
}

#[cfg(unix)]
#[test]
fn private_permissions_and_no_aliases() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempdir()?;
    let market = dir.path().join("private/market");
    let path = views_path(&market)?;
    Views::open_for(&market)?.save(&preset("Desk"))?;
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    assert_eq!(
        fs::metadata(path.parent().unwrap())?.permissions().mode() & 0o777,
        0o700
    );
    let alias = dir.path().join("alias");
    symlink(&path, views_path(&alias)?)?;
    assert!(Views::open_for(&alias).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    assert!(Views::open_for(&market).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let linked = dir.path().join("hardlink");
    fs::hard_link(&path, views_path(&linked)?)?;
    assert!(Views::open_for(&linked).is_err());
    assert!(Views::open_for(&market).is_err());
    Ok(())
}
