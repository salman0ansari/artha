//! Chart-only presets. A save is always explicit and never replaces a label.
use super::{Action, Desk, Edit, Job, PAGE, View};
use anyhow::{Context as _, Result};
use artha_views::{ChartStyle, RANGES, SavedView};
use futures_channel::oneshot;
use gpui::{Context, KeyDownEvent};

#[derive(Default)]
pub struct Presets {
    pub open: bool,
    pub editing: bool,
    pub name: String,
    pub rows: Vec<SavedView>,
    pub at: usize,
    pub saved: bool,
}

impl Presets {
    pub fn select(&mut self, at: usize) {
        self.editing = false;
        self.at = at.min(self.rows.len().saturating_sub(1));
    }

    fn append(&mut self, text: &str) {
        if text.len() <= 256
            && self.name.chars().count() + text.chars().count() <= 64
            && !text.chars().any(char::is_control)
        {
            self.name.push_str(text);
        }
    }
}

impl Desk {
    fn current_preset(&self) -> Result<SavedView> {
        let symbol = &self
            .data
            .bars
            .last()
            .context("Choose a chart with prices first.")?
            .instrument;
        SavedView::new(
            &self.presets.name,
            symbol,
            RANGES[self.range],
            if self.candles {
                ChartStyle::Candles
            } else {
                ChartStyle::Line
            },
        )
    }

    pub fn presets(&mut self, save: bool, cx: &mut Context<Self>) {
        self.searching = false;
        self.error = None;
        if !self.presets.open {
            self.presets = Presets {
                open: true,
                editing: true,
                ..Default::default()
            };
        }
        self.presets.saved = false;
        let request = if save {
            match self.current_preset() {
                Ok(view) => Some(view),
                Err(error) => {
                    self.error = Some(error.to_string());
                    return;
                }
            }
        } else {
            None
        };
        let (tx, rx) = oneshot::channel();
        if self
            .worker
            .try_send(Job::Presets(self.view.demo, request, tx))
            .is_err()
        {
            self.error = Some("Saved views unavailable. Restart Artha.".into());
            return;
        }
        self.loading = true;
        cx.spawn(async move |this, cx| {
            let result = rx.await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                let menu = &mut this.presets;
                match result {
                    Ok(Ok(rows)) => {
                        menu.rows = rows;
                        menu.at = 0;
                        if save {
                            menu.saved = true;
                            menu.editing = false;
                            menu.at = menu
                                .rows
                                .iter()
                                .position(|r| r.name == menu.name)
                                .unwrap_or(0);
                            menu.name.clear();
                        }
                    }
                    Ok(Err(err)) => this.error = Some(format!("{err:#}")),
                    Err(_) => this.error = Some("Saved views unavailable. Restart Artha.".into()),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn restore_preset(&mut self, target: SavedView) {
        // The worker resolves an exact symbol and validates the stored settings
        // before this point. Never change the chart if restoration failed.
        self.range = RANGES
            .iter()
            .position(|n| *n == target.sessions)
            .expect("validated range");
        self.candles = target.style == ChartStyle::Candles;
        self.view = View {
            demo: self.view.demo,
            company: self.view.company.clone(),
            ..Default::default()
        };
        self.presets = Presets::default();
    }

    pub fn preset_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) {
        if self.loading || self.picking {
            return;
        }
        let key = &event.keystroke;
        let cmd = key.modifiers.platform || key.modifiers.control;
        let menu = &mut self.presets;
        let at = menu.at;
        match (cmd, key.key.as_str()) {
            (false, "escape") => {
                self.presets = Presets::default();
                self.error = None;
            }
            (false, "tab") => menu.editing = !menu.editing,
            (false, "up") => menu.select(at.saturating_sub(1)),
            (false, "down") => menu.select(at + 1),
            (false, "pageup") => menu.select(at.saturating_sub(PAGE)),
            (false, "pagedown") => menu.select(at + PAGE),
            (false, "enter") if menu.editing => self.action(Action::SaveChart, cx),
            (false, "enter") => self.action(Action::Recall(at), cx),
            (false, "backspace") if menu.editing => {
                menu.name.pop();
                self.error = None;
            }
            (true, "v") if menu.editing => {
                if let Some(text) = cx.read_from_clipboard().and_then(|i| i.text()) {
                    menu.append(&text);
                    self.error = None;
                }
            }
            (false, k) if menu.editing => {
                let ch = if k == "space" {
                    " "
                } else {
                    key.key_char.as_deref().unwrap_or(k)
                };
                if ch.chars().count() == 1 {
                    menu.append(ch);
                    self.error = None;
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn recall(&mut self, index: usize, cx: &mut Context<Self>) {
        if let Some(view) = self.presets.rows.get(index).cloned() {
            self.load(Edit::Recall(view), cx);
        }
    }
}
