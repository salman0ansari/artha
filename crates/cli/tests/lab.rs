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
