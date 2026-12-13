//! An explicit, disposable screen over the current Desk. The view owns the
//! only strong ticket; closing it cancels the scan at an instrument boundary.
use super::company::Section;
use crate::{
    Desk,
    store::{Job, WATCH},
};
use anyhow::{Context as _, Result, ensure};
use artha_analytics::{ScreenFilter, ScreenQuery, ScreenRow, screen_query};
use artha_data::Database;
use artha_domain::validate_date;
use gpui::{Context, KeyDownEvent};
use std::sync::{Arc, Weak};

mod lists;
pub use lists::{LIST_PAGE, ListPicker};

pub const LIMIT: usize = 1_000;
const QUERY_LEN: usize = 512;
const DATE_LEN: usize = 10;
pub const EXAMPLES: [&str; 3] = [
    "close > sma20",
    "return5_pct > 0 AND volume >= 50000",
    "rsi14 < 30",
];

pub fn page_size(height: f32) -> usize {
    ((height - 428.) / 32.).floor().clamp(1., 18.) as usize
}

#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub enum Focus {
    #[default]
    Query,
    Date,
    Results,
}

#[derive(Clone, Copy)]
pub enum Command {
    Open,
    Close,
    Edit(Focus),
    Example(&'static str),
    Watch(bool),
    Lists,
    PickList(usize),
    ListPage(usize),
    Run,
    Select(usize),
    Chart,
}

#[derive(Default)]
pub struct Editor {
    pub text: String,
    pub cursor: usize,
    pub selected: bool,
    rejected: bool,
}

impl Editor {
    fn select(&mut self) {
        self.cursor = self.text.len();
        self.selected = true;
    }

    // Only printable ASCII enters either field. Never execute the old value
    // after a rejected paste, including a date that would silently become latest.
    fn change(&mut self, input: Option<&str>, delete: bool, limit: usize) {
        if let Some(text) = input
            && (text.is_empty()
                || text.len() > limit - if self.selected { 0 } else { self.text.len() }
                || !text.bytes().all(|b| (32..=126).contains(&b)))
        {
            self.rejected = true;
            self.select();
            return;
        }
        self.rejected = false;
        let replace = std::mem::take(&mut self.selected);
        if replace {
            self.text.clear();
            self.cursor = 0;
        }
        if let Some(text) = input {
            self.text.insert_str(self.cursor, text);
            self.cursor += text.len();
        } else if !replace && delete && self.cursor < self.text.len() {
            self.text.remove(self.cursor);
        } else if !replace && !delete && self.cursor > 0 {
            self.cursor -= 1;
            self.text.remove(self.cursor);
        }
    }

    pub fn visible(&self, capacity: usize) -> (String, String) {
        let start = self
            .cursor
            .saturating_sub(capacity * 3 / 4)
            .min(self.text.len().saturating_sub(capacity));
        let end = (start + capacity).min(self.text.len());
        let mut left = self.text[start..self.cursor].to_owned();
        let mut right = self.text[self.cursor..end].to_owned();
        if start > 0 {
            left.insert(0, '…');
        }
        if end < self.text.len() {
            right.push('…');
        }
        (left, right)
    }
}

pub struct Hit {
    pub row: ScreenRow,
    pub plot: crate::chart::Plot,
}

#[derive(Default)]
pub struct Report {
    pub expression: String,
    pub through: String,
    pub list: Option<String>,
    pub members: usize,
    pub scanned: usize,
    pub matches: usize,
    pub hits: Vec<Hit>,
}

pub struct Request {
    formula: ScreenQuery,
    expression: String,
    through: String,
    list: Option<String>,
    ticket: Weak<()>,
}

impl Request {
    pub fn cancelled(&self) -> bool {
        self.ticket.strong_count() == 0
    }

    pub fn run(self, db: &Database) -> Result<Report> {
        let active = || {
            ensure!(self.ticket.strong_count() > 0, "Screen cancelled");
            Ok::<(), anyhow::Error>(())
        };
        active()?;
        let mut report = Report {
            expression: self.expression,
            through: self.through,
            list: self.list,
            ..Default::default()
        };
        let cutoff = (!report.through.is_empty()).then_some(report.through.as_str());
        let filter = ScreenFilter::default();
        let visit = |history: &[artha_domain::Bar]| {
            active()?;
            report.scanned += 1;
            if let Some(row) = screen_query(history, &filter, &self.formula)?.pop() {
                report.matches += 1;
                // Keep counting after the display cap. Never copy entire histories to GPUI.
                if report.hits.len() < LIMIT {
                    let plot =
                        crate::chart::Plot::recent(history)?.context("No stored observation")?;
                    report.hits.push(Hit { row, plot });
                }
            }
            Ok(())
        };
        if let Some(name) = report.list.as_deref() {
            report.members = db.for_each_watchlist_history(cutoff, name, visit)?;
        } else {
            db.for_each_history_through(cutoff, visit)?;
        }
        active()?;
        Ok(report)
    }
}

#[derive(Default)]
pub struct Screens {
    pub query: Editor,
    pub date: Editor,
    pub watch: bool,
    pub list_name: String,
    pub picker: Option<ListPicker>,
    pub focus: Focus,
    pub at: usize,
    pub result: Option<Report>,
    error: Option<String>,
    // An edited draft or failed rerun never re-arms a previous symbol.
    stale: bool,
    pending: Option<Arc<()>>,
}

impl Screens {
    pub fn new() -> Self {
        let mut state = Self {
            list_name: WATCH.to_owned(),
            ..Self::default()
        };
        state.example(EXAMPLES[0]);
        state
    }

