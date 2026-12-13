//! Historical, local-only strategy lab. Editing invalidates prior results
//! immediately. No execution path leads to an order, file write or network.
pub mod basket;
mod bundles;
pub mod forward;
mod history;
mod model;
mod report;
mod spot;
use crate::{Action, Desk, Job, Presets, workspace::Pane};
use artha_analytics::strategies::Strategy;
pub use bundles::{Library, Source};
use gpui::{Context, KeyDownEvent, ScrollHandle};
pub use history::{History, HistoryStatus};
pub use model::{Experiment, Form, Outcome, title};
pub use report::{Ledger, Unit};
pub use spot::Request as SpotRequest;
use std::sync::Arc;

pub const PAGE: usize = 6;
pub const MODELS_PER_PAGE: usize = 12;

#[derive(Clone, Copy)]
pub enum Command {
    Open,
    Forward,
    Fold(usize),
    Ranks,
    BackToSpot,
    Basket(basket::Command),
    Fill(usize),
    Run,
    Browse,
    PreviewPath,
    CancelPath,
    Review,
    CheckHistory,
    Builtins(bool),
    Strategy(usize),
    Symbol(bool),
    ResetDates,
    Focus(usize),
    Observation(usize),
    Tape(bool),
    Page(bool),
}

pub struct Lab {
    pub models: Vec<Strategy>,
    pub basket: Option<basket::Selection>,
    pub forward: Option<forward::Walk>,
    pub fill_index: Option<usize>,
    pub library: Option<Library>,
    pub path: Option<String>,
    pub selected: usize,
    pub form: Form,
    pub editing: Option<usize>,
    pub scroll: ScrollHandle,
    pub replace: bool,
    pub outcome: Option<Arc<Outcome>>,
    history: Option<History>,
    pub cursor: usize,
    pub hover: Option<usize>,
    pub daily: bool,
}

impl Lab {
    pub fn new(symbol: &str) -> Self {
        let models = Strategy::presets();
        let selected = models.iter().position(|s| s.name() == "macd").unwrap_or(0);
        let form = Form::new(symbol, models[selected]);
        Self {
            models,
            basket: None,
            forward: None,
            fill_index: None,
            library: None,
            path: None,
            selected,
            form,
            editing: None,
            scroll: ScrollHandle::new(),
            replace: false,
            outcome: None,
            history: None,
            cursor: 0,
            hover: None,
            daily: false,
        }
    }

    // Refresh and plain Enter must not run a user-selected grid or recipe.
    fn needs_explicit_run(&self, demo: bool) -> bool {
        self.library.is_some() || (self.forward.is_some() && !demo)
    }

    pub fn clear(&mut self) {
        self.outcome = None;
        self.history = None;
        if let Some(state) = &mut self.forward {
            state.study = None;
            state.selected = 0;
            state.page = 0;
        }
        self.fill_index = None;
        if let Some(state) = &mut self.basket {
            state.page = 0;
        }
        self.cursor = 0;
        self.hover = None;
    }

    fn finish(&mut self, outcome: Arc<Outcome>) {
        if self.basket.is_none() {
            self.form.fields[model::SYMBOL].value = outcome.report.instrument.clone();
        }
        if self.form.fields[model::FROM].value.is_empty() {
            self.form.fields[model::FROM].value = outcome.report.first_date.clone()
        }
        if self.form.fields[model::THROUGH].value.is_empty() {
            self.form.fields[model::THROUGH].value = outcome.report.last_date.clone()
        }
        if let Some(library) = &mut self.library {
            library.record(self.selected, &outcome);
        }
        self.cursor = outcome.report.bars - 1;
        self.outcome = Some(outcome);
    }

    pub fn tape_index(&self, output: &Outcome) -> usize {
        if self.daily {
            self.cursor
        } else if let Some(index) = self.fill_index
            && output.fills.get(index) == Some(&self.cursor)
        {
            index
        } else {
            output
                .fills
                .partition_point(|&i| i <= self.cursor)
                .saturating_sub(1)
        }
    }

    fn tape_page_size(&self) -> usize {
        // Reserve the gap and tail annotation line even at minimum height.
        // Navigation and rendering must agree on page boundaries.
        if self.forward.is_some() {
            forward::ROWS
        } else {
            PAGE
        }
    }

