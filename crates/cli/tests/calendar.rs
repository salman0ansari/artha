use std::{path::Path, process::Command};

#[test]
fn calendar_filters_a_real_local_watchlist_and_does_not_create_a_missing_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("research.sqlite3");
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/fixtures/calendar.csv");
    let args = [
        "--json",
        "calendar",
        file.to_str().unwrap(),
        "2025-08-15",
        "2025-09-25",
        "--watchlist",
        "focus",
        "--kind",
        "earnings",
    ];
    let call = |argv: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_artha"))
            .env("ARTHA_DB", &db)
            .args(argv)
            .output()
            .unwrap()
    };
    let missing = call(&args);
    assert!(!missing.status.success());
    assert!(!db.exists());
    assert!(
        call(&["watch", "add", "focus", "NSE:ALPHA"])
            .status
            .success()
    );
    let scheduled = call(&args);
    assert!(scheduled.status.success(), "{:?}", scheduled.stderr);
    let payload: serde_json::Value = serde_json::from_slice(&scheduled.stdout).unwrap();
    let rows = payload["data"].as_array().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["event_id"], "alpha-brief");
    assert_eq!(rows[0]["event_date"], "2025-08-28");
    assert_eq!(rows[0]["kind"], "earnings");
}
