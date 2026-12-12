use std::process::Command;

#[test]
fn synthetic_currency_gaps_remain_explicit_and_workspace_is_unopened() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("unused.sqlite3");
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_artha"))
            .env("ARTHA_DB", &db)
            .args(args)
            .output()
            .unwrap()
    };
    let series = call(&["--demo", "--json", "crypto", "list"]);
    assert!(
        series.status.success(),
        "{}",
        String::from_utf8_lossy(&series.stderr)
    );
    let series: serde_json::Value = serde_json::from_slice(&series.stdout).unwrap();
    assert_eq!(series["synthetic_demo"], true);
    assert!(
        series["data"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s["key"] == "DEMO:BTC/INR@1d")
    );
    let view = call(&[
        "--demo",
        "--json",
        "crypto",
        "history",
        "DEMO:ETH/BTC@1h",
        "--limit",
        "3",
    ]);
    assert!(
        view.status.success(),
        "{}",
        String::from_utf8_lossy(&view.stderr)
    );
    let view: serde_json::Value = serde_json::from_slice(&view.stdout).unwrap();
    assert_eq!(view["data"]["base"], "ETH");
    assert_eq!(view["data"]["quote"], "BTC");
    assert_eq!(view["data"]["rows"].as_array().unwrap().len(), 3);
    assert_eq!(view["data"]["missing_within_window"], 2);
    assert!(view["data"]["rows"][0]["close"].is_string());
    assert!(!db.exists());
}
