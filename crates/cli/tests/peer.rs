use std::{path::Path, process::Command};

fn demo(db: &Path, args: &[&str]) -> serde_json::Value {
    let output = Command::new(env!("CARGO_BIN_EXE_artha"))
        .env("ARTHA_DB", db)
        .args(args)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    serde_json::from_slice(&output.stdout).unwrap()
}

#[test]
fn peer_comparison_keeps_missing_endpoints_and_stays_offline() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("missing.sqlite3");
    let raw = demo(
        &db,
        &[
            "--demo",
            "--json",
            "market",
            "compare",
            "--benchmark",
            "NSE:ALPHA",
            "--from",
            "2025-05-08",
            "--through",
            "2025-05-09",
            "NSE:BETA",
            "NSE:NOHISTORY",
        ],
    );
    assert_eq!(raw["synthetic_demo"], true);
    assert_eq!(raw["data"]["benchmark"]["instrument"], "NSE:ALPHA");
    assert_eq!(raw["data"]["complete"], 1);
    assert_eq!(raw["data"]["rows"][0]["rank"], 1);
    assert_eq!(raw["data"]["rows"][1]["instrument"], "NSE:NOHISTORY");
    assert_eq!(raw["data"]["rows"][1]["status"], "missing_both");
    assert_eq!(
        raw["data"]["rows"][1]["return_pct"],
        serde_json::Value::Null
    );
    assert!(!db.exists());
}
