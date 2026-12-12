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

#[test]
fn local_research_has_an_explicit_cutoff_and_does_not_open_the_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("uncreated.sqlite3");
    let filings =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../research/fixtures/fundamentals.csv");
    let report = json(artha(
        &db,
        &[
            "--json",
            "fundamentals",
            filings.to_str().unwrap(),
            "NSE:ALPHA",
            "2025-08-15",
        ],
    ));
    assert_eq!(report["data"].as_array().unwrap().len(), 2);
    let nav =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../sources/tests/fixtures/synthetic-nav.txt");
    let nav = json(artha(
        &db,
        &["--json", "source", "amfi", nav.to_str().unwrap()],
    ));
    assert!(!nav["data"]["rows"].as_array().unwrap().is_empty());
    assert!(!db.exists());
}

#[test]
fn manual_paper_book_is_distinct_and_missing_prices_stay_missing() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("workspace.sqlite3");
    let mut args = vec!["--json", "ledger", "--book", "paper"];
    args.extend(["deposit", "2025-05-08", "1000"]);
    let response = json(artha(&db, &args));
    assert_eq!(response["data"]["book"], "paper");
    ok(artha(
        &db,
        &[
            "ledger",
            "--book",
            "paper",
            "buy",
            "2025-05-09",
            "NSE:ALPHA",
            "2",
            "200",
            "--fees",
            "1.50",
        ],
    ));
    let actual = json(artha(&db, &["--json", "ledger", "show"]));
    assert_eq!(actual["data"]["cash_paise"], 0);
    let marks = json(artha(&db, &["--json", "ledger", "--book", "paper", "mark"]));
    assert!(marks["data"]["equity_paise"].is_null());
    assert_eq!(marks["data"]["positions"][0]["quantity"], 2);
    assert!(!db.exists());
}

#[test]
fn bounded_screen_query_validates_even_an_empty_workspace() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("prices.sqlite3");
    assert!(
        !artha(&db, &["screen", "--query", "script()"])
            .status
            .success()
    );
    let report = json(artha(
        &db,
        &[
            "--demo",
            "--json",
            "screen",
            "--query",
            "close > sma20 AND rsi14 <= 95",
        ],
    ));
    assert!(report["data"].as_array().is_some());
}

#[test]
fn market_views_label_comparable_sessions_and_options_assumptions() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("prices.sqlite3");
    let mk = Path::new(env!("CARGO_MANIFEST_DIR"));
    let sectors = mk.join("../overview/tests/fixtures/sectors.csv");
    let options = mk.join("../derivatives/fixtures/options.csv");
    let breadth = json(artha(
        &db,
        &[
            "--demo",
            "--json",
            "market",
            "overview",
            sectors.to_str().unwrap(),
            "2025-05-09",
        ],
    ));
    assert_eq!(breadth["synthetic_demo"], true);
    assert_eq!(breadth["data"]["previous_session"], "2025-05-08");
    assert_eq!(breadth["data"]["breadth"]["advanced"], 4);
    let report = json(artha(
        &db,
        &[
            "--json",
            "market",
            "options",
            options.to_str().unwrap(),
            "NSE:ALPHA",
            "2025-08-15",
            "--risk-free-pct",
            "5",
            "--dividend-pct",
            "0",
        ],
    ));
    assert_eq!(report["data"]["risk_free_pct"], 5.0);
    assert_eq!(report["data"]["rows"][1]["put"]["reason"], "wide_spread");
    assert!(!db.exists());
}

#[test]
fn market_report_creates_a_new_local_file_only() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("prices.sqlite3");
    let dest = dir.path().join("research.md");
    let args = [
        "--demo",
        "market",
        "report",
        "NSE:ALPHA",
        "2025-05-09",
        dest.to_str().unwrap(),
    ];
    ok(artha(&db, &args));
    let expected = fs::read(&dest).unwrap();
    assert!(String::from_utf8_lossy(&expected).contains("Synthetic demo"));
    assert!(!artha(&db, &args).status.success());
    assert_eq!(fs::read(&dest).unwrap(), expected);
    assert!(!db.exists());
}

#[test]
fn named_chart_view_reads_do_not_create_and_save_never_clobbers() {
    let dir = tempfile::tempdir().unwrap();
    let market = dir.path().join("market.sqlite3");
    let sidecar = dir.path().join("market.sqlite3.views.sqlite3");
    let empty = json(artha(&market, &["--json", "view", "list"]));
    assert_eq!(empty["data"].as_array().unwrap().len(), 0);
    assert!(!sidecar.exists());
    ok(artha(
        &market,
        &[
            "view",
            "save",
            "Opening bell",
            "NSE:ALPHA",
            "--sessions",
            "20",
            "--style",
            "line",
        ],
    ));
    assert!(sidecar.is_file());
    assert!(
        !artha(&market, &["view", "save", "Opening bell", "NSE:BETA"])
            .status
            .success()
    );
    let stored = json(artha(&market, &["--json", "view", "show", "Opening bell"]));
    assert_eq!(stored["data"]["instrument"], "NSE:ALPHA");
    assert_eq!(stored["data"]["style"], "line");
    assert_eq!(stored["data"]["sessions"], 20);
    ok(artha(&market, &["view", "delete", "Opening bell"]));
    assert!(!market.exists());
}

