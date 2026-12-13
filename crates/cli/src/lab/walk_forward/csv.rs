//! Spreadsheet projection only. No strategy evaluation, date lookup or I/O.
//! Build the complete bounded ledger (<= 64 rows, <= 12 ranks per row)
//! before emitting even its header.
use super::{Report, SimulationResult, pending_side};
use anyhow::{Context, Result, ensure};
use artha_analytics::strategies::{Strategy, walk_forward::Fold};
use serde::Serialize;

const SCHEMA: &str = "artha.walk_forward.folds.v1";

#[derive(Serialize)]
struct Candidate<'a> {
    recipe_id: &'a str,
    strategy: Strategy,
    ending_equity_paise: i64,
    fills: usize,
}

// Preserve the original order, including exact ties. Never include free-form
// recipe or grid labels, paths, source strings, or raw plugin contents.
fn ranking(report: &Report, fold: &Fold) -> Result<String> {
    let mut candidates = Vec::with_capacity(fold.training_ranking.len());
    for score in &fold.training_ranking {
        let entry = report
            .grid
            .strategies
            .iter()
            .find(|r| r.id == score.recipe_id)
            .context("ranked candidate missing from grid")?;
        candidates.push(Candidate {
            recipe_id: &entry.id,
            strategy: entry.strategy,
            ending_equity_paise: score.ending_equity_paise,
            fills: score.fills,
        });
    }
    Ok(serde_json::to_string(&candidates)?)
}

// Quoting does not neutralize spreadsheet formulas. Accept only the compact
// ASCII fields produced here. A leading minus is valid only on finite numbers.
fn record<'a>(output: &mut String, cells: impl Iterator<Item = &'a str>) -> Result<()> {
    for (i, cell) in cells.enumerate() {
        if let Some(&first) = cell.as_bytes().first() {
            ensure!(
                cell.bytes().all(|byte| byte.is_ascii_graphic())
                    && (first.is_ascii_alphanumeric()
                        || matches!(first, b'[' | b'{')
                        || (first == b'-' && cell.parse::<f64>().is_ok_and(f64::is_finite))),
                "unsafe walk-forward CSV field"
            );
        }
        if i != 0 {
            output.push(',');
        }
        if cell.contains([',', '"']) {
            output.push('"');
            output.push_str(&cell.replace('"', "\"\""));
            output.push('"');
        } else {
            output.push_str(cell);
        }
    }
    output.push_str("\r\n");
    Ok(())
}

// Pair column names with their values so the header and rows cannot drift.
#[derive(Default)]
struct Row(Vec<(String, String)>);

impl Row {
    fn add(&mut self, name: impl Into<String>, value: impl ToString) {
        self.0.push((name.into(), value.to_string()));
    }

    fn account(&mut self, prefix: &str, leg: &SimulationResult, last_date: &str) {
        let key = |name: &str| format!("{prefix}_{name}");
        let first = leg.trades.first();
        self.add(key("ending_equity_paise"), leg.ending_equity_paise);
        self.add(key("ending_cash_paise"), leg.ending_cash_paise);
        self.add(key("ending_shares"), leg.ending_shares);
        self.add(key("fees_paise"), leg.fees_paise);
        self.add(key("slippage_paise"), leg.slippage_paise);
        self.add(key("fills"), leg.trades.len());
        self.add(key("closed_trades"), leg.closed_trades);
        self.add(key("skipped_entries"), leg.skipped_entries);
        self.add(
            key("first_fill_signal_date"),
            first.map_or("", |t| &t.signal_date),
        );
        self.add(key("first_fill_date"), first.map_or("", |t| &t.date));
        self.add(key("pending_side"), pending_side(leg.pending_side));
        self.add(
            key("pending_date"),
            leg.pending_side.map_or("", |_| last_date),
        );
    }

    fn append(&self, csv: &mut String, header: bool) -> Result<()> {
        if header {
            record(csv, self.0.iter().map(|(name, _)| name.as_str()))?;
        }
        record(csv, self.0.iter().map(|(_, value)| value.as_str()))
    }
}

pub(super) fn render(report: &Report, demo: bool) -> Result<String> {
    let mut csv = String::new();
    let provenance = if demo {
        "synthetic_demo"
    } else {
        "local_history"
    };
    let config = report.grid.strategies.first().context("empty grid")?.config;
    for (index, fold) in report.folds.iter().enumerate() {
        let gap = fold.gap_before.as_ref();
        let winner = fold
            .training_ranking
            .first()
            .context("empty training ranking")?;
        let model = &fold.validation_result;
        let hold = &fold.buy_and_hold;
        // No aggregate, tail or later-fold metadata enters a completed row.
        let mut row = Row::default();
        row.add("schema", SCHEMA);
        row.add("provenance", provenance);
        row.add("instrument", &report.instrument);
        row.add("fold", fold.number);
        row.add("decision_date", &fold.training.last_date);
        row.add("validation_first_date", &fold.validation.first_date);
        row.add("validation_last_date", &fold.validation.last_date);
        row.add("selected_id", &fold.selected_id);
        row.add("strategy", fold.selected_strategy.name());
        row.add("model_return_pct", model.return_pct);
        row.add("hold_return_pct", hold.return_pct);
        row.add("excess_return_pp", fold.excess_return_pp);
        row.add("model_max_drawdown_pct", model.max_drawdown_pct);
        row.add("hold_max_drawdown_pct", hold.max_drawdown_pct);
        row.add("grid_id", &report.grid.id);
        row.add("grid_version", report.grid.version);
        row.add("initial_train_bars", report.plan.initial_train);
        row.add("step_bars", report.plan.step);
        row.add("training_first_date", &fold.training.first_date);
        row.add("training_bars", fold.training.bars);
        row.add("gap_first_date", gap.map_or("", |w| &w.first_date));
        row.add("gap_last_date", gap.map_or("", |w| &w.last_date));
        row.add("gap_bars", gap.map_or(0, |w| w.bars));
        row.add("validation_bars", fold.validation.bars);
        row.add("training_equity_paise", winner.ending_equity_paise);
        row.add("training_fills", winner.fills);
        row.add("initial_cash_paise", config.initial_cash_paise);
        row.add("allocation_bps", config.allocation_bps);
        row.add("fee_bps", config.fee_bps);
        row.add("slippage_bps", config.slippage_bps);
        row.account("model", model, &fold.validation.last_date);
        row.account("hold", hold, &fold.validation.last_date);
        row.add(
            "selected_strategy_json",
            serde_json::to_string(&fold.selected_strategy)?,
        );
        row.add("training_ranking_json", ranking(report, fold)?);
        row.append(&mut csv, index == 0)?;
    }
    Ok(csv)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsafe_cells_are_refused_not_just_quoted() {
        for cell in [
            "=1+1",
            "@value",
            "+1+1",
            "-1+1",
            " =1",
            "\tvalue",
            "line\nbreak",
            "-inf",
        ] {
            assert!(record(&mut String::new(), std::iter::once(cell)).is_err());
        }
        let mut out = String::new();
        record(&mut out, ["-1.25", "", r#"{"x":1,"y":2}"#].into_iter()).unwrap();
        assert_eq!(out, "-1.25,,\"{\"\"x\"\":1,\"\"y\"\":2}\"\r\n");
    }
}
