use anyhow::Result;
use artha_domain::Bar;
use artha_portfolio::{
    Action,
    Book::{Paper, Portfolio},
    Ledger, ledger_path,
};
use rusqlite::Connection;
use std::{
    fs,
    sync::{Arc, Barrier},
    thread,
};
use tempfile::tempdir;

const DAY: &str = "2024-02-29";
const KEY: &str = "NSE:DEMO";

fn deposit(amount_paise: i64) -> Action {
    Action::Deposit { amount_paise }
}
fn withdraw(amount_paise: i64) -> Action {
    Action::Withdraw { amount_paise }
}
fn buy(instrument: &str, quantity: i64, price_paise: i64, fees_paise: i64) -> Action {
    Action::Buy {
        instrument: instrument.into(),
        quantity,
        price_paise,
        fees_paise,
    }
}
fn sell(quantity: i64, price_paise: i64, fees_paise: i64) -> Action {
    Action::Sell {
        instrument: KEY.into(),
        quantity,
        price_paise,
        fees_paise,
    }
}
fn close(symbol: &str, day: &str, price: i64) -> Bar {
    Bar {
        instrument: symbol.into(),
        date: day.into(),
        open_paise: price,
        high_paise: price,
        low_paise: price,
        close_paise: price,
        volume: 1,
    }
}

#[test]
fn fifo_realized_and_marked_gains_reconcile_to_cash() -> Result<()> {
    let ledger = Ledger::memory()?;
    ledger.post(Portfolio, DAY, deposit(1_000))?;
    let first = ledger.post(Portfolio, DAY, buy(" nse:demo ", 3, 101, 2))?;
    assert_eq!(first.action, buy(KEY, 3, 101, 2));
    ledger.post(Portfolio, DAY, buy(KEY, 2, 99, 1))?;
    // Per-share basis: [102, 102, 101] then [100, 99].
    ledger.post(Portfolio, DAY, sell(1, 200, 2))?;
    let s = ledger.snapshot(Portfolio)?;
    assert_eq!((s.realized_paise, s.positions[0].cost_paise), (96, 402));
    ledger.post(Portfolio, DAY, sell(3, 100, 1))?;
    let s = ledger.snapshot(Portfolio)?;
    assert_eq!((s.cash_paise, s.realized_paise), (993, 92));
    assert_eq!(
        (s.positions[0].quantity, s.positions[0].cost_paise),
        (1, 99)
    );
    let v = s.mark(&[close(KEY, DAY, 90)])?;
    assert_eq!(
        (v.market_value_paise, v.equity_paise),
        (Some(90), Some(1083))
    );
    assert_eq!(
        (v.unrealized_paise, v.total_pnl_paise),
        (Some(-9), Some(83))
    );
    ledger.post(Portfolio, DAY, sell(1, 90, 1))?;
    ledger.post(Portfolio, DAY, withdraw(1082))?;
    let s = ledger.snapshot(Portfolio)?;
    assert!(s.positions.is_empty());
    assert_eq!(
        (s.cash_paise, s.net_deposits_paise, s.realized_paise),
        (0, -82, 82)
    );
    assert_eq!(s.mark(&[])?.total_pnl_paise, Some(82));
    Ok(())
}

#[test]
fn missing_or_pre_entry_prices_are_not_silently_valued() -> Result<()> {
    let ledger = Ledger::memory()?;
    for a in [
        deposit(1000),
        buy(KEY, 2, 100, 0),
        buy("BSE:900001", 1, 90, 0),
    ] {
        ledger.post(Paper, DAY, a)?;
    }
    let s = ledger.snapshot(Paper)?;
    let bars = [
        close(KEY, "2024-03-01", 123),
        close(KEY, DAY, 100),
        close("BSE:900001", "2024-02-28", 90),
    ];
    let v = s.mark(&bars)?;
    assert_eq!(v.positions[0].close_date.as_deref(), Some("2024-02-28"));
    assert_eq!(v.positions[0].market_value_paise, None);
    assert_eq!(v.positions[1].market_value_paise, Some(246));
    assert_eq!(
        (v.market_value_paise, v.equity_paise, v.total_pnl_paise),
        (None, None, None)
    );
    let v = s.mark(&bars[..2])?;
    assert_eq!(v.positions[0].close_date, None);
    assert_eq!(v.unrealized_paise, None);
    assert!(
        s.mark(&[close(KEY, DAY, 123), close(KEY, DAY, 124)])
            .is_err()
    );
    assert!(s.mark(&[close(KEY, DAY, -100)]).is_err());
    Ok(())
}

