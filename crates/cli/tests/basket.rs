use std::process::Command;

#[test]
fn compare_distinct_named_benchmark_without_ranking_it() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("unused.sqlite3");
    let out = Command::new(env!("CARGO_BIN_EXE_artha"))
        .env("ARTHA_DB", &db)
        .args([
            "--demo",
            "--json",
            "lab",
            "basket",
            "NSE:ALPHA",
            "NSE:BETA",
            "NSE:GAMMA",
            "--mode",
            "momentum",
            "--lookback",
            "20",
            "--top",
            "2",
            "--benchmark",
            "BSE:900001",
        ])
        .output()
        .unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let data: serde_json::Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(data["data"]["benchmark_instrument"], "BSE:900001");
    assert_eq!(data["data"]["universe"].as_array().unwrap().len(), 3);
    assert!(data["data"]["excess_vs_named_pp"].is_number());
    assert!(!db.exists());
}
