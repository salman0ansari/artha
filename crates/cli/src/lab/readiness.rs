//! Explain the data needed for one daily replay without simulating anything.
use super::{Dataset, Output, RecipeBundle, Strategy, workspace};
use anyhow::{Context, Result};
use artha_data::{ObservationSpan, ReplayCoverage, ReplayInput};
use serde::Serialize;
use std::{io, path::PathBuf};

#[derive(clap::Args)]
pub struct Args {
    #[command(flatten)]
    input: Dataset,
    /// Use a recipe from this local JSON bundle instead of a preset.
    #[arg(long, requires = "strategy", value_name = "FILE.json")]
    plugin: Option<PathBuf>,
    /// Preset from lab list (default: buy_and_hold), or recipe ID with --plugin.
    #[arg(long)]
    strategy: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "snake_case")]
enum Status {
    Ready,
    PartialRange,
    NoHistory,
    EmptyRange,
    InsufficientHistory,
    ResearchOnly,
}

#[derive(Serialize)]
struct Report {
    #[serde(flatten)]
    coverage: ReplayCoverage,
    granularity: &'static str,
    from: Option<String>,
    through: Option<String>,
    strategy: Strategy,
    recipe: Option<String>,
    requires_volume: bool,
    minimum_bars: usize,
    closes_before_next_open: usize,
    eligible_available_rows: usize,
    eligible_selected_rows: usize,
    additional_rows_needed: Option<usize>,
    status: Status,
    explanation: String,
    notes: Vec<&'static str>,
}

pub fn run(args: Args, db: Option<PathBuf>, out: &Output) -> Result<()> {
    let (strategy, recipe) = if let Some(path) = args.plugin {
        let bundle = RecipeBundle::read(&path)?;
        let entry = bundle
            .strategies
            .iter()
            .find(|r| Some(&r.id) == args.strategy.as_ref())
            .context("unknown strategy recipe ID")?;
        (entry.strategy, Some(entry.id.clone()))
    } else {
        let name = args.strategy.as_deref().unwrap_or("buy_and_hold");
        let preset = Strategy::presets()
            .into_iter()
            .find(|s| s.name() == name)
            .context("unknown strategy preset; see lab list")?;
        (preset, None)
    };
    let minimum_bars = strategy.minimum_bars()?;
    let path;
    let source = if out.demo {
        ReplayInput::Demo
    } else {
        path = workspace(db)?;
        ReplayInput::Workspace(&path)
    };
    let Dataset {
        instrument,
        from,
        through,
    } = args.input;
    let coverage = source.coverage(
        &instrument,
        from.as_deref(),
        through.as_deref(),
        minimum_bars,
    )?;
    let eligible_available_rows = if coverage.research_only {
        0
    } else {
        coverage.available.rows
    };
    let eligible_selected_rows = if coverage.research_only {
        0
    } else {
        coverage.selected.rows
    };
    let deficit = minimum_bars.saturating_sub(eligible_selected_rows);
    let mut notes = Vec::new();
    if coverage.starts_before_history {
        notes.push("Requested start predates the available history.");
    }
    if coverage.ends_after_history {
        notes.push("Requested end extends beyond the available history.");
    }
    let (status, explanation) = if coverage.research_only {
        (Status::ResearchOnly, "Research-only: an NSE website tag blocks the entire symbol, even outside the selected dates. Use a separate authorized workspace or --demo.".into())
    } else if coverage.available.rows == 0 {
        (
            Status::NoHistory,
            "No daily history for this symbol.".into(),
        )
    } else if coverage.selected.rows == 0 {
        let reason = if through
            .as_ref()
            .zip(coverage.available.first_date.as_ref())
            .is_some_and(|(end, first)| end < first)
        {
            "The requested range ends before the first stored date."
        } else if from
            .as_ref()
            .zip(coverage.available.last_date.as_ref())
            .is_some_and(|(start, last)| start > last)
        {
            "The requested range starts after the last stored date."
        } else {
            "No observations in the requested range. Change the window to include stored dates."
        };
        (Status::EmptyRange, reason.into())
    } else if deficit == 1 {
        (Status::InsufficientHistory, "One more observed bar needed: enough closes for a decision, but no following open in this window.".into())
    } else if deficit > 1 {
        (
            Status::InsufficientHistory,
            format!(
                "Need {deficit} more observed bars for warm-up and the following open. Earlier rows outside the window do not count."
            ),
        )
    } else if !notes.is_empty() {
        (
            Status::PartialRange,
            "Enough data only for the observed subset of the requested range.".into(),
        )
    } else {
        (
            Status::Ready,
            "Ready: the observed history meets the minimum for this strategy.".into(),
        )
    };
    notes
        .push("Only observed dates count. Calendar completeness and data rights are not verified.");
    let report = Report {
        coverage,
        granularity: "1d",
        from,
        through,
        strategy,
        recipe,
        requires_volume: strategy.requires_volume(),
        minimum_bars,
        closes_before_next_open: minimum_bars - 1,
        eligible_available_rows,
        eligible_selected_rows,
        additional_rows_needed: (!matches!(status, Status::ResearchOnly)).then_some(deficit),
        status,
        explanation,
        notes,
    };
    out.show(&report, |o| report.write(o))
}

impl Report {
    fn write(&self, o: &mut dyn io::Write) -> io::Result<()> {
        let coverage = &self.coverage;
        write!(
            o,
            "{} / daily OHLCV (1d) / {}",
            coverage.instrument,
            self.strategy.name()
        )?;
        if let Some(id) = &self.recipe {
            write!(o, " / recipe {id}")?;
        }
        writeln!(o)?;
        write_span(
            o,
            "Available",
            &coverage.available,
            self.eligible_available_rows,
        )?;
        if self.from.is_some() || self.through.is_some() {
            writeln!(
                o,
                "Requested: {} to {} inclusive",
                self.from.as_deref().unwrap_or("earliest"),
                self.through.as_deref().unwrap_or("latest")
            )?;
        }
        write_span(
            o,
            "Selected",
            &coverage.selected,
            self.eligible_selected_rows,
        )?;
        writeln!(
            o,
            "Minimum: {} daily bars ({} observed close{} plus one following open)",
            self.minimum_bars,
            self.closes_before_next_open,
            if self.closes_before_next_open == 1 {
                ""
            } else {
                "s"
            }
        )?;
        if let Some(day) = &coverage.first_possible_decision_date {
            writeln!(
                o,
                "Earliest possible decision: {day} / following open: {}",
                coverage
                    .first_possible_open_date
                    .as_deref()
                    .unwrap_or("unavailable")
            )?;
        }
        writeln!(o, "{}", self.explanation)?;
        for note in &self.notes {
            writeln!(o, "{note}")?;
        }
        Ok(())
    }
}

fn write_span(
    o: &mut dyn io::Write,
    label: &str,
    span: &ObservationSpan,
    eligible: usize,
) -> io::Result<()> {
    write!(
        o,
        "{label}: {} row{}",
        span.rows,
        if span.rows == 1 { "" } else { "s" }
    )?;
    if let (Some(start), Some(end)) = (&span.first_date, &span.last_date) {
        write!(o, " / {start} to {end}")?;
    }
    writeln!(o, " / {eligible} eligible for simulation")
}
