//! Private book access and explicit Markdown export. Leaving a pane discards
//! the displayed summary, destination and preview. Neither belongs to presets.
use super::{
    Action, Desk, Job, Presets,
    chart::RANGES,
    evidence::{Observation, Preview, Summary},
};
use anyhow::Result;
use artha_portfolio::Book;
use futures_channel::oneshot;
use gpui::{Context, KeyDownEvent};
use std::{path::PathBuf, sync::Arc};

pub enum Pane {
    Lab(Box<crate::lab::Lab>),
    #[cfg(feature = "upstox")]
    Quotes(crate::quotes::QuoteView),
    Ledger(BookView),
    Report(ReportView),
}

pub struct BookView {
    pub book: Book,
    pub requested: bool,
    pub summary: Option<Summary>,
    pub at: usize,
}

impl BookView {
    fn new(book: Book) -> Self {
        Self {
            book,
            requested: false,
            summary: None,
            at: 0,
        }
    }

    pub fn select(&mut self, index: usize) {
        if let Some(s) = &self.summary {
            self.at = index.min(s.marks.positions.len().saturating_sub(1));
        }
    }
}

#[derive(Default)]
pub struct ReportView {
    pub index: usize,
    pub preview: Option<Arc<Preview>>,
    pub destination: String,
    pub replace: bool,
    pub saved: bool,
}

impl ReportView {
    fn edit(&mut self, input: Option<&str>) -> Option<String> {
        let mut path = if self.replace {
            String::new()
        } else {
            self.destination.clone()
        };
        if let Some(text) = input {
            if text.len() > 1024 - path.len() || text.chars().any(char::is_control) {
                self.destination.clear();
                self.saved = false;
                return Some("Use a single-line UTF-8 path of up to 1,024 bytes.".into());
            }
            path.push_str(text);
        } else {
            path.pop();
        }
        self.destination = path;
        self.replace = false;
        self.saved = false;
        None
    }

    pub fn ready(&self) -> bool {
        self.preview.is_some() && !self.saved && !self.destination.is_empty()
    }
}