    /// Anchor the newest page at the end, even when the row count is
    /// not divisible by the page size.
    pub fn tape_range(&self, output: &Outcome) -> std::ops::Range<usize> {
        let n = if self.daily {
            output.report.bars
        } else {
            output.fills.len()
        };
        let reverse = n.saturating_sub(1).saturating_sub(self.tape_index(output));
        let size = self.tape_page_size();
        let end = n.saturating_sub(reverse / size * size);
        end.saturating_sub(size)..end
    }

    fn move_page(&mut self, back: bool) {
        let Some(out) = self.outcome.as_ref() else {
            return;
        };
        let index = self.tape_index(out);
        let size = self.tape_page_size();
        let target = if back {
            index.saturating_sub(size)
        } else {
            index + size
        };
        let count = out.fills.len();
        if self.daily {
            self.cursor = target.min(out.report.bars - 1);
        } else if count > 0 {
            let index = target.min(count - 1);
            self.cursor = out.fills[index];
            self.fill_index = Some(index);
        }
        self.hover = None;
    }
}

impl Desk {
    /// Automatic demo runs and generic refresh never test a local bundle.
    pub fn run_lab(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.pane, Some(Pane::Lab(lab)) if !lab.needs_explicit_run(self.view.demo)) {
            self.evaluate_lab(cx);
        }
    }

    fn evaluate_lab(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        if self.loading || self.picking || lab.path.is_some() {
            return;
        }
        lab.editing = None;
        lab.clear();
        if let Some(library) = &mut lab.library {
            library.trials.remove(&lab.selected);
        }
        if lab.forward.is_some() {
            self.evaluate_forward(cx);
            return;
        }
        if lab.basket.is_some() {
            self.evaluate_basket(cx);
            return;
        }
        if lab.form.spot.is_some() {
            let request = match SpotRequest::from_form(&lab.form) {
                Ok(request) => request,
                Err(err) => {
                    self.error = Some(format!("{err:#}"));
                    cx.notify();
                    return;
                }
            };
            self.request(
                |tx| Job::SpotReplay(Box::new(request), tx),
                |pane, out| {
                    if let Pane::Lab(lab) = pane {
                        lab.finish(out)
                    }
                },
                cx,
            );
            cx.notify();
            return;
        }
        let request = match lab.checked_experiment() {
            Ok(e) => e,
            Err(err) => {
                self.error = Some(format!("{err:#}"));
                cx.notify();
                return;
            }
        };
        let demo = self.view.demo;
        self.request(
            |tx| Job::Evaluate(demo, Box::new(request), tx),
            |pane, out| {
                if let Pane::Lab(lab) = pane {
                    lab.finish(out)
                }
            },
            cx,
        );
        cx.notify();
    }

    pub fn lab_command(&mut self, cmd: Command, cx: &mut Context<Self>) {
        if self.loading || self.picking {
            return;
        }
        if matches!(cmd, Command::Forward) {
            self.open_forward(cx);
            return;
        }
        if matches!(cmd, Command::Basket(basket::Command::Open)) {
            self.open_basket(cx);
            return;
        }
        if matches!(cmd, Command::Open) {
            if matches!(&self.pane, Some(Pane::Lab(lab)) if lab.form.spot.is_none() && lab.basket.is_none() && lab.forward.is_none())
            {
                return;
            }
            self.presets = Presets::default();
            self.explorer.enter(None, self.view.demo, "", "");
            self.searching = false;
            self.controls.expanded = false;
            self.cursor = None;
            self.error = None;
            let key = self
                .data
                .selected()
                .map(|r| r.symbol.as_str())
                .or_else(|| self.data.inventory.first().map(String::as_str))
                .unwrap_or("");
            self.pane = Some(Pane::Lab(Box::new(Lab::new(key))));
            if self.view.demo {
                self.run_lab(cx);
            }
            cx.notify();
            return;
        }
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        lab.editing = None;
        self.error = None;
        match cmd {
            Command::Open | Command::Forward => (),
            Command::Fold(index) => lab.select_fold(index),
            Command::Ranks => {
                if let Some(walk) = &mut lab.forward {
                    walk.ranks = true;
                    walk.page = 0;
                }
            }
            Command::Basket(action) => {
                self.error = lab.select_basket(action).err().map(|e| e.to_string());
            }
            Command::Fill(index) => {
                if let Some(out) = &lab.outcome
                    && let Some(&at) = out.fills.get(index)
                {
                    lab.cursor = at;
                    lab.fill_index = Some(index);
                    lab.hover = None;
                }
            }
            Command::BackToSpot => {
                if lab.form.spot.is_some() {
                    self.pane = None;
                }
            }
            Command::Run => self.evaluate_lab(cx),
            Command::Browse => self.browse_recipes(cx),
            Command::PreviewPath => {
                if let Some(path) = lab.path.as_ref().map(std::path::PathBuf::from) {
                    self.read_recipes(Source::Local(path), cx);
                }
            }
            Command::CancelPath => lab.path = None,
            Command::Review => lab.clear(),
            Command::CheckHistory => self.check_recipe_history(cx),
            Command::Builtins(copy) => lab.unload(copy),
            Command::Strategy(index) => {
                if lab.basket.is_some() || lab.forward.is_some() {
                    return;
                }
                lab.choose(index);
                if self.view.demo {
                    self.run_lab(cx);
                }
            }
            Command::Symbol(back) => {
                if lab.form.spot.is_some() || lab.basket.is_some() {
                    return;
                }
                let names = &self.data.inventory;
                if !names.is_empty() {
                    let key = &lab.form.fields[model::SYMBOL].value;
                    let at = names.iter().position(|v| v == key).unwrap_or(0);
                    let i = (at + if back { names.len() - 1 } else { 1 }) % names.len();
                    lab.form.fields[model::SYMBOL].value.clone_from(&names[i]);
                    lab.invalidate_window();
                    if self.view.demo {
                        self.run_lab(cx);
                    }
                }
            }
            Command::ResetDates => {
                lab.invalidate_window();
                lab.form.fields[model::FROM].value.clear();
                lab.form.fields[model::THROUGH].value.clear();
                if self.view.demo {
                    self.run_lab(cx);
                }
            }
            Command::Focus(index) => {
                if (lab.library.is_some() && index > model::THROUGH)
                    || (lab.form.spot.is_some() && index == model::SYMBOL)
                {
                    return;
                }
                lab.editing = Some(index);
                lab.replace = true;
                // Keep keyboard editing visible in short windows.
                lab.scroll.scroll_to_item(match index {
                    i if lab.forward.is_some() => match i {
                        model::SYMBOL => 1,
                        model::FROM | model::THROUGH => 2,
                        _ => 3,
                    },
                    model::SYMBOL if lab.basket.is_some() => 1,
                    model::SYMBOL => 2,
                    model::FROM | model::THROUGH => 3,
                    i if i >= lab.form.settings() => 5,
                    _ => 7,
                });
            }
            Command::Observation(index) => {
                if let Some(data) = &lab.outcome {
                    lab.cursor = index.min(data.report.bars - 1);
                    lab.fill_index = None;
                    if let Some(state) = &mut lab.basket {
                        state.page = 0;
                    }
                    lab.hover = None;
                }
            }
            Command::Tape(daily) => {
                if let Some(state) = &mut lab.basket {
                    state.tape = basket::Tape::Ledger;
                }
                if let Some(walk) = &mut lab.forward {
                    walk.ranks = false;
                }
                lab.daily = daily;
            }
            Command::Page(back) => {
                if let Some(walk) = &mut lab.forward
                    && walk.ranks
                {
                    walk.turn_page(back);
                } else {
                    lab.move_page(back);
                }
            }
        }
        cx.notify();
    }

    pub fn lab_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &mut self.pane else {
            return;
        };
        if lab.path.is_some() {
            self.recipe_path_key(e, cx);
            return;
        }
        let k = &e.keystroke;
        let cmd = k.modifiers.control || k.modifiers.platform;
        let key = k.key.as_str();
        if let Some(walk) = &lab.forward
            && let Some(action) = walk.key(key, cmd, k.modifiers.shift, lab.editing)
        {
            self.lab_command(action, cx);
            return;
        }
        if let Some(state) = &lab.basket
            && let Some(action) = state.key(key, cmd, k.modifiers.shift, lab.editing)
        {
            if !e.is_held
                || !matches!(
                    action,
                    Command::Basket(basket::Command::Toggle(_) | basket::Command::Compare(_))
                )
            {
                self.lab_command(action, cx);
            }
            return;
        }
        let action = match (cmd, key) {
            (false, "enter") if lab.needs_explicit_run(self.view.demo) => {
                lab.editing = None;
                cx.notify();
                return;
            }
            (_, "enter") if !e.is_held => Command::Run,
            (false, "tab") if lab.library.is_some() => {
                let index = if k.modifiers.shift {
                    (lab.editing.unwrap_or(0) + 2) % 3
                } else {
                    lab.editing.map_or(0, |i| (i + 1) % 3)
                };
                Command::Focus(index)
            }
            (false, "tab") => Command::Focus(lab.form.next_input(lab.editing, k.modifiers.shift)),
            _ if lab.editing.is_some() => {
                let index = lab.editing.unwrap();
                let mut input = None;
                match (cmd, key) {
                    (true, "a") => {
                        lab.replace = true;
                        cx.notify();
                        return;
                    }
                    (true, "v") => {
                        input = cx
                            .read_from_clipboard()
                            .and_then(|c| c.text())
                            .map(|s| s.trim().to_string());
                        if input.is_none() {
                            return;
                        }
                    }
                    (false, "backspace" | "delete") => (),
                    (false, _) => {
                        let typed = k.key_char.as_deref().unwrap_or(key);
                        if typed.len() != 1 {
                            return;
                        }
                        input = Some(typed.to_owned());
                    }
                    _ => return,
                }
                let filter = lab.basket.is_some() && index == 0;
                if !filter {
                    lab.invalidate_window();
                }
                self.error = lab
                    .form
                    .edit(index, lab.replace, input.as_deref())
                    .err()
                    .map(|e| format!("{e:#}"));
                if filter {
                    lab.refresh_filter();
                }
                lab.replace = false;
                cx.notify();
                return;
            }
            (false, "h") if !e.is_held && lab.library.is_some() && lab.outcome.is_none() => {
                Command::CheckHistory
            }
            (false, "up") => Command::Strategy(lab.selected.saturating_sub(1)),
            (false, "down") => Command::Strategy((lab.selected + 1).min(lab.models.len() - 1)),
            (false, "left") => Command::Observation(lab.cursor.saturating_sub(1)),
            (false, "right") => Command::Observation(lab.cursor + 1),
            (false, "home") => Command::Observation(0),
            (false, "end") => Command::Observation(usize::MAX),
            (false, "pageup") => Command::Page(true),
            (false, "pagedown") => Command::Page(false),
            (false, "t") => Command::Tape(!lab.daily),
            _ => return,
        };
        self.action(Action::Lab(action), cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use anyhow::Result;
    use artha_data::Database;

    #[test]
    fn linked_tape_and_daily_cursor_reset_when_inputs_change() -> Result<()> {
        let db = Database::memory()?;
        db.load_demo()?;
        let mut lab = Lab::new("NSE:ALPHA");
        lab.form.edit(model::THROUGH, true, Some("2025-04-30"))?;
        let output = Arc::new(lab.form.experiment()?.evaluate(&db)?);
        lab.finish(output.clone());
        let n = output.report.bars;
        assert_eq!(lab.cursor, n - 1);
        assert!(!output.fills.is_empty());
        assert_eq!(lab.tape_range(&output).end, output.fills.len());
        lab.daily = true;
        assert_eq!(lab.tape_range(&output), n - PAGE..n);
        lab.move_page(true);
        assert_eq!(lab.tape_range(&output), n - 2 * PAGE..n - PAGE);
        lab.move_page(false);
        assert_eq!(lab.cursor, n - 1);
        lab.hover = Some(2);
        lab.clear();
        assert!(lab.outcome.is_none() && lab.hover.is_none());
        assert_eq!(lab.cursor, 0);
        Ok(())
    }
}
