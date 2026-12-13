//! Artha • local-first research. Optional, explicit Upstox snapshots; no orders.
mod chart;
mod desk;
mod evidence;
mod lab;
mod presets;
mod price_import;
#[cfg(feature = "upstox")]
mod quotes;
mod research;
mod store;
mod ui;
mod workspace;

use artha_portfolio::Book;
use workspace::Pane;

use futures_channel::oneshot;
use gpui::{
    App, Application, Bounds, Context, ExternalPaths, FocusHandle, KeyDownEvent, MouseMoveEvent,
    PathPromptOptions, TitlebarOptions, Window, WindowBounds, WindowOptions, prelude::*, px, size,
};
use presets::Presets;
use research::{Explorer, Field, Panel, Query};
use std::{path::PathBuf, sync::mpsc::SyncSender};
use store::{Edit, Job, PAGE, Snapshot, View};

struct Desk {
    focus: FocusHandle,
    worker: SyncSender<Job>,
    data: Snapshot,
    view: View,
    explorer: Explorer,
    pane: Option<Pane>,
    #[cfg(feature = "upstox")]
    quote_gate: quotes::QuoteGate,
    presets: Presets,
    loading: bool,
    queued: bool,
    picking: bool,
    price_path: Option<price_import::Prompt>,
    searching: bool,
    error: Option<String>,
    range: usize,
    candles: bool,
    cursor: Option<usize>,
    hit: chart::Hit,
    controls: desk::Controls,
}

#[derive(Clone, Copy)]
enum Action {
    Lab(lab::Command),
    Crypto(desk::crypto::Command),
    Board(desk::board::Command),
    Screens(desk::screens::Command),
    Company(desk::company::Command),
    #[cfg(feature = "upstox")]
    Quotes,
    #[cfg(feature = "upstox")]
    QuoteKeys,
    Book(Book),
    ReadBook,
    Report,
    ReportAt(usize),
    Filename,
    Export,
    Presets,
    NameChart,
    SaveChart,
    PresetAt(usize),
    Recall(usize),
    Panel(Option<Panel>),
    Focus(Field),
    Members(bool),
    Inspect(usize),
    Forget,
    Open,
    PricePath(price_import::Command),
    Switch,
    Refresh,
    Search,
    Clear,
    Watch(bool),
    Toggle,
    Select(usize),
    Range(usize),
    Candles(bool),
}

impl Desk {
    fn new(
        worker: SyncSender<Job>,
        demo: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(window);
        let mut desk = Self {
            focus,
            worker,
            data: Snapshot::default(),
            view: View {
                demo,
                ..Default::default()
            },
            explorer: Explorer::default(),
            pane: None,
            #[cfg(feature = "upstox")]
            quote_gate: Default::default(),
            presets: Presets::default(),
            loading: false,
            queued: false,
            picking: false,
            price_path: None,
            searching: false,
            error: None,
            range: 2,
            candles: true,
            cursor: None,
            hit: Default::default(),
            controls: Default::default(),
        };
        desk.load(Edit::Browse, cx);
        desk
    }

    fn load(&mut self, edit: Edit, cx: &mut Context<Self>) {
        self.cursor = None;
        self.error = None;
        cx.notify();
        if self.loading {
            // Keep only the newest keyboard/filter target, never queue writes.
            debug_assert!(matches!(edit, Edit::Browse));
            self.queued = true;
            return;
        }
        self.view.links = std::sync::Arc::new(self.explorer.links.clone());
        self.submit_chart(edit, None, cx);
    }

