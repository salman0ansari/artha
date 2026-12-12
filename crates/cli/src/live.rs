use crate::Output;
use anyhow::{Result, ensure};
use artha_domain::format_inr;
use artha_sources::{LtpRequest, LtpSnapshot, Upstox};
use std::{path::Path, time::SystemTime};

pub fn quote(keys: &[String], workspace: Option<&Path>, out: &Output) -> Result<()> {
    ensure!(!out.demo, "live quotes are disabled in the synthetic demo");
    ensure!(
        workspace.is_none(),
        "live quotes never open a workspace; omit --db"
    );
    let request = LtpRequest::new(keys)?;
    let snapshot = Upstox::from_env()?.ltp(&request)?;
    let fetched_at = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .ok()
        .map(|duration| duration.as_secs());
    render(&snapshot, fetched_at, out)
}

fn render(snapshot: &LtpSnapshot, fetched_at: Option<u64>, out: &Output) -> Result<()> {
    out.show(
        serde_json::json!({
            "provider": "upstox",
            "kind": "last_traded_snapshot",
            "retrieved_at_unix_seconds": fetched_at,
            "trade_time": null,
            "market_session": null,
            "freshness": "unknown",
            "rows": &snapshot.rows,
            "missing_keys": &snapshot.missing_keys,
        }),
        |o| {
            writeln!(
                o,
                "Upstox · last-traded snapshot · trade time, market session and freshness unknown"
            )?;
            for row in &snapshot.rows {
                writeln!(
                    o,
                    "{}  INR {}  previous close INR {}  last quantity {}  volume {}",
                    row.instrument_key,
                    format_inr(row.last_price_paise),
                    format_inr(row.previous_close_paise),
                    row.last_quantity,
                    row.volume,
                )?;
            }
            for key in &snapshot.missing_keys {
                writeln!(o, "{key}  not returned")?;
            }
            if snapshot.rows.is_empty() && snapshot.missing_keys.is_empty() {
                writeln!(o, "No quote was returned.")?;
            }
            Ok(())
        },
    )
}
