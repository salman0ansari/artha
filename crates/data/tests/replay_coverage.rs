use artha_data::{Database, ReplayInput};
use rusqlite::Connection;
use std::fs;

#[test]
fn wal_files_are_rejected_without_creating_shared_memory_or_journals() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("wal.sqlite3");
    drop(Database::open(&path).unwrap());
    {
        let db = Connection::open(&path).unwrap();
        db.pragma_update(None, "journal_mode", "WAL").unwrap();
    }
    let original = fs::read(&path).unwrap();
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
    let result = ReplayInput::Workspace(&path).coverage("NSE:TEST", None, None, 2);
    assert!(result.unwrap_err().to_string().contains("WAL"));
    assert_eq!(fs::read(&path).unwrap(), original);
    assert_eq!(fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn inspection_does_not_adopt_partial_schemas_or_skip_invalid_eligible_rows() {
    let dir = tempfile::tempdir().unwrap();
    let partial = dir.path().join("partial.sqlite3");
    Connection::open(&partial)
        .unwrap()
        .execute_batch("PRAGMA application_id=0x41525448; PRAGMA user_version=1;")
        .unwrap();
    let original = fs::read(&partial).unwrap();
    assert!(
        ReplayInput::Workspace(&partial)
            .coverage("NSE:TEST", None, None, 2)
            .is_err()
    );
    assert_eq!(fs::read(&partial).unwrap(), original);

    let path = dir.path().join("damaged.sqlite3");
    drop(Database::open(&path).unwrap());
    Connection::open(&path)
        .unwrap()
        .execute_batch(
            "INSERT INTO bars VALUES ('NSE:TEST','2025-02-30',10,10,10,10,10);
         INSERT INTO bar_sources VALUES ('NSE:TEST','2025-02-30','synthetic-only');",
        )
        .unwrap();
    let result = ReplayInput::Workspace(&path).coverage("NSE:TEST", Some("2025-03-01"), None, 2);
    assert!(result.unwrap_err().to_string().contains("YYYY-MM-DD"));
}