    pub fn busy(&self) -> bool {
        self.pending.is_some()
    }

    pub fn problem(&self) -> Option<&str> {
        if self.query.rejected {
            Some("Replace the expression with one line of plain text (up to 512 ASCII characters).")
        } else if self.date.rejected {
            Some("Replace the cutoff with YYYY-MM-DD or clear the field.")
        } else {
            self.error.as_deref()
        }
    }

    pub fn current(&self) -> bool {
        !self.busy()
            && !self.stale
            && self.problem().is_none()
            && self.result.as_ref().is_some_and(|r| {
                r.expression == self.query.text
                    && r.through == self.date.text
                    && r.list.as_deref() == self.scope()
            })
    }

    pub fn scope(&self) -> Option<&str> {
        self.watch.then_some(self.list_name.as_str())
    }

    fn scope_changed(&mut self, watch: bool) {
        self.watch = watch;
        self.invalidate();
        if self.focus == Focus::Results {
            self.edit(Focus::Query);
        }
    }

    pub fn chosen(&self) -> Option<&Hit> {
        self.current().then_some(())?;
        self.result.as_ref()?.hits.get(self.at)
    }

    fn edit(&mut self, field: Focus) {
        self.focus = field;
        match field {
            Focus::Query => self.query.select(),
            Focus::Date => self.date.select(),
            Focus::Results => (),
        }
    }

    fn cycle(&mut self, back: bool) {
        use Focus::*;
        let next = match (self.focus, back) {
            (Query, true) | (Date, false) if self.chosen().is_some() => Results,
            (Query, _) | (Results, true) => Date,
            _ => Query,
        };
        self.edit(next);
    }

    fn select(&mut self, index: usize) {
        if self.current()
            && let Some(result) = &self.result
            && !result.hits.is_empty()
        {
            self.at = index.min(result.hits.len() - 1);
            self.focus = Focus::Results;
        }
    }

    fn invalidate(&mut self) {
        self.error = None;
        self.stale = true;
    }

    fn example(&mut self, text: &str) {
        self.query = Editor::default();
        self.query.change(Some(text), false, QUERY_LEN);
        self.edit(Focus::Query);
        self.invalidate();
    }

    fn begin(&mut self) -> Option<Request> {
        if self.busy() || self.picker.is_some() || self.query.rejected || self.date.rejected {
            return None;
        }
        self.invalidate();
        let formula = match ScreenQuery::parse(&self.query.text) {
            Ok(formula) => formula,
            Err(err) => {
                self.error = Some(format!("{err:#}"));
                self.edit(Focus::Query);
                return None;
            }
        };
        if !self.date.text.is_empty()
            && let Err(err) = validate_date(&self.date.text)
        {
            self.error = Some(format!("Trading cutoff: {err}"));
            self.edit(Focus::Date);
            return None;
        }
        let list = self.scope().map(str::to_owned);
        let ticket = self.pending.insert(Arc::new(()));
        Some(Request {
            formula,
            expression: self.query.text.clone(),
            through: self.date.text.clone(),
            list,
            ticket: Arc::downgrade(ticket),
        })
    }

