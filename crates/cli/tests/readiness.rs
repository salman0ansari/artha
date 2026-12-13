use artha_analytics::strategies::Strategy;
use artha_data::{Database, NSE_UDIFF_RESEARCH_PREFIX};
use artha_domain::Bar;
use serde_json::Value;
use std::{
    fs,
    path::Path,
    process::{Command, Output},
};

const PLUGIN: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/fixtures/strategy-demo.json");

fn call(db: &Path, demo: bool, json: bool, args: &[&str]) -> Output {
    let mut command = Command::new(env!("CARGO_BIN_EXE_artha"));
    command.env_clear().env("ARTHA_DB", db);
    if demo {
        command.arg("--demo");
    }
    if json {
        command.arg("--json");
    }
    command
        .args(["lab", "readiness"])
        .args(args)
        .output()
        .unwrap()
}

fn inspect(db: &Path, demo: bool, args: &[&str]) -> Value {
    let out = call(db, demo, true, args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert!(out.stderr.is_empty());
    let mut response: Value = serde_json::from_slice(&out.stdout).unwrap();
    assert_eq!(response["synthetic_demo"], demo);
    response["data"].take()
}

#[test]
fn preset_thresholds_come_from_the_simulator_not_a_fixed_lookback() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("unused.sqlite3");
    for preset in Strategy::presets() {
        let report = inspect(&path, true, &["nse:alpha", "--strategy", preset.name()]);
        let needed = preset.minimum_bars().unwrap();
        assert_eq!(report["instrument"], "NSE:ALPHA");
        assert_eq!(report["strategy"], serde_json::to_value(preset).unwrap());
        assert_eq!(report["minimum_bars"], needed);
        assert_eq!(report["requires_volume"], preset.requires_volume());
        assert_eq!(report["closes_before_next_open"], needed - 1);
        assert_eq!(report["additional_rows_needed"], needed.saturating_sub(90));
        assert_eq!(report["status"] == "ready", needed <= 90);
    }
    assert!(!path.exists());
}

#[test]
fn warmup_is_inside_the_requested_window_and_requires_a_following_open() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("unused.sqlite3");
    let trend = |start: &str, end: &str| {
        inspect(
            &path,
            true,
            &[
                "NSE:ALPHA",
                "--plugin",
                PLUGIN,
                "--strategy",
                "trend",
                "--from",
                start,
                "--through",
                end,
            ],
        )
    };
    let short = trend("2025-01-06", "2025-02-03");
    assert_eq!(short["recipe"], "trend");
    assert_eq!(short["granularity"], "1d");
    assert_eq!(short["available"]["rows"], 90);
    assert_eq!(short["selected"]["rows"], 21);
    assert_eq!(short["minimum_bars"], 22);
    assert_eq!(short["status"], "insufficient_history");
    assert_eq!(short["additional_rows_needed"], 1);
    assert_eq!(short["first_possible_decision_date"], "2025-02-03");
    assert!(short["first_possible_open_date"].is_null());
    assert!(
        short["explanation"]
            .as_str()
            .unwrap()
            .contains("no following open")
    );
    let enough = trend("2025-01-06", "2025-02-04");
    assert_eq!(enough["status"], "ready");
    assert_eq!(enough["first_possible_open_date"], "2025-02-04");
    let narrow = trend("2025-02-03", "2025-02-04");
    assert_eq!(narrow["selected"]["rows"], 2);
    assert_eq!(narrow["additional_rows_needed"], 20);
    assert!(narrow["first_possible_decision_date"].is_null());
}

#[test]
fn distinguish_weekend_edges_truncated_ranges_empty_windows_and_unknown_symbols() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("unused.sqlite3");
    let range = |start: &str, end: &str| {
        inspect(
            &path,
            true,
            &["BSE:900001", "--from", start, "--through", end],
        )
    };
    let weekends = range("2025-01-04", "2025-05-11");
    assert_eq!(weekends["status"], "ready");
    assert_eq!(weekends["minimum_bars"], 2);
    assert_eq!(weekends["starts_before_history"], false);
    assert_eq!(weekends["ends_after_history"], false);
    assert_eq!(weekends["available"]["first_date"], "2025-01-06");
    assert_eq!(weekends["available"]["last_date"], "2025-05-09");
    let wider = range("2025-01-03", "2025-05-12");
    assert_eq!(wider["status"], "partial_range");
    assert_eq!(wider["starts_before_history"], true);
    assert_eq!(wider["ends_after_history"], true);
    assert_eq!(wider["eligible_selected_rows"], 90);
    let empty = range("2025-01-11", "2025-01-12");
    assert_eq!(empty["status"], "empty_range");
    assert_eq!(empty["eligible_selected_rows"], 0);
    for (start, end, reason) in [
        ("2025-01-01", "2025-01-02", "before the first"),
        ("2025-05-12", "2025-05-13", "after the last"),
    ] {
        let outside = range(start, end);
        assert_eq!(outside["status"], "empty_range");
        assert!(outside["explanation"].as_str().unwrap().contains(reason));
    }
    assert!(empty["selected"]["first_date"].is_null());
    assert_eq!(range("0001-01-01", "9999-12-31")["status"], "partial_range");
    assert_eq!(inspect(&path, true, &["NSE:NONE"])["status"], "no_history");
}