#[test]
fn failed_posts_never_consume_a_sequence_or_change_a_balance() -> Result<()> {
    let ledger = Ledger::memory()?;
    ledger.post(Paper, DAY, deposit(500))?;
    ledger.post(Paper, DAY, buy(KEY, 1, 100, 0))?;
    let before = ledger.snapshot(Paper)?;
    for bad in [
        deposit(0),
        withdraw(-1),
        withdraw(401),
        buy("NSE:", 1, 1, 0),
        buy(KEY, -1, 100, 0),
        buy(KEY, 1, 0, 0),
        buy(KEY, 1, 400, 1),
        buy(KEY, 1, 1, -1),
        sell(0, 1, 0),
        sell(2, 1, 0),
        sell(1, 1, 2),
    ] {
        assert!(ledger.post(Paper, DAY, bad).is_err());
    }
    for date in ["2024-02-28", "2024-02-30", "2024-3-01"] {
        assert!(ledger.post(Paper, date, deposit(1)).is_err());
    }
    assert_eq!(ledger.snapshot(Paper)?, before);
    assert_eq!(ledger.post(Paper, DAY, withdraw(400))?.sequence, 3);
    assert!(ledger.post(Portfolio, DAY, sell(1, 99, 0)).is_err());
    assert!(ledger.history(Portfolio)?.is_empty());
    Ok(())
}

#[test]
fn overflow_is_an_error_not_a_wrap_or_a_saturation() -> Result<()> {
    let ledger = Ledger::memory()?;
    ledger.post(Paper, DAY, deposit(i64::MAX))?;
    for a in [
        deposit(1),
        buy(KEY, i64::MAX, 2, 0),
        buy(KEY, 1, i64::MAX, 1),
    ] {
        assert!(ledger.post(Paper, DAY, a).is_err());
    }
    ledger.post(Paper, DAY, buy(KEY, 2, 1, 0))?;
    let s = ledger.snapshot(Paper)?;
    assert_eq!(s.cash_paise, i64::MAX - 2);
    assert!(s.mark(&[close(KEY, DAY, i64::MAX)]).is_err());
    assert!(s.mark(&[close(KEY, DAY, 2)]).is_err());
    assert!(ledger.post(Paper, DAY, sell(1, 3, 0)).is_err());
    assert_eq!(ledger.snapshot(Paper)?, s);
    Ok(())
}

#[test]
fn reopen_replays_each_book_and_normal_sql_cannot_rewrite_entries() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("market.db");
    fs::write(&path, b"synthetic market placeholder")?;
    let sidecar = ledger_path(&path)?;
    assert_eq!(sidecar, dir.path().join("market.db.ledger.sqlite3"));
    let ledger = Ledger::open_for(&path)?;
    ledger.post(Portfolio, DAY, deposit(100))?;
    let first = ledger.post(Paper, "2023-01-02", deposit(500))?;
    assert_eq!(first.sequence, 1);
    ledger.post(Paper, DAY, buy(KEY, 3, 10, 1))?;
    ledger.post(Paper, DAY, sell(2, 12, 0))?;
    let before = ledger.snapshot(Paper)?;
    drop(ledger);
    let db = Connection::open(&sidecar)?;
    for sql in [
        "UPDATE entries SET paise=1",
        "DELETE FROM entries",
        "INSERT OR REPLACE INTO entries SELECT * FROM entries",
    ] {
        assert!(db.execute(sql, []).is_err());
    }
    drop(db);
    let ledger = Ledger::open_for(&path)?;
    assert_eq!(ledger.history(Paper)?[0], first);
    assert_eq!(ledger.snapshot(Paper)?, before);
    assert_eq!(ledger.snapshot(Portfolio)?.cash_paise, 100);
    assert_eq!(fs::read(path)?, b"synthetic market placeholder");
    Ok(())
}

#[test]
fn two_process_style_connections_cannot_double_spend() -> Result<()> {
    let dir = tempdir()?;
    let path = dir.path().join("market.db");
    Ledger::open_for(&path)?.post(Paper, DAY, deposit(100))?;
    let start = Arc::new(Barrier::new(2));
    let mut handles = Vec::new();
    for _ in 0..2 {
        let ledger = Ledger::open_for(&path)?;
        let start = start.clone();
        handles.push(thread::spawn(move || {
            start.wait();
            ledger.post(Paper, DAY, withdraw(100))
        }));
    }
    let mut ok = 0;
    for handle in handles {
        match handle.join().unwrap() {
            Ok(entry) => {
                assert_eq!(entry.sequence, 2);
                ok += 1;
            }
            Err(e) => assert_eq!(e.to_string(), "insufficient cash"),
        }
    }
    assert_eq!(ok, 1);
    let ledger = Ledger::open_for(&path)?;
    assert_eq!(ledger.history(Paper)?.len(), 2);
    assert_eq!(ledger.snapshot(Paper)?.cash_paise, 0);
    assert!(!path.exists());
    Ok(())
}

