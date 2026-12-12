//! Equity-only basket lab. Selection and comparison membership are separate;
//! the simulator only sees the user-selected set after provenance checks.
mod model;
#[cfg(test)]
mod tests;
use super::{Command as LabCommand, Desk, Form, Job, Lab, Outcome, Pane, model::Input};
use anyhow::{Result, ensure};
use artha_analytics::{
    basket::{BasketDecision, MAX_ASSETS},
    strategies::Strategy,
};
use gpui::Context;
pub use model::{Details, Named, Request};
use std::collections::BTreeSet;

pub const EVERY: usize = 7;
pub const LOOKBACK: usize = 8;
pub const TOP: usize = 9;
pub const LIST: usize = 5;
pub const TABLE: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tape {
    Decisions,
    Holdings,
    Ledger,
}

#[derive(Clone, Copy)]
pub enum Command {
    Open,
    Mode(bool),
    Move(bool),
    ListPage(bool),
    Toggle(usize),
    Compare(Option<usize>),
    Clear,
    Members,
    Tape(Tape),
    Decision(bool),
    Page(bool),
}

pub struct Selection {
    pub inventory: Vec<String>,
    pub visible: Vec<usize>,
    pub at: usize,
    pub members: BTreeSet<String>,
    pub benchmark: Option<String>,
    pub only_members: bool,
    pub momentum: bool,
    pub tape: Tape,
    pub page: usize,
}

impl Selection {
    fn filter(&mut self, query: &str) {
        self.visible = self
            .inventory
            .iter()
            .enumerate()
            .filter(|(_, symbol)| {
                symbol.contains(query) && (!self.only_members || self.members.contains(*symbol))
            })
            .map(|(idx, _)| idx)
            .collect();
        self.at = self.at.min(self.visible.len().saturating_sub(1));
    }

    fn move_by(&mut self, back: bool, amount: usize) {
        self.at = if back {
            self.at.saturating_sub(amount)
        } else {
            (self.at + amount).min(self.visible.len().saturating_sub(1))
        };
    }

    fn toggle(&mut self, at: usize) -> Result<()> {
        let Some(index) = self.visible.get(at) else {
            return Ok(());
        };
        let key = &self.inventory[*index];
        if !self.members.remove(key) {
            ensure!(
                self.members.len() < MAX_ASSETS,
                "Maximum {MAX_ASSETS} members."
            );
            self.members.insert(key.clone());
        }
        self.at = at;
        Ok(())
    }

    fn compare(&mut self, at: Option<usize>) {
        let Some(at) = at else {
            self.benchmark = None;
            return;
        };
        let Some(index) = self.visible.get(at) else {
            return;
        };
        let key = &self.inventory[*index];
        self.benchmark = (self.benchmark.as_ref() != Some(key)).then(|| key.clone());
        self.at = at;
    }

    pub fn row_count(&self, output: &Outcome, cursor: usize) -> usize {
        let Some(details) = &output.report.basket else {
            return 0;
        };
        match self.tape {
            Tape::Ledger => 0,
            Tape::Holdings => details.positions.len(),
            Tape::Decisions => self.decision(output, cursor).map_or(0, |d| d.ranking.len()),
        }
    }

    pub fn decision<'a>(&self, output: &'a Outcome, cursor: usize) -> Option<&'a BasketDecision> {
        let data = output.report.basket.as_ref()?;
        let date = &output.report.result.equity.get(cursor)?.date;
        data.decisions.get(data.decision_at(date)?)
    }

    fn next_input(&self, current: Option<usize>, back: bool) -> usize {
        let order: &[usize] = if self.momentum {
            &[0, 1, 2, EVERY, LOOKBACK, TOP, 3, 4, 5, 6]
        } else {
            &[0, 1, 2, EVERY, 3, 4, 5, 6]
        };
        let n = order.len();
        let Some(i) = order.iter().position(|&ix| current == Some(ix)) else {
            return order[if back { n - 1 } else { 0 }];
        };
        order[(i + if back { n - 1 } else { 1 }) % n]
    }

    pub fn key(
        &self,
        key: &str,
        cmd: bool,
        shift: bool,
        editing: Option<usize>,
    ) -> Option<LabCommand> {
        let command = match (cmd, key) {
            (true, "f") => return Some(LabCommand::Focus(0)),
            (false, "tab") => return Some(LabCommand::Focus(self.next_input(editing, shift))),
            (false, "enter") if editing == Some(0) => Command::Toggle(self.at),
            (false, "up" | "down") if editing.is_none() || editing == Some(0) => {
                Command::Move(key == "up")
            }
            _ if editing.is_some() => return None,
            (false, "space") => Command::Toggle(self.at),
            (false, "b") => Command::Compare(Some(self.at)),
            (false, "d") => Command::Tape(Tape::Decisions),
            (false, "p") => Command::Tape(Tape::Holdings),
            (false, "j" | "k") => Command::Decision(key == "j"),
            (false, "pageup" | "pagedown") if self.tape != Tape::Ledger => {
                Command::Page(key == "pageup")
            }
            (false, "1" | "2") => Command::Mode(key == "2"),
            _ => return None,
        };
        Some(LabCommand::Basket(command))
    }
}

