//! Check command-line decoding, date boundaries and simulation authorization
//! against isolated synthetic workspaces; never a user account or provider.
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const PLUGIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/walk-forward.json");

fn cli(db: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artha"));
    command
        .env("ARTHA_DB", db)
        .env_remove("ARTHA_UPSTOX_ACCESS_TOKEN");
    command
}

fn demo(db: &Path, json: bool) -> Command {
    let mut command = cli(db);
    if json {
        command.arg("--json");
    }
    command.args([
        "--demo",
        "lab",
        "walk-forward",
        "BSE:900001",
        "--plugin",
        PLUGIN,
    ]);
    command
}

fn success(out: Output) -> Value {
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

fn refused(out: Output, text: &str) {
    assert!(!out.status.success());
    assert!(
        out.stdout.is_empty(),
        "an error must not yield a partial report"
    );
    let message = String::from_utf8_lossy(&out.stderr);
    assert!(message.contains(text), "{message}");
}

#[test]
fn demo_human_and_json_output_are_reproducible_and_leave_local_storage_alone() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("never-open.sqlite3");
    let args = ["--train", "45", "--validation", "15", "--step", "15"];
    let run = || demo(&db, true).args(args).output().unwrap();
    let output = run();
    assert_eq!(output.stdout, run().stdout);
    let json = success(output);
    assert_eq!(json["synthetic_demo"], true);
    let d = &json["data"];
    assert_eq!(d["instrument"], "BSE:900001");
    assert_eq!(d["history"]["bars"], 90);
    assert_eq!(d["grid"]["strategies"].as_array().unwrap().len(), 3);
    assert_eq!(d["summary"]["validation_bars"], 45);
    let folds = d["folds"].as_array().unwrap();
    assert_eq!(folds.len(), 3);
    assert_eq!(folds[0]["training"]["last_date"], "2025-03-07");
    assert_eq!(folds[0]["validation"]["first_date"], "2025-03-10");
    assert_eq!(folds[2]["validation"]["last_date"], "2025-05-09");
    for fold in folds {
        let scores = fold["training_ranking"].as_array().unwrap();
        assert_eq!(scores[0]["recipe_id"], fold["selected_id"]);
        assert_eq!(
            fold["validation_result"]["equity"]
                .as_array()
                .unwrap()
                .len(),
            15
        );
        assert_eq!(
            fold["buy_and_hold"]["trades"][0]["date"],
            fold["validation"]["first_date"]
        );
        assert!(fold["buy_and_hold"]["fees_paise"].as_i64().unwrap() > 0);
        assert!(fold["buy_and_hold"]["slippage_paise"].as_i64().unwrap() > 0);
    }
    let human = demo(&db, false).args(args).output().unwrap();
    assert!(human.status.success());
    let text = String::from_utf8(human.stdout).unwrap();
    for expected in [
        "Synthetic demo",
        "Ranked training marks",
        "Validate 2025-03-10",
        "pending (unfilled)",
        "final mark",
        "Arithmetic mean",
        "no forced exit",
    ] {
        assert!(text.contains(expected), "{text}");
    }
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}

#[test]
fn overlapping_insufficient_and_malformed_windows_never_emit_partial_json() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("never-create.sqlite3");
    let base = ["--train", "45", "--validation", "15"];
    for (step, err) in [
        ("14", "overlapping holdouts"),
        ("50", "2..=64"),
        ("0", "must be positive"),
    ] {
        let out = demo(&db, true)
            .args(base)
            .args(["--step", step])
            .output()
            .unwrap();
        refused(out, err);
    }
    refused(demo(&db, true).args(base).output().unwrap(), "--step");
    refused(
        demo(&db, true)
            .args(base)
            .args([
                "--step",
                "15",
                "--from",
                "2025-02-24",
                "--through",
                "2025-01-06",
            ])
            .output()
            .unwrap(),
        "from must be on or before through",
    );
    assert!(!db.exists());
}

fn import(db: &Path, restricted: bool) {
    let path = db.with_extension("csv");
    let mut csv = "instrument,date,open,high,low,close,volume,source\n".to_owned();
    for i in 0..70 {
        let source = if restricted && i == 0 {
            "nse-udiff-local:before-window"
        } else {
            "authorized synthetic test"
        };
        let date = format!("2024-{:02}-{:02}", i / 28 + 1, i % 28 + 1);
        csv.push_str(&format!(
            "NSE:TEST,{date},10.00,11.00,9.00,10.00,1000,{source}\n"
        ));
    }
    fs::write(&path, csv).unwrap();
    let result = cli(db).arg("import").arg(path).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn local(db: &Path) -> Output {
    local_report(db, &["--json"])
}

fn local_report(db: &Path, output: &[&str]) -> Output {
    cli(db)
        .args([
            "lab",
            "walk-forward",
            "NSE:TEST",
            "--plugin",
            PLUGIN,
            "--train",
            "30",
            "--validation",
            "10",
            "--step",
            "12",
            "--from",
            "2024-01-03",
            "--through",
            "2024-03-11",
        ])
        .args(output)
        .output()
        .unwrap()
}

#[test]
fn explicit_local_dates_are_inclusive_with_no_implicit_warmup_or_marks() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("local.sqlite3");
    refused(local(&db), "historical workspace does not exist");
    assert!(!db.exists());
    import(&db, false);
    let before = fs::read(&db).unwrap();
    let json = success(local(&db));
    assert_eq!(json["synthetic_demo"], false);
    let r = &json["data"];
    assert_eq!(r["history"]["bars"], 65);
    assert_eq!(r["folds"][0]["training"]["first_date"], "2024-01-03");
    assert_eq!(r["folds"][0]["validation"]["first_date"], "2024-02-05");
    assert_eq!(r["folds"][1]["gap_before"]["bars"], 2);
    assert_eq!(r["unscored_tail"]["first_date"], "2024-03-11");
    assert_eq!(r["unscored_tail"]["bars"], 1);
    assert_eq!(r["summary"]["validation_bars"], 30);
    assert_eq!(r["summary"]["fills"], 0);
    assert_eq!(before, fs::read(db).unwrap());
}