    fn submit_chart(&mut self, edit: Edit, pending: Option<View>, cx: &mut Context<Self>) {
        let (tx, rx) = oneshot::channel();
        let view = pending.as_ref().unwrap_or(&self.view).clone();
        if self.worker.try_send(Job::Chart(view, edit, tx)).is_err() {
            self.price_path = None;
            self.error = Some("Database worker unavailable. Restart Artha.".into());
            return;
        }
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.price_path = None;
                if std::mem::take(&mut this.queued) {
                    this.load(Edit::Browse, cx);
                    return;
                }
                match result {
                    Ok(Ok(mut data)) => {
                        if let Some(view) = pending {
                            this.cursor = None;
                            this.searching = false;
                            this.presets = Presets::default();
                            this.view = view;
                        }
                        if let Some(target) = data.recalled.take() {
                            this.restore_preset(target);
                        }
                        this.data = data;
                        this.view.index = this.data.at;
                        this.company_loaded();
                        if let Some(index) = this.data.inspect.take() {
                            this.show_session(index);
                        }
                    }
                    Ok(Err(err)) => {
                        this.error = Some(format!("{err:#}"));
                    }
                    Err(_) => this.error = Some("Database worker stopped. Restart Artha.".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn research(&mut self, cx: &mut Context<Self>) {
        let Some(panel) = self.explorer.panel else {
            return;
        };
        self.explorer.field = None;
        self.explorer.clear();
        self.error = None;
        let query = Query {
            panel,
            demo: self.view.demo,
            form: self.explorer.form().clone(),
        };
        let (tx, rx) = oneshot::channel();
        if self.worker.try_send(Job::Research(query, tx)).is_err() {
            self.error = Some("Research worker unavailable. Restart Artha.".into());
            return;
        }
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Ok(Ok(sheet)) => {
                        this.explorer.link_result(true);
                        this.explorer.sheet = Some(sheet);
                        if this.explorer.panel == Some(Panel::Crypto) {
                            this.crypto_loaded();
                        }
                    }
                    Ok(Err(err)) => this.error = Some(format!("{err:#}")),
                    Err(_) => this.error = Some("Research worker stopped. Restart Artha.".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn file_chosen(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.loading || self.view.demo {
            return;
        }
        if self.explorer.panel.is_some() {
            self.error = None;
            self.explorer.choose(Some(path));
            if self.explorer.ready(false) {
                self.research(cx);
            }
            return;
        }
        if self.controls.reader.section != desk::company::Section::Overview {
            self.company_file(Some(path), cx);
            return;
        }
        self.searching = false;
        self.presets = Presets::default();
        let company = self.view.company.clone();
        self.view = View {
            company,
            ..Default::default()
        };
        self.data = Snapshot::default();
        self.load(Edit::Import(path), cx);
    }

    fn dropped(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        if self.loading
            || self.picking
            || self.controls.palette.is_some()
            || self.controls.screens.is_some()
            || self.price_path.is_some()
        {
            return;
        }
        if matches!(self.pane, Some(Pane::Lab(_))) {
            if self.view.demo {
                self.error = Some("Switch to local data to load your own recipe bundle.".into());
            } else if let [path] = paths.paths() {
                self.read_recipes(lab::Source::Local(path.clone()), cx);
            } else {
                self.error = Some("Drop one JSON file at a time.".into());
            }
            cx.notify();
            return;
        }
        if self.pane.is_some() {
            return;
        }
        if self.view.demo {
            self.error = Some("Switch to local data to use a CSV.".into());
        } else if let [path] = paths.paths() {
            self.file_chosen(path.clone(), cx);
        } else {
            self.error = Some("Drop one CSV file at a time.".into());
        }
        cx.notify();
    }

    fn action(&mut self, a: Action, cx: &mut Context<Self>) {
        if self.price_path.is_some() {
            if let Action::PricePath(command) = a {
                self.price_command(command, cx);
            }
            return;
        }
        if let Action::Screens(command) = a {
            self.screen_command(command, cx);
            return;
        }
        if self.controls.screens.is_some()
            || self.picking
            || (self.loading
                && (self.explorer.panel.is_some() || self.presets.open || self.pane.is_some()))
        {
            return;
        }
        match a {
            Action::Lab(command) => self.lab_command(command, cx),
            Action::Crypto(command) => self.crypto_command(command, cx),
            Action::Board(command) => self.board_command(command, cx),
            Action::Company(command) => self.company_command(command, cx),
            #[cfg(feature = "upstox")]
            Action::Quotes if !self.loading && !self.view.demo => self.open_quotes(),
            #[cfg(feature = "upstox")]
            Action::QuoteKeys => {
                if let Some(Pane::Quotes(view)) = &mut self.pane {
                    view.replace = true;
                }
            }
            #[cfg(feature = "upstox")]
            Action::Clear if matches!(self.pane, Some(Pane::Quotes(_))) => {
                self.pane = Some(Pane::Quotes(Default::default()));
            }
            #[cfg(feature = "upstox")]
            Action::Switch if self.quote_gate.busy() => return,
            Action::Book(book) if !self.loading => self.open_book(book, cx),
            Action::ReadBook => self.read_book(cx),
            Action::Report
                if self.pane.is_none() && self.explorer.panel.is_none() && !self.loading =>
            {
                self.report_at_cursor(cx)
            }
            Action::ReportAt(index) if matches!(self.pane, Some(Pane::Report(_))) => {
                self.report_at(index, cx)
            }
            Action::Filename => {
                if let Some(Pane::Report(view)) = &mut self.pane {
                    view.replace = true;
                }
            }
            Action::Export => self.export_report(cx),
            Action::Open if matches!(self.pane, Some(Pane::Lab(_))) => self.open_recipes(cx),
            Action::Open if self.pane.is_some() => self.pick_report(cx),
            Action::Inspect(at) if self.pane.is_some() => {
                if let Some(Pane::Ledger(view)) = &mut self.pane {
                    view.select(at)
                }
            }
            Action::Refresh if self.pane.is_some() => match &self.pane {
                #[cfg(feature = "upstox")]
                Some(Pane::Quotes(_)) => self.fetch_quotes(cx),
                Some(Pane::Lab(_)) => self.run_lab(cx),
                Some(Pane::Ledger(v)) if v.requested => self.read_book(cx),
                Some(Pane::Report(v)) => self.report_at(v.index, cx),
                _ => return,
            },
            Action::Presets if self.pane.is_some() => return,
            Action::Presets if !self.loading && self.explorer.panel.is_none() => {
                self.presets(false, cx)
            }
            Action::Refresh if self.presets.open => self.presets(false, cx),
            Action::NameChart => {
                self.presets.editing = true;
                self.presets.saved = false;
            }
            Action::SaveChart if self.presets.open => self.presets(true, cx),
            Action::PresetAt(at) => self.presets.select(at),
            Action::Recall(at) => self.recall(at, cx),
            Action::Panel(panel) if !self.loading => {
                self.controls.expanded = false;
                self.controls.reader.open(desk::company::Section::Overview);
                self.pane = None;
                self.presets = Presets::default();
                self.searching = false;
                self.error = None;
                self.cursor = None;
                let symbol = self.data.selected().map_or("", |r| &r.symbol);
                let date = self.data.bars.last().map_or("", |r| &r.date);
                self.explorer.enter(panel, self.view.demo, symbol, date);
                if self.explorer.ready(self.view.demo) {
                    self.research(cx);
                } else if panel.is_none() && *self.view.links != self.explorer.links {
                    self.load(Edit::Browse, cx);
                }
            }
            Action::Focus(field) => self.explorer.focus(field),
            Action::Members(members) => {
                self.explorer.members = members;
                self.explorer.select(0);
            }
            Action::Inspect(at) => self.explorer.select(at),
            Action::Forget if self.explorer.panel.is_some() && !self.view.demo => {
                self.explorer.choose(None);
                self.error = None;
            }
            Action::Refresh if self.explorer.panel.is_some() => self.research(cx),
            Action::Open if !self.view.demo && !self.loading => {
                let prices = self.accepts_prices();
                self.picking = true;
                let pick = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some(
                        self.explorer
                            .panel
                            .map_or(self.controls.reader.section.prompt(), Panel::prompt)
                            .into(),
                    ),
                });
                cx.spawn(async move |this, cx| {
                    let paths = pick.await;
                    let _ = this.update(cx, |this, cx| {
                        this.picking = false;
                        match paths {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    this.file_chosen(path, cx);
                                }
                            }
                            Ok(Ok(None)) => (),
                            _ if prices && this.accepts_prices() && !this.loading => {
                                this.price_path = Some(Default::default());
                            }
                            _ => {
                                this.error = Some(
                                    "Picker unavailable. Drop a CSV onto the workspace.".into(),
                                )
                            }
                        }
                        cx.notify();
                    });
                })
                .detach();
            }
            Action::Switch if !self.loading => {
                self.pane = None;
                self.presets = Presets::default();
                self.explorer = Explorer::default();
                self.controls = Default::default();
                self.view = View {
                    demo: !self.view.demo,
                    ..Default::default()
                };
                self.data = Snapshot::default();
                self.searching = false;
                self.load(Edit::Browse, cx);
            }
            Action::Toggle if !self.loading => {
                if let Some(row) = self.data.selected() {
                    self.load(Edit::Toggle(row.symbol.clone(), !row.watched), cx);
                }
            }
            Action::Range(i) => {
                self.cursor = None;
                self.range = i;
            }
            Action::Candles(c) => self.candles = c,
            Action::Search => self.searching = true,
            Action::Clear => {
                self.searching = false;
                self.view.query.clear();
                self.view.index = 0;
                self.load(Edit::Browse, cx);
            }
            Action::Watch(watched) => {
                self.presets = Presets::default();
                self.view.watched = watched;
                self.view.index = 0;
                self.view.query.clear();
                self.searching = false;
                self.load(Edit::Browse, cx);
            }
            Action::Select(index) => {
                self.view.index = index;
                self.load(Edit::Browse, cx);
            }
            Action::Refresh => self.reload_desk(cx),
            _ => return,
        }
        cx.notify();
    }

    fn inspect(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.price_path.is_some() || self.controls.screens.is_some() {
            return;
        }
        let (origin, w) = self.hit.get();
        if w <= 0. {
            return;
        }
        let n = self.data.bars.len().min(chart::RANGES[self.range] + 1);
        if n == 0 {
            return;
        }
        let i = (((f32::from(e.position.x) - origin) / w * n as f32) as usize).min(n - 1);
        if self.cursor != Some(i) {
            self.cursor = Some(i);
            cx.notify();
        }
    }

    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let cmd = key.modifiers.platform || key.modifiers.control;
        if self.price_path.is_some() && !(cmd && key.key == "w") {
            self.price_key(event, cx);
            return;
        }
        if self.controls.screens.is_some() && !(cmd && key.key == "w") {
            self.screen_key(event, window.viewport_size().height.into(), cx);
            return;
        }
        if self.desk_key(event, cx) {
            return;
        }
        let shortcut = match (cmd, key.key.as_str()) {
            (true, "w") => {
                window.remove_window();
                return;
            }
            (true, "j") if !event.is_held => Some(Action::Screens(desk::screens::Command::Open)),
            (true, "s") => Some(Action::Presets),
            (true, "e") => Some(Action::Report),
            (true, "o") => Some(Action::Open),
            (true, "r") => Some(Action::Refresh),
            (true, "l") => Some(Action::Lab(lab::Command::Open)),
            (true, "t") => Some(Action::Lab(lab::Command::Forward)),
            (true, "b") => Some(Action::Lab(lab::Command::Basket(
                lab::basket::Command::Open,
            ))),
            (true, "0") => Some(Action::Panel(Some(Panel::Crypto))),
            (true, "1") => Some(Action::Panel(None)),
            (true, "2") => Some(Action::Panel(Some(Panel::Movers))),
            (true, "3") => Some(Action::Panel(Some(Panel::Macro))),
            (true, "4") => Some(Action::Panel(Some(Panel::Filings))),
            (true, "5") => Some(Action::Panel(Some(Panel::Calendar))),
            (true, "6") => Some(Action::Panel(Some(Panel::Options))),
            (true, "7") => Some(Action::Book(Book::Portfolio)),
            (true, "8") => Some(Action::Book(Book::Paper)),
            #[cfg(feature = "upstox")]
            (true, "9") => Some(Action::Quotes),
            _ => None,
        };
        #[cfg(feature = "upstox")]
        if event.is_held
            && matches!(self.pane, Some(Pane::Quotes(_)))
            && matches!(shortcut, Some(Action::Refresh))
        {
            return;
        }
        if let Some(action) = shortcut {
            self.action(action, cx);
            return;
        }
        if self.pane.is_some() {
            self.pane_key(
                event,
                research::page_size(window.viewport_size().height.into()),
                cx,
            );
            return;
        }
        // Dismiss a Desk error before changing the active filter, saved
        // chart editor or pinned session. Other panels keep their own keys.
        if !cmd && key.key == "escape" && self.error.is_some() && self.accepts_prices() {
            self.error = None;
            cx.notify();
            return;
        }
        if self.presets.open {
            self.preset_key(event, cx);
            return;
        }
        if self.explorer.panel.is_some() {
            if self.loading || self.picking {
                return;
            }
            let at = self.explorer.at;
            let page = research::page_size(window.viewport_size().height.into());
            let editing = self.explorer.field.is_some();
            if self.explorer.panel == Some(Panel::Crypto) && self.crypto_key(event, cx) {
                return;
            }
            if !cmd && !editing && self.board_key(key.key.as_str(), cx) {
                return;
            }
            match (cmd, key.key.as_str()) {
                (false, "escape") if editing => self.explorer.field = None,
                (false, "escape") if self.error.is_some() => self.error = None,
                (false, "escape") => self.action(Action::Panel(None), cx),
                (false, "tab") => self.explorer.cycle(key.modifiers.shift),
                (false, "enter") => self.action(Action::Refresh, cx),
                (false, "up") => self.explorer.select(at.saturating_sub(1)),
                (false, "down") => self.explorer.select(at + 1),
                (false, "pageup") => self.explorer.select(at.saturating_sub(page)),
                (false, "pagedown") => self.explorer.select(at + page),
                (true, "a") if editing => self.explorer.replace = true,
                (true, "v") if editing => {
                    if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                        self.explorer.type_text(Some(text.trim()));
                        self.error = None;
                    }
                }
                (false, "backspace" | "delete") if editing => {
                    self.explorer.type_text(None);
                    self.error = None;
                }
                (false, k) if editing => {
                    let ch = key.key_char.as_deref().unwrap_or(k);
                    if ch.len() == 1 {
                        self.explorer.type_text(Some(ch));
                        self.error = None;
                    }
                }
                _ => return,
            }
            cx.notify();
            return;
        }
        let n = self.data.bars.len().min(chart::RANGES[self.range] + 1);
        let i = self.view.index;
        let action = match (cmd, key.key.as_str()) {
            (true, "k" | "f") => Action::Search,
            (false, "escape") if self.searching || !self.view.query.is_empty() => Action::Clear,
            (false, "escape") => {
                self.cursor = None;
                self.error = None;
                cx.notify();
                return;
            }
            (false, "enter") => {
                self.searching = false;
                cx.notify();
                return;
            }
            (false, "up") => Action::Select(i.saturating_sub(1)),
            (false, "down") => Action::Select(i + 1),
            (false, "pageup") => Action::Select(i.saturating_sub(PAGE)),
            (false, "pagedown") => Action::Select(i + PAGE),
            (false, "tab") => Action::Watch(!self.view.watched),
            (false, k) if self.searching => {
                let key_char = key.key_char.as_deref().unwrap_or(k);
                if k == "backspace" {
                    self.view.query.pop();
                } else if key_char.len() == 1
                    && self.view.query.len() < 28
                    && key_char
                        .bytes()
                        .all(|b| b.is_ascii_alphanumeric() || b":&_.-".contains(&b))
                {
                    self.view.query.push_str(&key_char.to_ascii_uppercase());
                } else {
                    return;
                }
                self.view.index = 0;
                self.load(Edit::Browse, cx);
                return;
            }
            (false, "left" | "right") if n > 0 => {
                let id = self.cursor.unwrap_or(n - 1);
                self.cursor = Some(if key.key == "left" {
                    id.saturating_sub(1)
                } else {
                    (id + 1).min(n - 1)
                });
                cx.notify();
                return;
            }
            (false, "/" | "slash") => Action::Search,
            (false, "space") => Action::Toggle,
            (false, "c") => Action::Candles(!self.candles),
            (false, "1" | "2" | "3" | "4") => {
                Action::Range((key.key.as_bytes()[0] - b'1') as usize)
            }
            _ => return,
        };
        self.action(action, cx);
    }
}

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let (mut path, mut demo) = (None, false);
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--demo") => demo = true,
            Some("--db") => {
                path = Some(PathBuf::from(
                    args.next()
                        .ok_or_else(|| anyhow::anyhow!("expected --db PATH"))?,
                ))
            }
            Some("-h" | "--help") => {
                println!(
                    "artha-desktop [--db PATH] [--demo]\n--demo starts an isolated synthetic workspace. Local data uses ARTHA_DB or the OS data directory."
                );
                #[cfg(feature = "upstox")]
                println!(
                    "Quotes (Ctrl/Cmd+9) in local mode only. Fetch explicitly sends the entered keys to Upstox. No automatic refresh."
                );
                return Ok(());
            }
            _ => anyhow::bail!("usage: artha-desktop [--db PATH] [--demo]"),
        }
    }
    let worker = store::spawn(path)?;
    Application::new().run(move |cx: &mut App| {
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        let bounds = Bounds::centered(None, size(px(1180.), px(754.)), cx);
        cx.open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Artha".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                window_min_size: Some(size(px(920.), px(620.))),
                app_id: Some("dev.artha.desktop".into()),
                ..Default::default()
            },
            |window, cx| cx.new(|cx| Desk::new(worker, demo, window, cx)),
        )
        .expect("cannot open Artha window");
        cx.activate(true);
    });
    Ok(())
}
