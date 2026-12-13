//! Walk-forward is a read-only projection of the analytics engine. Each fold
//! owns its own chart and tape: the cash reset is never a plotted return.
use super::{Command, Desk, Form, Job, Lab, Outcome, Pane, model::Input, report::Report};
use anyhow::{Context as _, Result, ensure};
use artha_analytics::strategies::{
    RecipeBundle, SimulationReport, Strategy,
    walk_forward::{Plan, Score, Summary, Window, evaluate},
};
use artha_data::Database;
use artha_domain::normalize_instrument;
use gpui::Context;
use std::sync::Arc;

#[cfg(test)]
mod tests;

const GRID: &[u8] = include_bytes!("../../../cli/fixtures/walk-forward.json");
const INPUTS: [usize; 6] = [0, 1, 2, 7, 8, 9];
pub const FOLDS: usize = 5;
pub const ROWS: usize = 4;

#[derive(Default)]
pub struct Walk {
    pub grid: Option<RecipeBundle>,
    pub study: Option<Study>,
    pub selected: usize,
    pub ranks: bool,
    pub page: usize,
}

pub struct Study {
    pub folds: Vec<Fold>,
    pub history: Window,
    pub tail: Option<Window>,
    pub summary: Summary,
}

pub struct Fold {
    pub training: Window,
    pub validation: Window,
    pub gap: Option<Window>,
    pub winner: String,
    pub scores: Vec<Score>,
    pub outcome: Arc<Outcome>,
}

pub struct Request {
    symbol: String,
    from: Option<String>,
    through: Option<String>,
    plan: Plan,
    grid: RecipeBundle,
}

impl Request {
    pub fn evaluate(&self, db: &Database) -> Result<Study> {
        // The gate covers every row of the instrument, even observations
        // excluded below. Neither a chart snapshot nor a quote is a source.
        let mut bars = db.simulation_history(&self.symbol)?;
        ensure!(
            !bars.is_empty(),
            "No local history for {}. Import authorized prices first.",
            self.symbol
        );
        bars.retain(|b| {
            self.from.as_ref().is_none_or(|d| b.date >= *d)
                && self.through.as_ref().is_none_or(|d| b.date <= *d)
        });
        ensure!(
            !bars.is_empty(),
            "No observed closes inside this date window."
        );
        let report = evaluate(&bars, &self.grid, self.plan)?;
        let mut folds = Vec::with_capacity(report.folds.len());
        for fold in report.folds {
            let projected = Report::equity(SimulationReport {
                instrument: report.instrument.clone(),
                strategy: fold.selected_strategy,
                // The engine enforces identical execution settings.
                config: report.grid.strategies[0].config,
                first_date: fold.validation.first_date.clone(),
                last_date: fold.validation.last_date.clone(),
                bars: fold.validation.bars,
                result: fold.validation_result,
                buy_and_hold: fold.buy_and_hold,
                excess_return_pp: fold.excess_return_pp,
            })?;
            folds.push(Fold {
                training: fold.training,
                validation: fold.validation,
                gap: fold.gap_before,
                winner: fold.selected_id,
                scores: fold.training_ranking,
                outcome: Arc::new(Outcome::new(projected, 0)?),
            });
        }
        Ok(Study {
            folds,
            history: report.history,
            tail: report.unscored_tail,
            summary: report.summary,
        })
    }
}

impl Walk {
    pub fn plan(&self, form: &Form) -> Result<Plan> {
        let grid = self
            .grid
            .as_ref()
            .context("Choose a local JSON grid first.")?;
        let length = |i: usize| -> Result<usize> {
            let field = form.fields.get(i).context("Missing walk-forward input.")?;
            field
                .value
                .parse()
                .with_context(|| format!("{} must be a whole session count.", field.label))
        };
        let plan = Plan {
            initial_train: length(7)?,
            validation: length(8)?,
            step: length(9)?,
        };
        plan.validate_grid(grid)?;
        Ok(plan)
    }

    pub fn input_issue(&self, form: &Form) -> Option<String> {
        if self.study.is_some() || self.grid.is_none() {
            return None;
        }
        self.request(form).err().map(|e| format!("{e:#}"))
    }

    fn request(&self, form: &Form) -> Result<Request> {
        ensure!(
            form.spot.is_none(),
            "Walk-forward requires a single equity."
        );
        let plan = self.plan(form)?;
        let (from, through) = form.bounds()?;
        Ok(Request {
            symbol: normalize_instrument(&form.fields[0].value)?,
            plan,
            from,
            through,
            grid: self
                .grid
                .as_ref()
                .context("Missing parameter grid.")?
                .clone(),
        })
    }

