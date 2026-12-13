//! Synthetic, offline screen saves and replays through the actual CLI.
use serde_json::{Value, json};
use std::{
    fs,
    path::Path,
    process::{Command, Stdio},
};

const DEMO: &str = include_str!("../fixtures/screen-demo.json");

fn screen(dir: &Path) -> Command {
    let mut cmd = Command::new(env!("CARGO_BIN_EXE_artha"));
    cmd.current_dir(dir)
        .env("ARTHA_DB", "prices.sqlite3")
        .env_remove("ARTHA_UPSTOX_ACCESS_TOKEN")
        .arg("screen");
    cmd
}

fn ok(dir: &Path, args: &[&str]) -> String {
    let out = screen(dir).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{args:?}: {}",
        String::from_utf8_lossy(&out.stderr)
    );
    String::from_utf8(out.stdout).unwrap()
}

fn refused(dir: &Path, args: &[&str]) {
    let out = screen(dir).args(args).output().unwrap();
    assert!(!out.status.success() && out.stdout.is_empty(), "{args:?}");
    assert!(!String::from_utf8_lossy(&out.stderr).contains("private-input"));
}

#[test]
fn save_only_writes_filters_and_demo_replay_uses_each_runs_cutoff() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = dir.join("trend.json");
    let inline = ["--query", "close > sma20", "--min-volume", "50000"];
    let save = [&["--json", "--save-recipe", "trend.json"][..], &inline].concat();
    let status: Value = serde_json::from_str(&ok(dir, &save)).unwrap();
    assert_eq!(
        status,
        json!({"synthetic_demo": false, "data": {"saved": true, "version": 1}})
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), DEMO);
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o077, 0);
    }
    for (flags, expected) in [
        (
            &["--demo", "--as-of", "2025-01-30"][..],
            "No local instruments match.",
        ),
        (
            &["--demo", "--as-of", "2025-02-01"],
            "NSE:ALPHA  2025-01-31",
        ),
        (&["--demo", "--json"], "NSE:GAMMA"),
    ] {
        let result = ok(dir, &[flags, &["--recipe", "trend.json"]].concat());
        assert_eq!(result, ok(dir, &[flags, &inline].concat()));
        assert!(result.contains(expected), "{result}");
    }
    refused(dir, &["--recipe", "trend.json"]);
    refused(dir, &["--recipe", "trend.json", "--as-of", "2025-01-31"]);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn every_threshold_round_trips_at_an_inclusive_boundary() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let latest: Value =
        serde_json::from_str(&ok(dir, &["--demo", "--json", "--above-sma-20"])).unwrap();
    let row = &latest["data"][0];
    let rsi = row["latest"]["rsi_14"].to_string();
    let ret = row["latest"]["return_1_pct"].to_string();
    let volume = row["volume"].to_string();
    let filters = [
        "--query",
        "close > 0",
        "--min-volume",
        &volume,
        "--min-return-pct",
        &ret,
        "--max-return-pct",
        &ret,
        "--min-rsi",
        &rsi,
        "--max-rsi",
        &rsi,
        "--above-sma-20",
    ];
    ok(
        dir,
        &[&["--save-recipe", "edge.json"][..], &filters].concat(),
    );
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("edge.json")).unwrap()).unwrap();
    assert_eq!(saved.as_object().unwrap().len(), 8);
    let flags = &["--demo", "--json"][..];
    let results = ok(dir, &[flags, &["--recipe", "edge.json"]].concat());
    assert_eq!(results, ok(dir, &[flags, &filters].concat()));
    assert_eq!(
        serde_json::from_str::<Value>(&results).unwrap()["data"],
        json!([row])
    );
}