#[test]
fn invalid_requests_do_not_create_or_initialize_a_database() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("missing/market.sqlite3");
    let missing = call(&path, false, true, &["NSE:ALPHA"]);
    assert!(!missing.status.success());
    assert!(missing.stdout.is_empty());
    assert!(String::from_utf8_lossy(&missing.stderr).contains("existing historical workspace"));
    for args in [
        &["NSE:ALPHA", "--from", "2025-02-30"][..],
        &[
            "NSE:ALPHA",
            "--from",
            "2025-01-02",
            "--through",
            "2025-01-01",
        ],
        &["NSE:ALPHA", "--strategy", "unknown"],
        &["NSE:ALPHA", "--plugin", PLUGIN],
        &["NSE:ALPHA", "--plugin", PLUGIN, "--strategy", "sma_cross"],
        &["not-a-key"],
    ] {
        let rejected = call(&path, true, true, args);
        assert!(!rejected.status.success());
        assert!(rejected.stdout.is_empty());
    }
    assert!(!path.parent().unwrap().exists());
    let empty = temp.path().join("empty.sqlite3");
    fs::write(&empty, []).unwrap();
    assert!(!call(&empty, false, true, &["NSE:ALPHA"]).status.success());
    assert_eq!(fs::metadata(&empty).unwrap().len(), 0);
}

#[test]
fn read_only_sqlite_snapshot_keeps_the_whole_symbol_gate_and_hides_sources() {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("market.sqlite3");
    {
        // Disposable, invented fixture only. The command gets a closed file.
        let db = Database::open(&path).unwrap();
        for key in ["NSE:FREE", "NSE:TAGGED"] {
            let bars = ["2025-01-03", "2025-01-06", "2025-01-11"].map(|date| Bar {
                instrument: key.into(),
                date: date.into(),
                open_paise: 123456,
                high_paise: 123457,
                low_paise: 123455,
                close_paise: 123456,
                volume: 987654,
            });
            db.import_bars(&bars, "private-source-label").unwrap();
            if key == "NSE:TAGGED" {
                // Same observation also has an ordinary source. The research
                // tag is entirely outside the requested date range.
                db.import_bars(
                    &bars[..1],
                    &format!("{NSE_UDIFF_RESEARCH_PREFIX}private-tag"),
                )
                .unwrap();
                assert!(db.simulation_history(key).is_err());
            }
        }
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    }
    let before = fs::read(&path).unwrap();
    let modified = fs::metadata(&path).unwrap().modified().unwrap();
    let args = |symbol| [symbol, "--from", "2025-01-06"];
    let free = inspect(&path, false, &args("NSE:FREE"));
    assert_eq!(free["status"], "ready");
    assert_eq!(free["eligible_available_rows"], 3);
    assert_eq!(free["eligible_selected_rows"], 2);
    // A real observed Saturday still counts; no dates are fabricated in between.
    assert_eq!(free["first_possible_open_date"], "2025-01-11");
    let denied = inspect(&path, false, &args("NSE:TAGGED"));
    assert_eq!(denied["status"], "research_only");
    assert_eq!(denied["research_only"], true);
    assert_eq!(denied["available"]["rows"], 3);
    assert_eq!(denied["selected"]["rows"], 2);
    assert_eq!(denied["eligible_available_rows"], 0);
    assert_eq!(denied["eligible_selected_rows"], 0);
    assert!(denied["additional_rows_needed"].is_null());
    assert!(denied["first_possible_decision_date"].is_null());
    assert!(denied["first_possible_open_date"].is_null());
    let human = call(&path, false, false, &args("NSE:TAGGED"));
    assert!(human.status.success());
    let text = String::from_utf8(human.stdout).unwrap();
    assert!(text.contains("0 eligible for simulation"));
    assert!(text.contains("Research-only"));
    for forbidden in [
        "private-",
        "123456",
        "987654",
        "open_paise",
        "return_pct",
        "trades",
    ] {
        assert!(!text.contains(forbidden));
        assert!(!denied.to_string().contains(forbidden));
        assert!(!free.to_string().contains(forbidden));
    }
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::metadata(&path).unwrap().modified().unwrap(), modified);
    assert_eq!(fs::read_dir(temp.path()).unwrap().count(), 1);
}
