use std::{fs, path::Path, process::Command};

#[test]
fn lab_refuses_research_only_observations_even_if_the_recipe_is_valid() {
    let files = tempfile::tempdir().unwrap();
    let db = files.path().join("lab.sqlite3");
    let csv = files.path().join("synthetic-restricted.csv");
    fs::write(
        &csv,
        "instrument,date,open,high,low,close,volume,source\n\
        NSE:TEST,2025-01-01,10.00,11.00,9.00,10.00,1000,nse-udiff-local:synthetic\n\
        NSE:TEST,2025-01-02,10.00,11.00,9.00,10.00,1000,nse-udiff-local:synthetic\n",
    )
    .unwrap();
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_artha"))
            .env("ARTHA_DB", &db)
            .env_remove("ARTHA_UPSTOX_ACCESS_TOKEN")
            .args(args)
            .output()
            .unwrap()
    };
    assert!(call(&["import", csv.to_str().unwrap()]).status.success());
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/strategy-demo.json");
    let args = [
        "lab",
        "run",
        "NSE:TEST",
        "--plugin",
        plugin.to_str().unwrap(),
        "--strategy",
        "hold",
    ];
    let run = call(&args);
    assert!(!run.status.success());
    assert!(run.stdout.is_empty());
    assert!(String::from_utf8_lossy(&run.stderr).contains("not available for simulation"));
}

#[test]
fn single_equity_risk_keeps_the_benchmark_separate_and_short_windows_undefined() {
    let files = tempfile::tempdir().unwrap();
    let plugin = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/strategy-demo.json");
    let call = |recipe: &str, extra: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_artha"))
            .env_clear()
            .env("ARTHA_DB", files.path().join("unused.sqlite3"))
            .args(["--demo", "lab", "run", "NSE:ALPHA", "--plugin"])
            .arg(&plugin)
            .args(["--strategy", recipe])
            .args(extra)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        out.stdout
    };

    let full: serde_json::Value = serde_json::from_slice(&call("trend", &["--json"])).unwrap();
    assert_eq!(full["synthetic_demo"], true);
    let data = &full["data"];
    assert_eq!(
        data["simulation"]["result"]["equity"]
            .as_array()
            .unwrap()
            .len(),
        90
    );
    let model = &data["risk"]["model"];
    assert_eq!(model["return_count"], 89);
    assert_eq!(model["undefined_returns"], 0);
    assert_eq!(model["sample_volatility_pct"], 0.0);
    assert_eq!(model["downside_rms_pct"], 0.0);
    let hold = &data["risk"]["buy_and_hold"];
    assert_eq!(hold["return_count"], 89);
    assert_eq!(hold["negative_returns"], 32);
    assert!((hold["sample_volatility_pct"].as_f64().unwrap() - 0.3443034957223491).abs() < 1e-12);
    assert!((hold["downside_rms_pct"].as_f64().unwrap() - 0.1795755299308475).abs() < 1e-12);

    // Friday to Monday is one observed interval, not three days, and
    // there is no made-up return from starting cash to the first close.
    let window = ["--from", "2025-01-10", "--through", "2025-01-13"];
    let mut args = window.to_vec();
    args.push("--json");
    let short: serde_json::Value = serde_json::from_slice(&call("hold", &args)).unwrap();
    let risk = &short["data"]["risk"];
    assert_eq!(risk["model"], risk["buy_and_hold"]);
    assert_eq!(risk["model"]["return_count"], 1);
    assert_eq!(
        risk["model"].get("sample_volatility_pct"),
        Some(&serde_json::Value::Null)
    );
    assert_eq!(risk["model"]["downside_rms_pct"], 0.0);
    let text = String::from_utf8(call("hold", &window)).unwrap();
    assert!(text.contains("per observed session (not annualized)"));
    assert_eq!(text.matches("sample SD n/a").count(), 2);
    assert_eq!(fs::read_dir(files.path()).unwrap().count(), 0);
}