    pub fn current(&self) -> Option<&Fold> {
        self.study.as_ref()?.folds.get(self.selected)
    }

    pub(super) fn turn_page(&mut self, back: bool) {
        let last = self
            .current()
            .map_or(0, |f| f.scores.len().saturating_sub(1) / ROWS);
        self.page = if back {
            self.page.saturating_sub(1)
        } else {
            (self.page + 1).min(last)
        };
    }

    pub(super) fn key(
        &self,
        key: &str,
        cmd: bool,
        shift: bool,
        editing: Option<usize>,
    ) -> Option<Command> {
        if cmd {
            return None;
        }
        if key == "tab" {
            let n = INPUTS.len();
            let current = INPUTS.iter().position(|i| Some(*i) == editing);
            let next = if shift {
                (current.unwrap_or(0) + n - 1) % n
            } else {
                current.map_or(0, |i| (i + 1) % n)
            };
            return Some(Command::Focus(INPUTS[next]));
        }
        if editing.is_some() {
            return None;
        }
        match key {
            "up" => Some(Command::Fold(self.selected.saturating_sub(1))),
            "down" => Some(Command::Fold(self.selected + 1)),
            "d" => Some(Command::Ranks),
            _ => None,
        }
    }
}

impl Lab {
    fn for_forward(symbol: &str, demo: bool) -> Result<Self> {
        let mut lab = Self::new(symbol);
        // Only ticker and date controls are shared with the stock form.
        // Costs and strategy parameters come exclusively from the typed grid.
        lab.form = Form::new(symbol, Strategy::BuyAndHold);
        lab.form.fields.extend([
            Input::new("Initial train", "45".into()),
            Input::new("Validation", "15".into()),
            Input::new("Step", "15".into()),
        ]);
        lab.forward = Some(Walk {
            grid: demo.then(|| RecipeBundle::parse(GRID)).transpose()?,
            ..Walk::default()
        });
        Ok(lab)
    }

    fn install_study(&mut self, study: Study) {
        let Some(walk) = &mut self.forward else {
            return;
        };
        if self.form.fields[1].value.is_empty() {
            self.form.fields[1]
                .value
                .clone_from(&study.history.first_date);
        }
        if self.form.fields[2].value.is_empty() {
            self.form.fields[2]
                .value
                .clone_from(&study.history.last_date);
        }
        walk.ranks = true;
        walk.study = Some(study);
        self.select_fold(usize::MAX);
    }

    pub(super) fn select_fold(&mut self, at: usize) {
        let Some(walk) = &mut self.forward else {
            return;
        };
        let Some(study) = &walk.study else {
            return;
        };
        walk.selected = at.min(study.folds.len() - 1);
        walk.page = 0;
        let output = study.folds[walk.selected].outcome.clone();
        self.cursor = output.report.bars - 1;
        self.outcome = Some(output);
        self.hover = None;
        self.fill_index = None;
    }
}

impl Desk {
    pub(super) fn open_forward(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.pane,Some(Pane::Lab(l)) if l.forward.is_some()) {
            return;
        }
        let symbol = if self.view.demo {
            "BSE:900001"
        } else {
            self.data
                .selected()
                .map(|r| r.symbol.as_str())
                .or_else(|| self.data.inventory.first().map(String::as_str))
                .unwrap_or("")
        };
        let lab = match Lab::for_forward(symbol, self.view.demo) {
            Ok(lab) => lab,
            Err(err) => {
                self.error = Some(format!("{err:#}"));
                cx.notify();
                return;
            }
        };
        self.presets = Default::default();
        self.explorer.enter(None, self.view.demo, "", "");
        self.searching = false;
        self.controls.expanded = false;
        self.cursor = None;
        self.error = None;
        self.pane = Some(Pane::Lab(Box::new(lab)));
        if self.view.demo {
            self.run_lab(cx);
        }
        cx.notify();
    }

    pub(super) fn evaluate_forward(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &self.pane else {
            return;
        };
        let Some(walk) = &lab.forward else {
            return;
        };
        let request = match walk.request(&lab.form) {
            Ok(request) => request,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
                return;
            }
        };
        let demo = self.view.demo;
        self.request(
            |tx| Job::Forward(demo, Box::new(request), tx),
            |pane, study| {
                if let Pane::Lab(lab) = pane {
                    lab.install_study(study);
                }
            },
            cx,
        );
        cx.notify();
    }
}