impl Lab {
    pub fn for_basket(inventory: &[String], current: Option<&str>, demo: bool) -> Self {
        let mut lab = Self::new("");
        let mut form = Form::new("", Strategy::BuyAndHold);
        form.fields[0].label = "Filter · Ctrl / Cmd+F".into();
        form.fields
            .push(Input::new("Every · sessions", "10".into()));
        form.fields.push(Input::new("Lookback", "10".into()));
        form.fields.push(Input::new("Top N", "2".into()));
        if demo {
            form.fields[3].value = "100000".into();
            form.fields[5].value = "10".into();
            form.fields[6].value = "5".into();
        }
        let at = inventory
            .iter()
            .position(|key| Some(key.as_str()) == current)
            .unwrap_or(0);
        let members = if demo {
            inventory.iter().take(4).cloned().collect::<BTreeSet<_>>()
        } else {
            inventory
                .iter()
                .filter(|key| Some(key.as_str()) == current)
                .cloned()
                .collect()
        };
        lab.basket = Some(Selection {
            inventory: inventory.to_vec(),
            visible: (0..inventory.len()).collect(),
            at,
            momentum: members.len() >= 3,
            members,
            benchmark: None,
            only_members: false,
            tape: Tape::Decisions,
            page: 0,
        });
        lab.form = form;
        lab
    }

    pub fn refresh_filter(&mut self) {
        if let Some(state) = &mut self.basket {
            state.at = 0;
            state.filter(&self.form.fields[0].value);
        }
    }

    pub fn select_basket(&mut self, action: Command) -> Result<()> {
        let Some(state) = &mut self.basket else {
            return Ok(());
        };
        let mut invalidate = false;
        match action {
            Command::Open => (),
            Command::Mode(momentum) => {
                if state.momentum != momentum {
                    state.momentum = momentum;
                    invalidate = true;
                }
            }
            Command::Move(back) => state.move_by(back, 1),
            Command::ListPage(back) => state.move_by(back, LIST),
            Command::Toggle(at) => {
                if at >= state.visible.len() {
                    return Ok(());
                }
                state.toggle(at)?;
                state.filter(&self.form.fields[0].value);
                invalidate = true;
            }
            Command::Compare(at) => {
                let previous = state.benchmark.clone();
                state.compare(at);
                invalidate = state.benchmark != previous;
            }
            Command::Clear => {
                state.members.clear();
                state.benchmark = None;
                state.only_members = false;
                state.at = 0;
                self.form.fields[0].value.clear();
                state.filter("");
                invalidate = true;
            }
            Command::Members => {
                state.only_members = !state.only_members;
                state.at = 0;
                state.filter(&self.form.fields[0].value);
            }
            Command::Tape(tape) => {
                state.page = 0;
                state.tape = tape;
            }
            Command::Decision(back) => {
                let Some(output) = &self.outcome else {
                    return Ok(());
                };
                let Some(details) = &output.report.basket else {
                    return Ok(());
                };
                let marks = &output.report.result.equity;
                let at = details.decision_at(&marks[self.cursor].date);
                let target = if back {
                    at.unwrap_or(0).saturating_sub(1)
                } else {
                    at.map_or(0, |i| i + 1)
                        .min(details.decisions.len().saturating_sub(1))
                };
                if let Some(d) = details.decisions.get(target)
                    && let Ok(i) = marks.binary_search_by(|m| m.date.cmp(&d.signal_date))
                {
                    self.cursor = i;
                    self.hover = None;
                    self.fill_index = None;
                    state.page = 0;
                    state.tape = Tape::Decisions;
                }
            }
            Command::Page(back) => {
                if let Some(output) = &self.outcome {
                    let n = state.row_count(output, self.cursor);
                    state.page = if back {
                        state.page.saturating_sub(1)
                    } else {
                        (state.page + 1).min(n.saturating_sub(1) / TABLE)
                    };
                }
            }
        }
        if invalidate {
            self.clear();
        }
        Ok(())
    }
}

impl Desk {
    pub(super) fn open_basket(&mut self, cx: &mut Context<Self>) {
        if matches!(&self.pane,Some(Pane::Lab(l)) if l.basket.is_some()) {
            return;
        }
        self.presets = Default::default();
        self.explorer.enter(None, self.view.demo, "", "");
        self.searching = false;
        self.controls.expanded = false;
        self.cursor = None;
        self.error = None;
        let key = self.data.selected().map(|r| r.symbol.as_str());
        let lab = Lab::for_basket(&self.data.inventory, key, self.view.demo);
        self.pane = Some(Pane::Lab(Box::new(lab)));
        if self.view.demo {
            self.run_lab(cx);
        }
        cx.notify();
    }

    pub(super) fn evaluate_basket(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Lab(lab)) = &self.pane else {
            return;
        };
        let Some(state) = &lab.basket else {
            return;
        };
        let request = match Request::new(&lab.form, state) {
            Ok(request) => request,
            Err(e) => {
                self.error = Some(format!("{e:#}"));
                cx.notify();
                return;
            }
        };
        let demo = self.view.demo;
        self.request(
            |tx| Job::Basket(demo, Box::new(request), tx),
            |pane, out| {
                if let Pane::Lab(lab) = pane {
                    lab.finish(out)
                }
            },
            cx,
        );
        cx.notify();
    }
}