#[test]
fn rejects_foreign_files_and_schema_versions_without_adopting_them() -> Result<()> {
    let dir = tempdir()?;
    assert!(ledger_path(":memory:").is_err());
    for name in ["empty", "text", "sqlite", "future"] {
        let workspace = dir.path().join(name);
        let path = ledger_path(&workspace)?;
        let file = tempfile::NamedTempFile::new_in(dir.path())?;
        match name {
            "text" => fs::write(file.path(), b"unrelated")?,
            "sqlite" => Connection::open(file.path())?.execute_batch("CREATE TABLE other(x)")?,
            "future" => Connection::open(file.path())?
                .execute_batch("PRAGMA application_id=0x41524C47; PRAGMA user_version=99;")?,
            _ => (),
        }
        file.persist_noclobber(&path)?;
        let original = fs::read(&path)?;
        assert!(Ledger::existing_for(&workspace).is_err());
        assert!(Ledger::open_for(&workspace).is_err());
        assert_eq!(fs::read(path)?, original);
    }
    fs::write(dir.path().join("test.ledger.sqlite3-journal"), b"orphan")?;
    assert!(Ledger::open_for(dir.path().join("test")).is_err());
    assert!(!dir.path().join("test.ledger.sqlite3").exists());
    Ok(())
}

#[cfg(unix)]
#[test]
fn private_creation_and_link_rejection() -> Result<()> {
    use std::os::unix::fs::{PermissionsExt, symlink};
    let dir = tempdir()?;
    let workspace = dir.path().join("private/market");
    let path = ledger_path(&workspace)?;
    drop(Ledger::open_for(&workspace)?);
    assert_eq!(fs::metadata(&path)?.permissions().mode() & 0o777, 0o600);
    assert_eq!(
        fs::metadata(path.parent().unwrap())?.permissions().mode() & 0o777,
        0o700
    );
    let link = dir.path().join("linked");
    symlink(&path, ledger_path(&link)?)?;
    assert!(Ledger::existing_for(&link).is_err());
    assert!(Ledger::open_for(&link).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o644))?;
    assert!(Ledger::existing_for(&workspace).is_err());
    assert!(Ledger::open_for(&workspace).is_err());
    fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
    let alias = dir.path().join("alias");
    fs::hard_link(&path, ledger_path(&alias)?)?;
    assert!(Ledger::existing_for(&alias).is_err());
    assert!(Ledger::open_for(&alias).is_err());
    Ok(())
}

#[test]
fn inspecting_absent_ledgers_creates_no_files_or_directories() -> Result<()> {
    let dir = tempdir()?;
    let nested = dir.path().join("not-created/market.db");
    assert!(Ledger::existing_for(&nested)?.is_none());
    assert_eq!(fs::read_dir(dir.path())?.count(), 0);

    let workspace = dir.path().join("market.db");
    fs::write(&workspace, b"synthetic market placeholder")?;
    assert!(Ledger::existing_for(&workspace)?.is_none());
    assert_eq!(fs::read(&workspace)?, b"synthetic market placeholder");
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    assert!(Ledger::existing_for(":memory:").is_err());
    assert!(Ledger::existing_for(dir.path()).is_err());
    Ok(())
}

#[test]
fn existing_ledger_is_read_only_and_does_not_seed_either_book() -> Result<()> {
    let dir = tempdir()?;
    let workspace = dir.path().join("market.db");
    let sidecar = ledger_path(&workspace)?;
    let writer = Ledger::open_for(&workspace)?;
    let first = writer.post(Portfolio, DAY, deposit(500))?;
    let before = fs::read(&sidecar)?;
    let reader = Ledger::existing_for(&workspace)?.expect("existing sidecar");
    assert_eq!(reader.history(Portfolio)?, vec![first]);
    assert_eq!(reader.snapshot(Portfolio)?.cash_paise, 500);
    assert!(reader.history(Paper)?.is_empty());
    assert_eq!(reader.snapshot(Paper)?.cash_paise, 0);
    for book in [Paper, Portfolio] {
        let err = reader.post(book, DAY, deposit(100)).unwrap_err();
        assert_eq!(err.to_string(), "ledger is read-only");
    }
    assert_eq!(fs::read(&sidecar)?, before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    assert!(!workspace.exists());

    // Reads use normal SQLite snapshots, not an immutable-file shortcut.
    writer.post(Portfolio, DAY, withdraw(400))?;
    assert_eq!(reader.snapshot(Portfolio)?.cash_paise, 100);
    assert!(writer.history(Paper)?.is_empty());
    Ok(())
}

#[test]
fn read_only_open_rejects_a_lookalike_schema_without_repairing_it() -> Result<()> {
    let dir = tempdir()?;
    let workspace = dir.path().join("market.db");
    let path = ledger_path(&workspace)?;
    drop(Ledger::open_for(&workspace)?);
    // Keep the application ID, version, table and trigger names unchanged.
    Connection::open(&path)?.execute_batch(
        "DROP TRIGGER no_delete;
         CREATE TRIGGER no_delete BEFORE DELETE ON entries BEGIN SELECT 1; END;",
    )?;
    let before = fs::read(&path)?;
    assert!(Ledger::existing_for(&workspace).is_err());
    assert_eq!(fs::read(&path)?, before);
    assert_eq!(fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