#[test]
fn stored_recipe_reads_only_local_history_and_never_changes_either_file() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let db = dir.join("prices.sqlite3");
    let csv = format!(
        "{}\nNSE:ALPHA,2025-01-02,10,10,10,10,120,fixture\nNSE:ALPHA,2025-01-03,11,11,11,11,5,fixture\n",
        artha_data::CSV_HEADER
    );
    artha_data::Database::open(&db)
        .unwrap()
        .import_csv(csv.as_bytes())
        .unwrap();
    let before = fs::read(&db).unwrap();
    ok(
        dir,
        &["--save-recipe", "liquid.json", "--min-volume", "100"],
    );
    let file = dir.join("liquid.json");
    let saved = fs::read(&file).unwrap();
    let dated = ["--recipe", "liquid.json", "--as-of", "2025-01-02"];
    assert!(ok(dir, &dated).contains("NSE:ALPHA  2025-01-02"));
    assert_eq!(
        ok(dir, &["--recipe", "liquid.json"]),
        "No local instruments match.\n"
    );
    refused(dir, &["--recipe", "liquid.json", "--as-of", "2025-02-29"]);
    assert_eq!(fs::read(db).unwrap(), before);
    assert_eq!(fs::read(file).unwrap(), saved);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn malformed_ambiguous_or_oversized_recipes_fail_before_a_scan() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let file = dir.join("input.json");
    let args = ["--demo", "--json", "--recipe", "input.json"];
    for raw in [
        "",
        r#"{"min_volume":1}"#,
        r#"{"version":2,"min_volume":1}"#,
        r#"{"version":1}"#,
        r#"{"version":1,"above_sma_20":false}"#,
        r#"{"version":1,"query":" "}"#,
        r#"{"version":1,"query":"script()"}"#,
        r#"{"version":1,"query":"volume > 1","query":"volume > 2"}"#,
        r#"{"version":1,"min_volume":1,"min_\u0076olume":2}"#,
        r#"{"version":1,"min_volume":1,"as_of":"2025-01-02"}"#,
        r#"{"version":1,"min_volume":1,"watchlist":"focus"}"#,
        r#"{"version":1,"min_volume":1,"private-input":"https://example.invalid"}"#,
        r#"{"version":1,"min_volume":1,"min_return_pct":null}"#,
        r#"{"version":1,"above_sma_20":1}"#,
        r#"{"version":1,"min_volume":-1}"#,
        r#"{"version":1,"min_volume":1.5}"#,
        r#"{"version":1,"min_volume":18446744073709551616}"#,
        r#"{"version":1,"max_rsi":"88"}"#,
        r#"{"version":1,"max_rsi":101}"#,
        r#"{"version":1,"min_rsi":25,"max_rsi":20}"#,
        r#"{"version":1,"min_return_pct":-1,"max_return_pct":-2}"#,
        r#"{"version":1,"max_return_pct":1e9999}"#,
        r#"{"version":1,"min_volume":1}{}"#,
        r#"[1,"close > 0",1,-5,10,20,70,true]"#,
    ] {
        fs::write(&file, raw).unwrap();
        refused(dir, &args);
    }
    fs::write(
        &file,
        format!(r#"{{"version":1,"query":"close > 0{}"}}"#, " ".repeat(504)),
    )
    .unwrap();
    refused(dir, &args);
    let mut bytes = DEMO.as_bytes().to_vec();
    bytes.resize(4096, b' ');
    fs::write(&file, &bytes).unwrap();
    ok(dir, &args);
    bytes.push(b' ');
    fs::write(&file, bytes).unwrap();
    refused(dir, &args);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn conflicts_and_invalid_saves_leave_no_file_or_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    fs::write(dir.join("trend.json"), DEMO).unwrap();
    for flags in [
        &["--query", "volume > 0"][..],
        &["--min-volume", "0"],
        &["--min-return-pct", "-5"],
        &["--max-return-pct", "0"],
        &["--min-rsi", "0"],
        &["--max-rsi", "70"],
        &["--above-sma-20"],
        &["--save-recipe", "new.json"],
    ] {
        refused(
            dir,
            &[&["--demo", "--recipe", "trend.json"][..], flags].concat(),
        );
    }
    for flags in [
        &[][..],
        &["--query", "bad()"],
        &["--min-rsi", "101"],
        &["--min-return-pct", "NaN"],
        &["--min-rsi", "55", "--max-rsi", "50"],
        &["--as-of", "2025-01-02", "--above-sma-20"],
    ] {
        refused(dir, &[&["--save-recipe", "new.json"][..], flags].concat());
    }
    for dest in [
        "trend.json",
        "missing/new.json",
        "other.csv",
        "file:local.json",
        "https://example.invalid/a.json",
    ] {
        refused(dir, &["--save-recipe", dest, "--above-sma-20"]);
    }
    assert_eq!(fs::read_to_string(dir.join("trend.json")).unwrap(), DEMO);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[test]
fn concurrent_saves_publish_one_complete_recipe_without_replacing_it() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let start = |volume| {
        screen(dir)
            .args(["--save-recipe", "new.json", "--min-volume", volume])
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap()
    };
    let mut a = start("1");
    let mut b = start("2");
    let first = a.wait().unwrap().success();
    assert_ne!(first, b.wait().unwrap().success());
    let saved: Value = serde_json::from_slice(&fs::read(dir.join("new.json")).unwrap()).unwrap();
    assert_eq!(
        saved,
        json!({"version":1,"min_volume":if first { 1 } else { 2 }})
    );
    assert_eq!(fs::read_dir(dir).unwrap().count(), 1);
}

#[cfg(unix)]
#[test]
fn neither_read_nor_save_follows_a_final_symlink() {
    use std::os::unix::fs::symlink;
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path();
    let target = dir.join("target.json");
    symlink(&target, dir.join("link.json")).unwrap();
    let save = ["--save-recipe", "link.json", "--above-sma-20"];
    refused(dir, &save);
    assert!(!target.exists());
    fs::write(&target, DEMO).unwrap();
    refused(dir, &save);
    refused(dir, &["--demo", "--recipe", "link.json"]);
    assert_eq!(fs::read_to_string(&target).unwrap(), DEMO);
    assert_eq!(fs::read_dir(dir).unwrap().count(), 2);
}