    fn finish(&mut self, ticket: &Weak<()>, result: Result<Report>) {
        if !self
            .pending
            .as_ref()
            .is_some_and(|current| ticket.ptr_eq(&Arc::downgrade(current)))
        {
            return;
        }
        self.pending = None;
        match result {
            Ok(report) => {
                self.at = 0;
                self.stale = false;
                self.edit(if report.hits.is_empty() {
                    Focus::Query
                } else {
                    Focus::Results
                });
                self.result = Some(report);
            }
            Err(err) => {
                self.edit(Focus::Query);
                self.error = Some(if self.watch && err.to_string() == "unknown watchlist" {
                    if self.list_name == WATCH {
                        "No Default watchlist yet. Press Space on a Desk symbol to add it.".into()
                    } else {
                        "This watchlist no longer exists. Choose another list or All symbols."
                            .into()
                    }
                } else {
                    format!("Cannot run screen: {err:#}")
                })
            }
        }
    }
}

impl Desk {
    pub fn screen_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.loading
            || self.picking
            || self.price_path.is_some()
            || self.controls.palette.is_some()
        {
            return;
        }
        let Some(state) = &mut self.controls.screens else {
            if matches!(command, Command::Open) {
                self.controls.screens = Some(Screens::new());
                cx.notify();
            }
            return;
        };
        if state.picker.is_some() {
            state.picker_action(command);
            cx.notify();
            return;
        }
        match command {
            Command::Close => self.controls.screens = None,
            _ if state.busy() => return,
            Command::Edit(field) => state.edit(field),
            Command::Watch(watch) => {
                if state.watch == watch {
                    return;
                }
                state.scope_changed(watch);
            }
            Command::Lists => self.open_screen_lists(cx),
            Command::Example(expression) => state.example(expression),
            Command::Select(index) => state.select(index),
            Command::Chart => {
                let Some(hit) = state.chosen() else { return };
                let symbol = hit.row.instrument.clone();
                self.controls.screens = None;
                self.controls.reader.open(Section::Overview);
                self.open_symbol(symbol, None, cx);
            }
            Command::Run => {
                if let Some(request) = state.begin() {
                    let demo = self.view.demo;
                    let ticket = request.ticket.clone();
                    let sent = self.dispatch(
                        |tx| Job::Screen(demo, request, tx),
                        move |desk, result| {
                            if let Some(state) = &mut desk.controls.screens {
                                state.finish(&ticket, result);
                            }
                        },
                        cx,
                    );
                    if !sent && let Some(state) = &mut self.controls.screens {
                        state.pending = None;
                        state.edit(Focus::Query);
                        state.error = Some("Workspace worker unavailable. Try again.".into());
                    }
                }
            }
            Command::Open | Command::PickList(_) | Command::ListPage(_) => return,
        }
        cx.notify();
    }

    pub fn screen_key(&mut self, event: &KeyDownEvent, height: f32, cx: &mut Context<Self>) {
        let Some(state) = &mut self.controls.screens else {
            return;
        };
        let key = &event.keystroke;
        let cmd = key.modifiers.control || key.modifiers.platform;
        let k = key.key.as_str();
        if let Some(picker) = &mut state.picker {
            if let Some(command) = picker.key(event, cx) {
                state.picker_action(command);
            }
            cx.notify();
            return;
        }
        let page = page_size(height);
        let command = match (cmd, k) {
            (false, "escape") if event.is_held => return,
            (false, "escape") => Command::Close,
            _ if state.busy() => return,
            (_, "enter") | (true, "space") if event.is_held => return,
            (true, "p") if !event.is_held => Command::Lists,
            (true, "space") => Command::Watch(!state.watch),
            (false, "tab") => {
                state.cycle(key.modifiers.shift);
                cx.notify();
                return;
            }
            (false, "enter") if state.focus == Focus::Results => Command::Chart,
            (_, "enter") => Command::Run,
            (false, "down") => Command::Select(if state.focus == Focus::Results {
                state.at + 1
            } else {
                state.at
            }),
            (false, "up") => Command::Select(state.at.saturating_sub(1)),
            (false, "pageup") => Command::Select(state.at.saturating_sub(page)),
            (false, "pagedown") => Command::Select(state.at + page),
            (false, "home") if state.focus == Focus::Results => Command::Select(0),
            (false, "end") if state.focus == Focus::Results => Command::Select(usize::MAX),
            (true, "f") | (false, "/") if state.focus == Focus::Results => {
                Command::Edit(Focus::Query)
            }
            _ => {
                let (input, limit) = match state.focus {
                    Focus::Query => (&mut state.query, QUERY_LEN),
                    Focus::Date => (&mut state.date, DATE_LEN),
                    Focus::Results => return,
                };
                match (cmd, k) {
                    (true, "a") => {
                        input.select();
                        cx.notify();
                        return;
                    }
                    (true, "v") if !event.is_held => {
                        let text = cx
                            .read_from_clipboard()
                            .and_then(|item| item.text())
                            .unwrap_or_default();
                        input.change(Some(&text), false, limit);
                    }
                    (false, "backspace" | "delete") => input.change(None, k == "delete", limit),
                    (false, "home" | "end" | "left" | "right") => {
                        input.cursor = match k {
                            "home" => 0,
                            "end" => input.text.len(),
                            "left" if input.selected => 0,
                            "right" if input.selected => input.text.len(),
                            "left" => input.cursor.saturating_sub(1),
                            _ => (input.cursor + 1).min(input.text.len()),
                        };
                        input.selected = false;
                        cx.notify();
                        return;
                    }
                    (false, "space") => input.change(Some(" "), false, limit),
                    (false, _) => {
                        let text = key.key_char.as_deref().unwrap_or(k);
                        if text.chars().count() != 1 {
                            return;
                        }
                        input.change(Some(text), false, limit);
                    }
                    _ => return,
                }
                state.invalidate();
                cx.notify();
                return;
            }
        };
        self.screen_command(command, cx)
    }
}

#[cfg(test)]
mod tests;
