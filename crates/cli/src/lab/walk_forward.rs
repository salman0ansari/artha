//! One local, audited grid. No provider, optimizer, persistent state or orders.
mod csv;

use super::{Dataset, Output};
use anyhow::{Result, ensure};
use artha_analytics::{
    Side,
    strategies::{
        RecipeBundle, SimulationResult,
        walk_forward::{Plan, Report, evaluate},
    },
};
use artha_domain::format_inr;
use std::{io, io::Write, path::PathBuf};

#[derive(Clone, Copy, clap::ValueEnum)]
enum Format {
    Text,
    Csv,
}

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    input: Dataset,
    /// Local JSON grid: 2–12 distinct settings of one strategy with identical execution costs.
    #[arg(long, value_name = "GRID.json")]
    plugin: PathBuf,
    /// Initial expanding training prefix, in observed sessions.
    #[arg(long)]
    train: usize,
    /// Complete held-out sessions per fold. At least two full folds are required.
    #[arg(long)]
    validation: usize,
    /// Sessions between successive cutoffs; cannot be smaller than validation.
    #[arg(long)]
    step: usize,
    /// Text (default) or CSV v1: one row per completed fold. Use --json instead for all trades and equity marks.
    #[arg(long, value_enum)]
    format: Option<Format>,
}

pub(super) fn run(args: Args, db: Option<PathBuf>, out: &Output) -> Result<()> {
    // A global --json can precede the subcommand. Check the resolved flags
    // before reading the plugin or workspace, regardless of argument order.
    ensure!(
        args.format.is_none() || !out.json,
        "--format cannot be combined with --json"
    );
    let grid = RecipeBundle::read(&args.plugin)?;
    let plan = Plan {
        initial_train: args.train,
        validation: args.validation,
        step: args.step,
    };
    plan.validate_grid(&grid)?;
    let bars = args.input.history(db, out)?;
    let report = evaluate(&bars, &grid, plan)?;
    match args.format.unwrap_or(Format::Text) {
        Format::Text => out.show(&report, |writer| print(writer, &report)),
        Format::Csv => {
            let ledger = csv::render(&report, out.demo)?;
            let mut writer = io::stdout().lock();
            writer.write_all(ledger.as_bytes())?;
            writer.flush()?;
            Ok(())
        }
    }
}

fn pending_side(side: Option<Side>) -> &'static str {
    match side {
        Some(Side::Buy) => "buy",
        Some(Side::Sell) => "sell",
        None => "none",
    }
}

fn ledger(w: &mut dyn Write, label: &str, result: &SimulationResult) -> io::Result<()> {
    let pending = pending_side(result.pending_side);
    writeln!(
        w,
        "  {label:<5} {:+.2}% / max drawdown {:.2}% / fills {} / skipped {} / fees {} / slippage {}",
        result.return_pct,
        result.max_drawdown_pct,
        result.trades.len(),
        result.skipped_entries,
        format_inr(result.fees_paise),
        format_inr(result.slippage_paise)
    )?;
    writeln!(
        w,
        "        final mark {} / cash {} / open shares {} / pending (unfilled): {pending}",
        format_inr(result.ending_equity_paise),
        format_inr(result.ending_cash_paise),
        result.ending_shares
    )
}

fn print(w: &mut dyn Write, r: &Report) -> io::Result<()> {
    let c = r.grid.strategies[0].config;
    writeln!(
        w,
        "{} / {} to {} / {} observed sessions / historical simulation only",
        r.instrument, r.history.first_date, r.history.last_date, r.history.bars
    )?;
    writeln!(
        w,
        "Expanding train {} / validation {} / step {} / {} folds",
        r.plan.initial_train,
        r.plan.validation,
        r.plan.step,
        r.folds.len()
    )?;
    writeln!(w, "Grid {}: {}", r.grid.id, r.selection_rule)?;
    for entry in &r.grid.strategies {
        let params = serde_json::to_string(&entry.strategy).map_err(io::Error::other)?;
        writeln!(w, "  {}: {params}", entry.id)?;
    }
    writeln!(
        w,
        "INR {} / allocation {} bp / fee {} bp / adverse slippage {} bp",
        format_inr(c.initial_cash_paise),
        c.allocation_bps,
        c.fee_bps,
        c.slippage_bps
    )?;
    writeln!(w, "{}.", r.account_policy)?;
    for f in &r.folds {
        if let Some(gap) = &f.gap_before {
            writeln!(
                w,
                "Training only: {} to {} ({} sessions)",
                gap.first_date, gap.last_date, gap.bars
            )?;
        }
        writeln!(
            w,
            "\n{:02}  Train {} to {} ({})  ->  {}  ->  Validate {} to {} ({})",
            f.number,
            f.training.first_date,
            f.training.last_date,
            f.training.bars,
            f.selected_id,
            f.validation.first_date,
            f.validation.last_date,
            f.validation.bars
        )?;
        writeln!(w, "  Ranked training marks (INR):")?;
        for (index, rank) in f.training_ranking.iter().enumerate() {
            writeln!(
                w,
                "    {:>2}  {:<12} {:>11}  {:+.2}% / fills {} / fees {} / slippage {}",
                index + 1,
                rank.recipe_id,
                format_inr(rank.ending_equity_paise),
                rank.return_pct,
                rank.fills,
                format_inr(rank.fees_paise),
                format_inr(rank.slippage_paise)
            )?;
        }
        if f.training_ranking.iter().all(|s| s.fills == 0) {
            writeln!(w, "  No training fills: selected by ID tie-break alone.")?;
        }
        ledger(w, "Model", &f.validation_result)?;
        ledger(w, "Hold", &f.buy_and_hold)?;
        writeln!(w, "  Excess {:+.2} pp", f.excess_return_pp)?;
    }
    let s = &r.summary;
    writeln!(
        w,
        "\nValidation only: {} sessions / fills {} / positive folds {} / beat hold {}",
        s.validation_bars, s.fills, s.positive_folds, s.outperforming_folds
    )?;
    writeln!(
        w,
        "Arithmetic mean: {:+.2}% vs {:+.2}% hold / {:+.2} pp excess / worst fold drawdown {:.2}%",
        s.mean_return_pct,
        s.mean_buy_and_hold_return_pct,
        s.mean_excess_return_pp,
        s.worst_fold_drawdown_pct
    )?;
    if let Some(tail) = &r.unscored_tail {
        writeln!(
            w,
            "Unscored tail: {} to {} ({} sessions)",
            tail.first_date, tail.last_date, tail.bars
        )?;
    }
    Ok(())
}
