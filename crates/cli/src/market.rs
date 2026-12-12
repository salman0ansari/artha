use crate::{Output, workspace};
use anyhow::{Context, Result, ensure};
use artha_data::Database;
use artha_domain::{format_inr, validate_date};
use artha_report::{Metric, Report, Section, Source};
use clap::Subcommand;
use std::path::PathBuf;

#[derive(Subcommand)]
pub enum Market {
    /// Compare exact dated closes against one benchmark; no implied freshness.
    Compare {
        #[arg(long)]
        benchmark: String,
        #[arg(long)]
        from: String,
        #[arg(long)]
        through: String,
        /// One to 256 peer symbols, excluding the benchmark itself.
        #[arg(required = true, num_args = 1..)]
        peers: Vec<String>,
    },
    /// Rank dated gainers, losers and active names, plus a sector heatmap.
    Movers {
        sectors: PathBuf,
        as_of: String,
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Compare mapped instruments on two observed sessions; no live feed.
    Overview { sectors: PathBuf, as_of: String },
    /// See authorized local macro and institutional observations already published.
    Macro { file: PathBuf, as_of: String },
    /// Read a dated options CSV and calculate European IV and Greeks where possible.
    Options {
        file: PathBuf,
        instrument: String,
        as_of: String,
        #[arg(long, allow_negative_numbers = true)]
        risk_free_pct: f64,
        #[arg(long)]
        dividend_pct: f64,
    },
    /// Write a new private Markdown observation report, with no network or overwrite.
    Report {
        instrument: String,
        as_of: String,
        output: PathBuf,
    },
}

pub fn market(command: Market, db_path: Option<PathBuf>, out: &Output) -> Result<()> {
    match command {
        Market::Movers {
            sectors,
            as_of,
            limit,
        } => {
            validate_date(&as_of)?;
            ensure!((1..=100).contains(&limit), "movers limit must be 1 to 100");
            let db = open(db_path, out.demo)?;
            let mut bars = Vec::new();
            db.for_each_history(|history| {
                let end = history.partition_point(|bar| bar.date <= as_of);
                bars.extend_from_slice(&history[end.saturating_sub(2)..end]);
                ensure!(
                    bars.len() <= 1_000_000,
                    "movers universe exceeds supported limit"
                );
                Ok(())
            })?;
            let result = artha_overview::movers(&bars, sectors, &as_of, limit)?;
            out.show(&result, |o| {
                writeln!(o, "{as_of} · dated closes, not live")?;
                for (title, rows) in [
                    ("Gainers", &result.gainers),
                    ("Losers", &result.losers),
                    ("Most active", &result.active),
                ] {
                    writeln!(o, "{title}")?;
                    if rows.is_empty() {
                        writeln!(o, "  No eligible rows.")?;
                    }
                    for row in rows {
                        writeln!(
                            o,
                            "  {}. {} · {} · {:+.2}% · volume {}",
                            row.rank, row.instrument, row.sector, row.return_pct, row.volume
                        )?;
                    }
                }
                writeln!(o, "Sector heatmap · equal-weight comparable rows")?;
                for sector in &result.heatmap {
                    let change = sector
                        .breadth
                        .equal_weight_return_pct
                        .map_or_else(|| "unavailable".into(), |v| format!("{v:+.2}%"));
                    writeln!(
                        o,
                        "  {} · {change} · {}/{} compared",
                        sector.sector,
                        sector.breadth.compared(),
                        sector.breadth.total
                    )?;
                }
                writeln!(
                    o,
                    "{} unavailable · {} unmapped",
                    result.unavailable.len(),
                    result.unmapped.len()
                )
            })
        }

        Market::Compare {
            benchmark,
            from,
            through,
            peers,
        } => {
            let db = open(db_path, out.demo)?;
            let keys = peers
                .iter()
                .cloned()
                .chain([benchmark.clone()])
                .collect::<Vec<_>>();
            let bars = db.endpoint_bars(&keys, &from, &through)?;
            let report =
                artha_analytics::compare_period(&bars, &peers, &benchmark, &from, &through)?;
            out.show(&report, |o| {
                let pct = |value: Option<f64>| {
                    value.map_or_else(|| "unavailable".into(), |p| format!("{p:+.2}%"))
                };
                writeln!(o, "{from} to {through} · unadjusted closing-price returns")?;
                writeln!(
                    o,
                    "{} · {} · {}",
                    report.benchmark.instrument,
                    pct(report.benchmark.return_pct),
                    report.benchmark.status
                )?;
                writeln!(
                    o,
                    "{}/{} peers have both exact closes",
                    report.complete,
                    report.rows.len()
                )?;
                for r in &report.rows {
                    let rank = r.rank.map_or_else(|| "-".into(), |n| n.to_string());
                    let excess = r
                        .excess_return_pp
                        .map_or_else(|| "unavailable".into(), |n| format!("{n:+.2} pp"));
                    writeln!(
                        o,
                        "{rank:>3} {} · {} · excess {excess} · {}",
                        r.observation.instrument,
                        pct(r.observation.return_pct),
                        r.observation.status
                    )?;
                }
                Ok(())
            })
        }

        Market::Macro { file, as_of } => {
            ensure!(
                !out.demo,
                "--demo is for the synthetic market workspace, not file inputs"
            );
            let observations = artha_overview::observations(file, &as_of)?;
            out.show(&observations, |o| {
                if observations.is_empty() {
                    writeln!(o, "No published observations by {as_of}.")?;
                }
                for r in &observations {
                    writeln!(
                        o,
                        "{} · {} {} · {} ({}) · {}",
                        r.observed_on, r.kind, r.series, r.value, r.unit, r.source
                    )?;
                }
                Ok(())
            })
        }
        Market::Options {
            file,
            instrument,
            as_of,
            risk_free_pct,
            dividend_pct,
        } => {
            ensure!(
                !out.demo,
                "--demo is for the synthetic market workspace, not file inputs"
            );
            let chain = artha_derivatives::option_chain(
                file,
                &instrument,
                &as_of,
                risk_free_pct,
                dividend_pct,
            )?;
            out.show(&chain, |o| {
                writeln!(
                    o,
                    "{} · {} · European model; rates {:.2}% / {:.2}%",
                    chain.instrument, chain.as_of, chain.risk_free_pct, chain.dividend_pct
                )?;
                for row in &chain.rows {
                    let condition = |contract: Option<&artha_derivatives::Contract>| match contract
                    {
                        None => "no observation".to_owned(),
                        Some(c) => match (&c.model, &c.reason) {
                            (Some(m), _) => format!("IV {:.2}% · delta {:.4}", m.iv_pct, m.delta),
                            (_, Some(r)) => format!("unavailable: {r}"),
                            (_, _) => "unavailable".to_owned(),
                        },
                    };
                    writeln!(
                        o,
                        "{}  {} INR  call {}  put {}",
                        row.expiry,
                        format_inr(row.strike_paise),
                        condition(row.call.as_ref()),
                        condition(row.put.as_ref())
                    )?;
                }
                Ok(())
            })
        }
        Market::Overview { sectors, as_of } => {
            validate_date(&as_of)?;
            let db = open(db_path, out.demo)?;
            let mut bars = Vec::new();
            // The overview only needs each instrument's final two observations by the
            // cutoff. Keep one symbol at a time, not the full market's tick history.
            db.for_each_history(|history| {
                let end = history.partition_point(|bar| bar.date <= as_of);
                bars.extend_from_slice(&history[end.saturating_sub(2)..end]);
                ensure!(
                    bars.len() <= 1_000_000,
                    "overview instrument universe exceeds supported limit"
                );
                Ok(())
            })?;
            let report = artha_overview::overview(&bars, sectors, &as_of)?;
            out.show(&report, |o| {
                writeln!(
                    o,
                    "{} · previous session {}",
                    report.as_of,
                    report.previous_session.as_deref().unwrap_or("unavailable")
                )?;
                writeln!(
                    o,
                    "{} of {} compared · {} up / {} down / {} unchanged",
                    report.breadth.compared(),
                    report.breadth.total,
                    report.breadth.advanced,
                    report.breadth.declined,
                    report.breadth.unchanged
                )?;
                for sector in &report.sectors {
                    let mean = sector
                        .breadth
                        .equal_weight_return_pct
                        .map_or_else(|| "unavailable".into(), |v| format!("{v:+.2}%"));
                    writeln!(
                        o,
                        "{} · {mean} · {}/{} compared",
                        sector.sector,
                        sector.breadth.compared(),
                        sector.breadth.total
                    )?;
                }
                for row in report.rows.iter().take(30) {
                    let change = row
                        .return_pct
                        .map_or_else(|| row.status.to_string(), |v| format!("{v:+.2}%"));
                    writeln!(o, "  {} · {} · {}", row.instrument, row.sector, change)?;
                }
                if report.rows.len() > 30 {
                    writeln!(o, "Use --json for the complete ranked list.")?;
                }
                Ok(())
            })
        }
        Market::Report {
            instrument,
            as_of,
            output,
        } => {
            validate_date(&as_of)?;
            let db = open(db_path, out.demo)?;
            let bars = db.bars(&instrument)?;
            let end = bars.partition_point(|bar| bar.date <= as_of);
            let latest = bars[..end]
                .last()
                .context("no local bar on or before that date")?;
            let from = db.bar_sources(&latest.instrument, &latest.date)?;
            let indicators = artha_analytics::indicators(&bars[..end])?;
            let last = indicators.last().context("no local indicator row")?;
            let metrics = vec![
                Metric {
                    label: "Observed close".into(),
                    value: Some(format!("{} INR", format_inr(latest.close_paise))),
                },
                Metric {
                    label: "Date of observation".into(),
                    value: Some(latest.date.clone()),
                },
                Metric {
                    label: "Volume".into(),
                    value: Some(latest.volume.to_string()),
                },
                Metric {
                    label: "One-session return".into(),
                    value: last.return_1_pct.map(|v| format!("{v:+.2}%")),
                },
                Metric {
                    label: "RSI 14".into(),
                    value: last.rsi_14.map(|v| format!("{v:.2}")),
                },
            ];
            let report = Report {
                title: format!("Artha report: {}", latest.instrument),
                as_of,
                sections: vec![Section {
                    title: if out.demo {
                        "Synthetic demo".into()
                    } else {
                        "Local observation".into()
                    },
                    metrics,
                }],
                sources: from
                    .into_iter()
                    .map(|label| Source {
                        label,
                        date: latest.date.clone(),
                    })
                    .collect(),
                portfolio: None,
            };
            report.export_new(&output)?;
            out.show(
                serde_json::json!({"exported": true, "as_of": report.as_of}),
                |o| {
                    writeln!(
                        o,
                        "Created a new local Markdown report. Nothing was uploaded."
                    )
                },
            )
        }
    }
}

fn open(path: Option<PathBuf>, demo: bool) -> Result<Database> {
    if demo {
        let db = Database::memory()?;
        db.load_demo()?;
        return Ok(db);
    }
    Database::open(workspace(path)?)
}