impl Desk {
    // All worker requests use a bounded, nonblocking send. Pane requests lock
    // their view; a cancellable screen owns its own completion ticket instead.
    pub(crate) fn dispatch<T: Send + 'static>(
        &self,
        job: impl FnOnce(oneshot::Sender<Result<T>>) -> Job,
        finish: impl FnOnce(&mut Self, Result<T>) + 'static,
        cx: &mut Context<Self>,
    ) -> bool {
        let (tx, rx) = oneshot::channel();
        if self.worker.try_send(job(tx)).is_err() {
            return false;
        }
        cx.spawn(async move |this, cx| {
            let result = rx.await.unwrap_or_else(|_| {
                Err(anyhow::anyhow!("Workspace worker stopped. Restart Artha."))
            });
            let _ = this.update(cx, |this, cx| {
                finish(this, result);
                cx.notify();
            });
        })
        .detach();
        true
    }

    pub(crate) fn request<T: Send + 'static>(
        &mut self,
        job: impl FnOnce(oneshot::Sender<Result<T>>) -> Job,
        apply: impl FnOnce(&mut Pane, T) + 'static,
        cx: &mut Context<Self>,
    ) {
        self.error = None;
        self.loading = self.dispatch(
            job,
            move |this, result| {
                this.loading = false;
                match result {
                    Ok(data) => {
                        if let Some(pane) = this.pane.as_mut() {
                            apply(pane, data);
                        }
                    }
                    Err(e) => this.error = Some(format!("{e:#}")),
                }
            },
            cx,
        );
        if !self.loading {
            self.error = Some("Workspace worker unavailable. Restart Artha.".into());
        }
    }

    pub fn open_book(&mut self, book: Book, cx: &mut Context<Self>) {
        self.presets = Presets::default();
        self.searching = false;
        self.explorer.enter(None, self.view.demo, "", "");
        self.cursor = None;
        self.error = None;
        self.pane = Some(Pane::Ledger(BookView::new(book)));
        if self.view.demo {
            self.read_book(cx);
        }
    }

    pub fn read_book(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Ledger(view)) = &mut self.pane else {
            return;
        };
        view.at = 0;
        view.requested = true;
        view.summary = None;
        let book = view.book;
        let demo = self.view.demo;
        self.request(
            |tx| Job::Summary(demo, book, tx),
            |pane, data| {
                if let Pane::Ledger(view) = pane {
                    view.summary = data
                }
            },
            cx,
        );
    }

    pub fn report_at_cursor(&mut self, cx: &mut Context<Self>) {
        let n = self.data.bars.len();
        if n == 0 {
            return;
        }
        let start = n.saturating_sub(RANGES[self.range] + 1);
        let index = self.cursor.map_or(n - 1, |i| (start + i).min(n - 1));
        self.presets = Presets::default();
        self.searching = false;
        self.report_at(index, cx);
    }

    pub fn report_at(&mut self, index: usize, cx: &mut Context<Self>) {
        let (Some(bar), Some(study)) = (self.data.bars.get(index), self.data.indicators.get(index))
        else {
            return;
        };
        let input = Box::new(Observation {
            bar: bar.clone(),
            study: study.clone(),
        });
        // Do not retain the former date's filename, even across a failed read.
        self.pane = Some(Pane::Report(ReportView {
            index,
            ..Default::default()
        }));
        let demo = self.view.demo;
        self.request(
            |tx| Job::Preview(demo, input, tx),
            |pane, preview| {
                if let Pane::Report(view) = pane {
                    view.preview = Some(preview)
                }
            },
            cx,
        );
    }

    pub fn pick_report(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Report(view)) = &self.pane else {
            return;
        };
        if view.preview.is_none() {
            return;
        }
        let bar = &self.data.bars[view.index];
        let name = format!("artha-{}-{}.md", bar.instrument.replace(':', "-"), bar.date);
        let Ok(start) = std::env::current_dir() else {
            self.error = Some("Enter the full path to a new .md file.".into());
            return;
        };
        self.picking = true;
        self.error = None;
        let pick = cx.prompt_for_new_path(&start, Some(&name));
        cx.spawn(async move |this, cx| {
            let paths = pick.await;
            let _ = this.update(cx, |this, cx| {
                this.picking = false;
                if let Some(Pane::Report(view)) = this.pane.as_mut() {
                    match paths {
                        Ok(Ok(Some(path))) => {
                            if let Some(text) = path
                                .to_str()
                                .filter(|s| s.len() <= 1024 && !s.chars().any(char::is_control))
                            {
                                view.destination = text.into();
                                view.replace = true;
                                view.saved = false;
                            } else {
                                view.destination.clear();
                                view.saved = false;
                                this.error = Some("Choose a shorter UTF-8 path.".into());
                            }
                        }
                        Ok(Ok(None)) => (),
                        _ => {
                            this.error = Some(
                                "Picker unavailable. Type or paste an absolute .md path.".into(),
                            )
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn export_report(&mut self, cx: &mut Context<Self>) {
        let Some(Pane::Report(view)) = &self.pane else {
            return;
        };
        if !view.ready() {
            return;
        }
        let Some(preview) = view.preview.clone() else {
            return;
        };
        let path = PathBuf::from(&view.destination);
        self.request(
            |tx| Job::Export(preview, path, tx),
            |pane, ()| {
                if let Pane::Report(view) = pane {
                    view.saved = true
                }
            },
            cx,
        );
    }

    pub fn pane_key(&mut self, e: &KeyDownEvent, page: usize, cx: &mut Context<Self>) {
        if self.loading || self.picking {
            return;
        }
        let key = &e.keystroke;
        let cmd = key.modifiers.control || key.modifiers.platform;
        let k = key.key.as_str();
        if !cmd
            && k == "escape"
            && let Some(Pane::Lab(view)) = &mut self.pane
            && (view.path.take().is_some() || view.editing.take().is_some())
        {
            self.error = None;
            cx.notify();
            return;
        }
        if !cmd && k == "escape" {
            if self.error.take().is_some() {
                cx.notify();
            } else if matches!(&self.pane, Some(Pane::Lab(lab)) if lab.form.spot.is_some()) {
                self.pane = None;
                cx.notify();
            } else {
                self.action(Action::Panel(None), cx);
            }
            return;
        }
        match &mut self.pane {
            #[cfg(feature = "upstox")]
            Some(Pane::Quotes(_)) => self.quote_key(e, cx),
            Some(Pane::Lab(_)) => self.lab_key(e, cx),
            Some(Pane::Ledger(view)) => match (cmd, k) {
                (false, "enter") => self.action(Action::ReadBook, cx),
                (false, "tab") => {
                    let other = if view.book == Book::Portfolio {
                        Book::Paper
                    } else {
                        Book::Portfolio
                    };
                    self.action(Action::Book(other), cx);
                }
                (false, "up") => view.select(view.at.saturating_sub(1)),
                (false, "down") => view.select(view.at + 1),
                (false, "pageup") => view.select(view.at.saturating_sub(page)),
                (false, "pagedown") => view.select(view.at + page),
                _ => return,
            },
            Some(Pane::Report(view)) => {
                let index = view.index;
                match (cmd, k) {
                    (false, "left") if index > 0 => self.report_at(index - 1, cx),
                    (false, "right") => self.report_at(index + 1, cx),
                    (true, "enter") => self.export_report(cx),
                    (true, "a") => view.replace = true,
                    (true, "v") => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            self.error = view.edit(Some(&text));
                        }
                    }
                    (false, "backspace" | "delete") => {
                        self.error = view.edit(None);
                    }
                    (false, k) => {
                        let ch = if k == "space" {
                            " "
                        } else {
                            key.key_char.as_deref().unwrap_or(k)
                        };
                        if ch.chars().count() == 1 {
                            self.error = view.edit(Some(ch));
                        }
                    }
                    _ => return,
                }
            }
            None => (),
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_books_require_fresh_access_and_bad_pastes_clear_the_old_target() {
        for book in [Book::Portfolio, Book::Paper] {
            let view = BookView::new(book);
            assert!(!view.requested);
            assert!(view.summary.is_none());
        }
        let mut view = ReportView::default();
        assert!(view.edit(Some("first.md")).is_none());
        view.replace = true;
        assert!(view.edit(Some("second.md")).is_none());
        assert_eq!(view.destination, "second.md");
        assert!(view.edit(Some("invalid\nfile.md")).is_some());
        assert!(view.destination.is_empty());
        assert!(!view.ready());
    }
}