#[test]
fn coverage_is_local_bounded_and_labels_last_sources() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("not-created.sqlite3");
    let r = json(artha(
        &path,
        &[
            "--demo",
            "--json",
            "coverage",
            "--as-of",
            "2025-02-03",
            "--limit",
            "1",
        ],
    ));
    assert_eq!(r["synthetic_demo"], true);
    assert_eq!(r["data"]["as_of"], "2025-02-03");
    assert!(r["data"]["instruments"].as_u64().unwrap() > 1);
    assert_eq!(r["data"]["rows"].as_array().unwrap().len(), 1);
    assert_eq!(r["data"]["rows"][0]["latest_sources"][0], "Synthetic demo");
    assert!(!path.exists());
}

#[test]
fn udiff_is_local_inspect_first_and_research_only() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("udiff.sqlite3");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../sources/tests/fixtures/synthetic-nse-udiff.csv");
    let file = fixture.to_str().unwrap();
    let info = json(artha(&db, &["--json", "source", "nse-udiff", file]));
    assert_eq!(info["data"]["snapshot"]["trade_date"], "2025-01-02");
    assert_eq!(info["data"]["snapshot"]["rows"][0]["close_paise"], 10125);
    assert!(info["data"]["import"].is_null());
    assert!(!db.exists());

    let imported = json(artha(
        &db,
        &["--json", "source", "nse-udiff", file, "--import"],
    ));
    assert_eq!(imported["data"]["import"]["inserted"], 2);
    let replay = json(artha(
        &db,
        &["--json", "source", "nse-udiff", file, "--import"],
    ));
    assert_eq!(replay["data"]["import"]["duplicates"], 2);
    let quote = json(artha(&db, &["--json", "quote", "NSE:ALPHA"]));
    assert_eq!(quote["data"]["bar"]["close_paise"], 10125);
    assert!(
        quote["data"]["sources"][0]
            .as_str()
            .unwrap()
            .starts_with("nse-udiff-local:")
    );
    let strategy = artha(&db, &["backtest", "NSE:ALPHA"]);
    assert!(!strategy.status.success());
    assert!(String::from_utf8_lossy(&strategy.stderr).contains("not available for simulation"));

    ok(artha(
        &db,
        &["ledger", "--book", "paper", "deposit", "2025-01-01", "1000"],
    ));
    ok(artha(
        &db,
        &[
            "ledger",
            "--book",
            "paper",
            "buy",
            "2025-01-02",
            "NSE:ALPHA",
            "1",
            "100",
        ],
    ));
    let paper = json(artha(&db, &["--json", "ledger", "--book", "paper", "mark"]));
    assert_eq!(paper["data"]["withheld_from_simulation"][0], "NSE:ALPHA");
    assert!(paper["data"]["market_value_paise"].is_null());

    ok(artha(&db, &["ledger", "deposit", "2025-01-01", "1000"]));
    ok(artha(
        &db,
        &["ledger", "buy", "2025-01-02", "NSE:ALPHA", "1", "100"],
    ));
    let portfolio = json(artha(&db, &["--json", "ledger", "mark"]));
    assert_eq!(portfolio["data"]["market_value_paise"], 10125);
}

#[test]
fn live_quotes_are_opt_in_and_never_use_the_offline_demo_or_database() {
    let dir = tempfile::tempdir().unwrap();
    let db = dir.path().join("unused.sqlite3");
    let key = "NSE_EQ|INZ000000001";
    let call = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_artha"))
            .env("ARTHA_DB", &db)
            .env_remove("ARTHA_UPSTOX_ACCESS_TOKEN")
            .args(args)
            .output()
            .unwrap()
    };
    #[cfg(not(feature = "upstox"))]
    {
        let failure = call(&["live", key]);
        assert!(!failure.status.success());
        assert!(String::from_utf8_lossy(&failure.stderr).contains("unrecognized subcommand"));
    }
    #[cfg(feature = "upstox")]
    {
        let help = ok(call(&["live", "--help"]));
        assert!(help.contains("read-only Upstox"));
        for (args, expected) in [
            (
                vec!["--demo", "live", key],
                "disabled in the synthetic demo",
            ),
            (
                vec!["--db", db.to_str().unwrap(), "live", key],
                "never open a workspace",
            ),
            (vec!["live", key], "ARTHA_UPSTOX_ACCESS_TOKEN"),
        ] {
            let failure = call(&args);
            assert!(!failure.status.success());
            assert!(
                String::from_utf8_lossy(&failure.stderr).contains(expected),
                "{:?} => {}",
                args,
                String::from_utf8_lossy(&failure.stderr)
            );
            assert!(failure.stdout.is_empty());
        }
    }
    assert!(!db.exists());
}
