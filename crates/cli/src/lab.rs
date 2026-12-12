//! Explicit, bounded declarative strategy recipes. They are data, never code.
use crate::{Output, workspace};
use anyhow::{Context, Result, ensure};
use artha_analytics::strategies::{RecipeBundle, Strategy, simulate};
use artha_data::Database;
use artha_domain::validate_date;
use clap::{Args, Subcommand};
use serde::Serialize;
use std::path::PathBuf;

const MAX_COMPARE_BARS: usize = 250_000;

#[derive(Serialize)]
struct ComparisonRow<'a> {
    id: &'a str,
    label: &'a str,
    strategy: &'static str,
    return_pct: f64,
    max_drawdown_pct: f64,
    excess_return_pp: f64,
    closed_trades: usize,
}

#[derive(Subcommand)]
pub enum Lab {
    /// List built-in strategy recipes and their default parameters.
    List,
    /// Validate a local strategy plugin without a database or network.
    Check { plugin: PathBuf },
    /// Run exactly one recipe from an audited local bundle.
    Run {
        #[command(flatten)]
        input: Dataset,
        #[arg(long)]
        plugin: PathBuf,
        #[arg(long)]
        strategy: String,
    },
    /// Compare every bounded recipe in a bundle on the same dated history.
    Compare {
        #[command(flatten)]
        input: Dataset,
        #[arg(long)]
        plugin: PathBuf,
    },
}

#[derive(Args)]
pub struct Dataset {
    instrument: String,
    /// Inclusive beginning trading date, YYYY-MM-DD.
    #[arg(long)]
    from: Option<String>,
    /// Inclusive ending trading date, YYYY-MM-DD.
    #[arg(long)]
    through: Option<String>,
}

impl Dataset {
    fn history(&self, db_path: Option<PathBuf>, out: &Output) -> Result<Vec<artha_domain::Bar>> {
        if let Some(date) = &self.from {
            validate_date(date)?;
        }
        if let Some(date) = &self.through {
            validate_date(date)?;
        }
        ensure!(
            self.from
                .as_ref()
                .zip(self.through.as_ref())
                .is_none_or(|(from, to)| from <= to),
            "from must be on or before through"
        );
        let db = if out.demo {
            let db = Database::memory()?;
            db.load_demo()?;
            db
        } else {
            let path = workspace(db_path)?;
            ensure!(path.is_file(), "historical workspace does not exist");
            Database::open(path)?
        };
        // This is the only dataset boundary. Do not replace it with a direct bars() lookup.
        let mut bars = db.simulation_history(&self.instrument)?;
        bars.retain(|bar| {
            self.from.as_ref().is_none_or(|date| &bar.date >= date)
                && self.through.as_ref().is_none_or(|date| &bar.date <= date)
        });
        ensure!(
            !bars.is_empty(),
            "no eligible historical bars in this window"
        );
        Ok(bars)
    }
}

pub fn run(command: Lab, db: Option<PathBuf>, out: &Output) -> Result<()> {
    match command {
        Lab::List => {
            let presets = Strategy::presets();
            out.show(&presets, |o| {
                writeln!(o, "{} built-in simulation recipes", presets.len())?;
                for strategy in &presets {
                    writeln!(o, "  {}", strategy.name())?;
                }
                Ok(())
            })
        }
        Lab::Check { plugin } => {
            let bundle = RecipeBundle::read(&plugin)?;
            out.show(&bundle, |o| {
                writeln!(
                    o,
                    "{} / {} valid strategies",
                    bundle.name,
                    bundle.strategies.len()
                )
            })
        }
        Lab::Run {
            input,
            plugin,
            strategy,
        } => {
            let bundle = RecipeBundle::read(&plugin)?;
            let entry = bundle
                .strategies
                .iter()
                .find(|r| r.id == strategy)
                .context("unknown strategy recipe ID")?;
            let bars = input.history(db, out)?;
            let result = simulate(&bars, entry.strategy, &entry.config)?;
            out.show(
                serde_json::json!({"bundle": bundle.id, "recipe": entry.id, "simulation": &result}),
                |o| {
                    writeln!(
                        o,
                        "{} / {} / {} to {}",
                        entry.label, result.instrument, result.first_date, result.last_date
                    )?;
                    writeln!(
                        o,
                        "{:+.2}% return / {:.2}% maximum drawdown / {:+.2} pp vs buy and hold",
                        result.result.return_pct,
                        result.result.max_drawdown_pct,
                        result.excess_return_pp
                    )
                },
            )
        }
        Lab::Compare { input, plugin } => {
            let bundle = RecipeBundle::read(&plugin)?;
            let bars = input.history(db, out)?;
            ensure!(
                bars.len().saturating_mul(bundle.strategies.len()) <= MAX_COMPARE_BARS,
                "comparison exceeds the decision budget; choose a shorter window"
            );
            let results = bundle
                .strategies
                .iter()
                .map(|recipe| {
                    let result = simulate(&bars, recipe.strategy, &recipe.config)?;
                    Ok(ComparisonRow {
                        id: &recipe.id,
                        label: &recipe.label,
                        strategy: recipe.strategy.name(),
                        return_pct: result.result.return_pct,
                        max_drawdown_pct: result.result.max_drawdown_pct,
                        excess_return_pp: result.excess_return_pp,
                        closed_trades: result.result.closed_trades,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            out.show(
                serde_json::json!({"bundle": bundle.id, "rows": &results}),
                |o| {
                    writeln!(
                        o,
                        "{} / {} dated bars / historical simulation only",
                        bundle.name,
                        bars.len()
                    )?;
                    for row in &results {
                        writeln!(
                            o,
                            "{} / {:+.2}% / drawdown {:.2}%",
                            row.id, row.return_pct, row.max_drawdown_pct
                        )?;
                    }
                    Ok(())
                },
            )
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn manifests_are_data_and_reject_unknown_or_invalid_fields() {
        let raw = include_bytes!("../fixtures/strategy-demo.json");
        let bundle = RecipeBundle::parse(raw).unwrap();
        assert_eq!(bundle.version, 1);
        let raw = String::from_utf8_lossy(raw);
        for broken in [
            raw.replace("\"version\": 1", "\"version\": 9"),
            raw.replace(
                "\"version\": 1",
                "\"version\": 1, \"exec\": \"echo rejected\"",
            ),
            raw.replace("\"slow\":20", "\"slow\":0"),
            raw.replace("\"trend\"", "\"../trend\""),
            raw.replace("\"sma_cross\"", "\"unknown_algorithm\""),
        ] {
            assert_ne!(broken, raw, "the negative fixture must change");
            assert!(
                RecipeBundle::parse(broken.as_bytes()).is_err(),
                "accepted {broken}"
            );
        }
    }
}
