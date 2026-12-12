//! Artha • local-only market research. No credentials or order pathways.
mod chart;
mod store;
mod ui;

use futures_channel::oneshot;
use gpui::{
    App, Application, Bounds, Context, ExternalPaths, FocusHandle, KeyDownEvent, MouseMoveEvent,
    PathPromptOptions, TitlebarOptions, Window, WindowBounds, WindowOptions, prelude::*, px, size,
};
use std::{path::PathBuf, sync::mpsc::SyncSender};
use store::{Edit, Job, PAGE, Snapshot, View};

struct Desk {
    focus: FocusHandle,
    worker: SyncSender<Job>,
    data: Snapshot,
    view: View,
    loading: bool,
    queued: bool,
    picking: bool,
    searching: bool,
    error: Option<String>,
    range: usize,
    candles: bool,
    cursor: Option<usize>,
    hit: chart::Hit,
}

#[derive(Clone, Copy)]
enum Action {
    Open,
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
            loading: false,
            queued: false,
            picking: false,
            searching: false,
            error: None,
            range: 2,
            candles: true,
            cursor: None,
            hit: Default::default(),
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
        let (tx, rx) = oneshot::channel();
        if self.worker.try_send((self.view.clone(), edit, tx)).is_err() {
            self.error = Some("Database worker unavailable. Restart Artha.".into());
            return;
        }
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                if std::mem::take(&mut this.queued) {
                    this.load(Edit::Browse, cx);
                    return;
                }
                match result {
                    Ok(Ok(data)) => {
                        this.data = data;
                        this.view.index = this.data.at;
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

    fn import(&mut self, path: PathBuf, cx: &mut Context<Self>) {
        if self.loading || self.view.demo {
            return;
        }
        self.searching = false;
        self.view = View::default();
        self.data = Snapshot::default();
        self.load(Edit::Import(path), cx);
    }

    fn dropped(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        if self.loading || self.picking {
            return;
        }
        if self.view.demo {
            self.error = Some("Switch to local data to import a CSV.".into());
        } else if let [path] = paths.paths() {
            self.import(path.clone(), cx);
        } else {
            self.error = Some("Drop one CSV file at a time.".into());
        }
        cx.notify();
    }

    fn action(&mut self, a: Action, cx: &mut Context<Self>) {
        if self.picking {
            return;
        }
        match a {
            Action::Open if !self.view.demo && !self.loading => {
                self.picking = true;
                let pick = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import price CSV".into()),
                });
                cx.spawn(async move |this, cx| {
                    let paths = pick.await;
                    let _ = this.update(cx, |this, cx| {
                        this.picking = false;
                        match paths {
                            Ok(Ok(Some(paths))) => {
                                if let Some(path) = paths.into_iter().next() {
                                    this.import(path, cx);
                                }
                            }
                            Ok(Ok(None)) => (),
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
            Action::Refresh => self.load(Edit::Browse, cx),
            _ => return,
        }
        cx.notify();
    }

    fn inspect(&mut self, e: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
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
        let n = self.data.bars.len().min(chart::RANGES[self.range] + 1);
        let i = self.view.index;
        let action = match (cmd, key.key.as_str()) {
            (true, "w") => {
                window.remove_window();
                return;
            }
            (true, "o") => Action::Open,
            (true, "k" | "f") => Action::Search,
            (true, "r") => Action::Refresh,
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
