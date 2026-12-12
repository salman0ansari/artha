use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

fn artha(workspace: &Path, args: &[&str]) -> Output {
    Command::new(env!("CARGO_BIN_EXE_artha"))
        .env("ARTHA_DB", workspace)
        .args(args)
        .output()
        .unwrap()
}

fn ok(out: Output) -> String {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn json(out: Output) -> serde_json::Value {
    serde_json::from_str(&ok(out)).unwrap()
}

#[test]
fn demo_never_touches_workspace_and_labels_output() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("uncreated.sqlite3");
    let output = json(artha(&path, &["--demo", "--json", "quote", "nse:alpha"]));
    assert_eq!(output["synthetic_demo"], true);
    assert_eq!(output["data"]["bar"]["instrument"], "NSE:ALPHA");
    assert_eq!(output["data"]["sources"][0], "Synthetic demo");
    assert_eq!(ok(artha(&path, &["path"])).trim(), path.to_str().unwrap());
    let edit = artha(&path, &["--demo", "watch", "add", "stock", "NSE:ALPHA"]);
    assert!(!edit.status.success());
    assert!(!path.exists());
}

#[test]
fn persistent_import_watchlist_and_exact_paise() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prices.sqlite3");
    let csv = dir.path().join("daily.csv");
    fs::write(&csv, "instrument,date,open,high,low,close,volume,source\nNSE:ALPHA,2025-01-02,102.24,105.00,101.50,104.32,25000,Local example\n").unwrap();
    let file = csv.to_str().unwrap();
    let imported = json(artha(&path, &["import", file, "--json"]));
    assert_eq!(imported["data"]["inserted"], 1);
    let imported = json(artha(&path, &["import", file, "--json"]));
    assert_eq!(imported["data"]["duplicates"], 1);
    let quote = json(artha(&path, &["quote", "NSE:ALPHA", "--json"]));
    assert_eq!(quote["synthetic_demo"], false);
    assert_eq!(quote["data"]["bar"]["close_paise"], 10432);
    assert_eq!(quote["data"]["sources"][0], "Local example");
    ok(artha(&path, &["watch", "add", "focus", "NSE:ALPHA"]));
    let show = json(artha(&path, &["watch", "show", "focus", "--json"]));
    assert_eq!(show["data"][0], "NSE:ALPHA");
}

#[test]
fn local_paper_simulation_never_requires_credentials() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("prices.sqlite3");
    let report = json(artha(
        &path,
        &[
            "--demo",
            "--json",
            "backtest",
            "NSE:ALPHA",
            "--fee-bps",
            "10",
        ],
    ));
    assert_eq!(report["data"]["initial_cash_paise"], 1_000_000);
    assert_eq!(report["data"]["config"]["fee_bps"], 10);
    assert!(report["data"]["ending_equity_paise"].is_i64());
    assert!(!path.exists());
}
