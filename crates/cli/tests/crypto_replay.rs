use std::{path::Path, process::Command};

#[test]
fn fractional_arithmetic_and_quote_asset_are_preserved() {
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/strategy-demo.json");
    let run = |quote| {
        Command::new(env!("CARGO_BIN_EXE_artha"))
            .env_remove("ARTHA_UPSTOX_ACCESS_TOKEN")
            .args(["--demo", "--json", "crypto", "replay", "DEMO:BTC/INR@1d"])
            .arg("--plugin")
            .arg(&fixture)
            .args([
                "--strategy",
                "trend",
                "--cash",
                "10000",
                "--quote",
                quote,
                "--quote-decimals",
                "2",
                "--lot",
                "0.00000001",
            ])
            .output()
            .unwrap()
    };
    let r = run("INR");
    assert!(r.status.success(), "{}", String::from_utf8_lossy(&r.stderr));
    let x: serde_json::Value = serde_json::from_slice(&r.stdout).unwrap();
    assert_eq!(x["data"]["quote"], "INR");
    assert_eq!(x["data"]["result"]["ending_equity"], "9217.95");
    assert_eq!(x["data"]["result"]["trades"][0]["quantity"], "0.00172182");
    assert!(!run("USD").status.success());
}