#[test]
fn watchlist_filters_before_indicators_and_keeps_each_actual_date() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let path = dir.join("prices.sqlite3");
    let db = artha_data::Database::open(&path)?;
    let csv = format!(
        "{}
NSE:ALPHA,2025-01-02,10,10,10,10,1,fixture
NSE:ALPHA,2025-01-03,12,12,12,12,200,fixture
NSE:ALPHA,2025-01-06,2,2,2,2,1,fixture
NSE:BETA,2025-01-02,15,15,15,15,100,fixture
NSE:NEW,2025-01-06,50,50,50,50,500,fixture
NSE:OTHER,2025-01-03,20,20,20,20,600,fixture\n",
        artha_data::CSV_HEADER
    );
    db.import_csv(csv.as_bytes())?;
    let name = "Desk's focus";
    for symbol in ["NSE:ALPHA", "NSE:BETA", "NSE:NEW", "NSE:ABSENT"] {
        assert!(db.watch_add(name, symbol)?);
    }
    assert!(!db.watch_add(name, "nse:alpha")?);
    db.watch_add("Other", "NSE:ALPHA")?;
    db.watch_add("Other", "NSE:OTHER")?;
    drop(db);
    let before = fs::read(&path)?;
    let dated = ["--watchlist", name, "--as-of", "2025-01-03"];
    assert_eq!(
        ok(dir, &dated),
        "Watchlist: Desk's focus · current local membership, not historical\n\
         Stored trading dates through 2025-01-03 · research only\n\
         NSE:ALPHA  2025-01-03  close 12.00 INR  volume 200\n\
         NSE:BETA  2025-01-02  close 15.00 INR  volume 100\n"
    );
    assert!(ok(dir, &["--watchlist", " Other "]).contains("NSE:OTHER"));
    assert!(ok(dir, &["--watchlist", name]).contains("NSE:NEW"));
    let flags = ["--query", "return1_pct >= 20", "--min-volume", "200"];
    ok(dir, &[&["--save-recipe", "rise.json"][..], &flags].concat());
    let replay = ["--json", "--recipe", "rise.json"];
    let result = ok(dir, &[&dated[..], &replay].concat());
    assert_eq!(result, ok(dir, &[&dated[..], &["--json"], &flags].concat()));
    let data: Value = serde_json::from_str(&result)?;
    assert_eq!(data["data"].as_array().unwrap().len(), 1);
    assert_eq!(data["data"][0]["latest"]["date"], "2025-01-03");
    assert_eq!(data["data"][0]["latest"]["return_1_pct"], 20.0);
    // The later reversal correctly removes the hit from the same recipe.
    let latest = ok(dir, &[&["--watchlist", name][..], &replay].concat());
    assert_eq!(serde_json::from_str::<Value>(&latest)?["data"], json!([]));
    assert_eq!(fs::read(path)?, before);
    assert_eq!(fs::read_dir(dir)?.count(), 2);
    Ok(())
}

#[test]
fn watchlist_scope_is_run_only_and_empty_is_not_missing() -> anyhow::Result<()> {
    let temp = tempfile::tempdir()?;
    let dir = temp.path();
    let scope = ["--watchlist", "Empty"];
    refused(dir, &scope);
    refused(
        dir,
        &[&scope[..], &["--save-recipe", "new.json", "--above-sma-20"]].concat(),
    );
    assert_eq!(fs::read_dir(dir)?.count(), 0);
    let path = dir.join("prices.sqlite3");
    let db = artha_data::Database::open(&path)?;
    // An empty watchlist must not fall back to the rest of the workspace.
    let csv = format!(
        "{}\nNSE:ALPHA,2025-01-02,1,1,1,1,1,fixture\n",
        artha_data::CSV_HEADER
    );
    db.import_csv(csv.as_bytes())?;
    db.watch_add("Empty", "NSE:ALPHA")?;
    db.watch_remove("Empty", "NSE:ALPHA")?;
    drop(db);
    let before = fs::read(&path)?;
    let out = ok(dir, &[&scope[..], &["--json"]].concat());
    assert_eq!(serde_json::from_str::<Value>(&out)?["data"], json!([]));
    for (name, expected) in [
        ("Missing", "unknown watchlist"),
        (" ", "label"),
        ("a\nb", "label"),
        (&"x".repeat(65), "label"),
    ] {
        let err = screen(dir).args(["--watchlist", name]).output()?;
        assert!(!err.status.success() && err.stdout.is_empty());
        assert!(String::from_utf8_lossy(&err.stderr).contains(expected));
    }
    refused(dir, &["--demo", "--watchlist", "Empty"]);
    assert_eq!(fs::read(path)?, before);
    assert_eq!(fs::read_dir(dir)?.count(), 1);
    Ok(())
}
