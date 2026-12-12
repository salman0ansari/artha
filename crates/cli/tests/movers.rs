use std::{path::Path, process::Command};

#[test]
fn dated_demo_movers_have_both_directions_and_equal_weight_sectors() {
    let tmp = tempfile::tempdir().unwrap();
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../overview/tests/fixtures/sectors.csv");
    let db = tmp.path().join("unused.sqlite3");
    let result = Command::new(env!("CARGO_BIN_EXE_artha"))
        .env("ARTHA_DB", &db)
        .args([
            "--demo",
            "--json",
            "market",
            "movers",
            file.to_str().unwrap(),
            "2025-05-08",
            "--limit",
            "1",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&result.stdout).unwrap();
    assert_eq!(payload["synthetic_demo"], true);
    assert_eq!(payload["data"]["gainers"][0]["instrument"], "NSE:ALPHA");
    assert_eq!(payload["data"]["losers"][0]["instrument"], "NSE:BETA");
    assert_eq!(payload["data"]["heatmap"].as_array().unwrap().len(), 2);
    assert!(!db.exists());
}
