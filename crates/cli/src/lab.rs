//! Explicit, bounded declarative strategy recipes. They are data, never code.
mod readiness;
mod walk_forward;
use crate::{Output, workspace};
use anyhow::{Context, Result, ensure};
use artha_analytics::basket::{
    BasketConfig, BasketStrategy, simulate_basket, simulate_basket_against,
};
use artha_analytics::strategies::{
    ObservedRisk, RecipeBundle, SimulationConfig, Strategy, simulate,
};
use artha_data::Database;
use artha_domain::{normalize_instrument, parse_inr, validate_date};
use clap::{Args, Subcommand, ValueEnum};
use serde::Serialize;
use std::{
    io::{self, Write},
    path::PathBuf,
};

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
    /// Inspect one symbol’s daily history, simulation eligibility and warm-up without a replay.
    Readiness(readiness::Args),
    /// Select fixed equity parameters on expanding past windows; test on disjoint holdouts.
    WalkForward(walk_forward::Args),
    /// Compare same-session historical instruments in a long-only basket.
    Basket(BasketArgs),
    /// List built-in strategy recipes and their default parameters.
    List,
    /// Validate a local strategy plugin without a database or network.
    Check { plugin: PathBuf },
    /// Replay one equity recipe and report unannualized risk per observed session.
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

#[derive(Clone, Copy, ValueEnum)]
enum BasketMode {
    EqualWeight,
    Momentum,
}

#[derive(Args)]
pub struct BasketArgs {
    /// Exact equity keys; use two to 64, all on the same observed calendar.
    #[arg(required = true, num_args = 2..=64)]
    instruments: Vec<String>,
    #[arg(long, value_enum)]
    mode: BasketMode,
    #[arg(long, default_value_t = 20)]
    lookback: usize,
    #[arg(long, default_value_t = 1)]
    top: usize,
    #[arg(long, default_value_t = 20)]
    rebalance_every: usize,
    #[arg(long, default_value = "10000.00")]
    cash: String,
    #[arg(long, default_value_t = 10)]
    fee_bps: u32,
    #[arg(long, default_value_t = 5)]
    slippage_bps: u32,
    #[arg(long, default_value_t = 10_000)]
    allocation_bps: u32,
    /// An optional same-calendar comparison security.
    #[arg(long)]
    benchmark: Option<String>,
    #[arg(long)]
    from: Option<String>,
    #[arg(long)]
    through: Option<String>,
}

fn run_basket(args: BasketArgs, path: Option<PathBuf>, out: &Output) -> Result<()> {
    let db = if out.demo {
        let db = Database::memory()?;
        db.load_demo()?;
        db
    } else {
        let path = workspace(path)?;
        ensure!(path.is_file(), "historical workspace does not exist");
        Database::open(path)?
    };
    if let Some(date) = &args.from {
        validate_date(date)?;
    }
    if let Some(date) = &args.through {
        validate_date(date)?;
    }
    ensure!(
        args.from
            .as_ref()
            .zip(args.through.as_ref())
            .is_none_or(|(a, b)| a <= b),
        "reversed basket date window"
    );
    let requested = args
        .instruments
        .iter()
        .map(|id| normalize_instrument(id))
        .collect::<Result<Vec<_>>>()?;
    let benchmark = args
        .benchmark
        .as_deref()
        .map(normalize_instrument)
        .transpose()?;
    let mut keys = requested.clone();
    let external = benchmark.as_ref().is_some_and(|key| !keys.contains(key));
    if let Some(key) = benchmark.as_ref().filter(|_| external) {
        keys.push(key.clone());
    }
    ensure!(
        keys.len() <= 64,
        "maximum 64 instruments includes any separate benchmark"
    );
    let mut histories = db.simulation_basket(&keys)?;
    for history in &mut histories {
        history.retain(|bar| {
            args.from.as_ref().is_none_or(|d| &bar.date >= d)
                && args.through.as_ref().is_none_or(|d| &bar.date <= d)
        });
    }
    let strategy = match args.mode {
        BasketMode::EqualWeight => BasketStrategy::EqualWeight,
        BasketMode::Momentum => BasketStrategy::Momentum {
            lookback: args.lookback,
            top: args.top,
        },
    };
    let config = BasketConfig {
        execution: SimulationConfig {
            initial_cash_paise: parse_inr(&args.cash)?,
            fee_bps: args.fee_bps,
            slippage_bps: args.slippage_bps,
            allocation_bps: args.allocation_bps,
        },
        rebalance_every: args.rebalance_every,
    };
    if let Some(key) = benchmark {
        let pos = histories
            .iter()
            .position(|h| h.first().is_some_and(|bar| bar.instrument == key))
            .context("the named benchmark has no history in this exact window")?;
        let reference = if external {
            histories.remove(pos)
        } else {
            histories[pos].clone()
        };
        let result = simulate_basket_against(&histories, &reference, strategy, &config)?;
        return out.show(&result, |o| {
            writeln!(
                o,
                "{} to {} / named benchmark {}",
                result.basket.first_date, result.basket.last_date, result.benchmark_instrument
            )?;
            writeln!(
                o,
                "{:+.2}% basket return / {:+.2}% named benchmark / {:+.2} pp excess",
                result.basket.result.return_pct,
                result.named_buy_and_hold.return_pct,
                result.excess_vs_named_pp
            )
        });
    }
    let report = simulate_basket(&histories, strategy, &config)?;
    out.show(&report, |o| {
        writeln!(
            o,
            "{} instruments / {} to {} / same-date basket simulation",
            report.universe.len(),
            report.first_date,
            report.last_date
        )?;
        writeln!(
            o,
            "First execution {} / benchmark: static equal-weight universe",
            report.first_execution_date
        )?;
        writeln!(
            o,
            "{:+.2}% return / {:.2}% max drawdown / {:+.2} pp vs benchmark",
            report.result.return_pct, report.result.max_drawdown_pct, report.excess_return_pp
        )
    })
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

fn print_risk(out: &mut dyn Write, label: &str, risk: &ObservedRisk) -> io::Result<()> {
    let pct = |value: Option<f64>| value.map_or_else(|| "n/a".to_owned(), |v| format!("{v:.4}%"));
    writeln!(
        out,
        "  {label}: valid returns {} / negative {} / undefined {} / sample SD {} / downside RMS {}",
        risk.return_count,
        risk.negative_returns,
        risk.undefined_returns,
        pct(risk.sample_volatility_pct),
        pct(risk.downside_rms_pct)
    )
}

pub fn run(command: Lab, db: Option<PathBuf>, out: &Output) -> Result<()> {
    match command {
        Lab::Readiness(args) => readiness::run(args, db, out),
        Lab::WalkForward(args) => walk_forward::run(args, db, out),
        Lab::Basket(args) => run_basket(args, db, out),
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
            let model = result.result.observed_risk();
            let hold = result.buy_and_hold.observed_risk();
            out.show(
                serde_json::json!({
                    "bundle": bundle.id,
                    "recipe": entry.id,
                    "simulation": &result,
                    "risk": { "model": model, "buy_and_hold": hold }
                }),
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
                    )?;
                    writeln!(
                        o,
                        "Close-to-close risk per observed session (not annualized):"
                    )?;
                    print_risk(o, "Model", &model)?;
                    print_risk(o, "Buy and hold", &hold)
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