#[test]
fn research_only_prefix_still_blocks_a_later_apparently_eligible_window() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("restricted.sqlite3");
    import(&db, true);
    refused(local(&db), "not available for simulation");
}

#[test]
fn audited_last_close_sell_has_no_fill_even_with_an_extra_unscored_open() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("unused.sqlite3");
    let run = |through: &str| {
        success(
            demo(&db, true)
                .args([
                    "--through",
                    through,
                    "--train",
                    "44",
                    "--validation",
                    "10",
                    "--step",
                    "10",
                ])
                .output()
                .unwrap(),
        )
    };
    let result = run("2025-04-03");
    let r = &result["data"];
    let f = &r["folds"][1];
    assert_eq!(f["selected_id"], "ten");
    assert_eq!(f["training"]["last_date"], "2025-03-20");
    assert_eq!(f["validation"]["first_date"], "2025-03-21");
    assert_eq!(f["validation"]["last_date"], "2025-04-03");
    let ledger = &f["validation_result"];
    let trades = ledger["trades"].as_array().unwrap();
    assert_eq!(trades.len(), 1);
    let t = &trades[0];
    assert_eq!(t["signal_date"], "2025-03-20");
    assert_eq!(t["date"], "2025-03-21");
    assert_eq!(t["side"], "buy");
    assert_eq!(t["open_paise"], 29_019);
    assert_eq!(t["fill_paise"], 29_034);
    assert_eq!(t["fee_paise"], 988);
    assert_eq!(ledger["slippage_paise"], 34 * (29_034 - 29_019));
    let cash = 1_000_000 - 34 * 29_034 - 988;
    assert_eq!(ledger["ending_cash_paise"], cash);
    assert_eq!(ledger["ending_shares"], 34);
    assert_eq!(ledger["ending_equity_paise"], cash + 34 * 28_875);
    assert_eq!(ledger["pending_side"], "sell");
    assert_eq!(ledger["closed_trades"], 0);
    assert_eq!(r["summary"]["folds_ending_pending"], 1);
    let extended = run("2025-04-04");
    assert_eq!(extended["data"]["unscored_tail"]["bars"], 1);
    assert_eq!(extended["data"]["folds"], r["folds"]);
    assert_eq!(extended["data"]["summary"], r["summary"]);
    assert!(!db.exists());
}

#[test]
fn csv_honors_the_local_gate_and_emits_only_completed_folds() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("synthetic.sqlite3");
    let format = ["--format", "csv"];
    refused(
        local_report(&db, &format),
        "historical workspace does not exist",
    );
    assert!(!db.exists());
    import(&db, false);
    let before = fs::read(&db).unwrap();
    let csv = local_report(&db, &format);
    assert!(csv.status.success(), "{:?}", csv.stderr);
    let ledger = String::from_utf8(csv.stdout).unwrap();
    assert!(ledger.starts_with("schema,provenance,instrument,fold,decision_date,"));
    assert_eq!(ledger.lines().count(), 4);
    for row in ledger.lines().skip(1) {
        assert!(row.starts_with("artha.walk_forward.folds.v1,local_history,NSE:TEST,"));
        assert!(!row.contains("authorized synthetic test"));
        assert!(!row.contains("2024-03-11")); // one unscored observation
    }
    assert_eq!(before, fs::read(&db).unwrap());
    let restricted = tmp.path().join("restricted.sqlite3");
    import(&restricted, true);
    refused(
        local_report(&restricted, &format),
        "not available for simulation",
    );
}

#[test]
fn conflicting_or_invalid_modes_and_windows_print_no_csv_header() {
    let tmp = tempfile::tempdir().unwrap();
    let db = tmp.path().join("never-open.sqlite3");
    let base = ["--train", "45", "--validation", "15"];
    for global_first in [true, false] {
        let mut command = demo(&db, global_first);
        command.args(base).args(["--step", "15", "--format", "csv"]);
        if !global_first {
            command.arg("--json");
        }
        refused(
            command.output().unwrap(),
            "--format cannot be combined with --json",
        );
    }
    for (step, format, expected) in [
        ("14", "csv", "overlapping holdouts"),
        ("50", "csv", "2..=64"),
        ("15", "html", "invalid value"),
    ] {
        let out = demo(&db, false)
            .args(base)
            .args(["--step", step, "--format", format])
            .output()
            .unwrap();
        refused(out, expected);
    }
    assert_eq!(fs::read_dir(tmp.path()).unwrap().count(), 0);
}
