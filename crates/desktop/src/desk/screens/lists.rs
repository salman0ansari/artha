//! A read-only, transient choice. Only a confirmed selection changes the
//! draft; neither opening nor dismissing the menu starts a screen.
use super::{Arc, Command, Context, Desk, Job, KeyDownEvent, Result, Screens, Weak};

pub const LIST_PAGE: usize = 7;

#[derive(Default)]
pub struct ListPicker {
    ticket: Option<Arc<()>>,
    names: Vec<String>,
    matches: Vec<usize>,
    pub at: usize,
    pub filter: String,
    error: Option<String>,
    rejected: bool,
}

impl ListPicker {
    pub fn match_count(&self) -> usize {
        self.matches.len()
    }

    pub fn name(&self, index: usize) -> Option<&str> {
        self.names
            .get(*self.matches.get(index)?)
            .map(String::as_str)
    }

    pub fn message(&self) -> Option<&str> {
        if self.ticket.is_some() {
            Some("Reading watchlists…")
        } else if let Some(err) = &self.error {
            Some(err)
        } else if self.rejected {
            Some("Use a single line of up to 64 bytes. Backspace clears the filter.")
        } else if self.names.is_empty() {
            Some("No watchlists here yet. Press Space on a Desk symbol to create Default.")
        } else if self.matches.is_empty() {
            Some("No matching watchlists. Backspace to edit, or Esc to cancel.")
        } else {
            None
        }
    }

    fn refilter(&mut self) {
        let query = self.filter.to_lowercase();
        self.at = 0;
        self.matches.clear();
        self.matches
            .extend(self.names.iter().enumerate().filter_map(|(i, name)| {
                (query.is_empty() || name.to_lowercase().contains(&query)).then_some(i)
            }));
    }

    pub(super) fn input(&mut self, text: &str) {
        if self.error.is_some() {
            return;
        }
        // A new attempt replaces, rather than extending, a rejected paste.
        if self.rejected {
            self.filter.clear();
        }
        if text.is_empty()
            || text.chars().any(char::is_control)
            || text.len() > 64 - self.filter.len()
        {
            self.rejected = true;
            return;
        }
        self.rejected = false;
        self.filter.push_str(text);
        self.refilter();
    }

    pub(super) fn key(&mut self, event: &KeyDownEvent, cx: &Context<Desk>) -> Option<Command> {
        let key = &event.keystroke;
        let cmd = key.modifiers.control || key.modifiers.platform;
        let k = key.key.as_str();
        match (cmd, k) {
            (false, "escape") | (true, "p") if !event.is_held => Some(Command::Close),
            _ if self.error.is_some() => None,
            (false, "enter") if !event.is_held => Some(Command::PickList(self.at)),
            (false, "up") => Some(Command::ListPage(self.at.saturating_sub(1))),
            (false, "down") => Some(Command::ListPage(self.at + 1)),
            (false, "pageup") => Some(Command::ListPage(self.at.saturating_sub(LIST_PAGE))),
            (false, "pagedown") => Some(Command::ListPage(self.at + LIST_PAGE)),
            (false, "home") => Some(Command::ListPage(0)),
            (false, "end") => Some(Command::ListPage(usize::MAX)),
            (false, "backspace") | (true, "u") => {
                if cmd || self.rejected {
                    self.filter.clear();
                    self.rejected = false;
                } else {
                    self.filter.pop();
                }
                self.refilter();
                None
            }
            (true, "v") if !event.is_held => {
                self.input(
                    &cx.read_from_clipboard()
                        .and_then(|i| i.text())
                        .unwrap_or_default(),
                );
                None
            }
            (false, _) => {
                let ch = key.key_char.as_deref().unwrap_or(k);
                if k == "space" {
                    self.input(" ");
                } else if ch.chars().count() == 1 && !ch.chars().any(char::is_control) {
                    self.input(ch);
                }
                None
            }
            _ => None,
        }
    }
}

impl Screens {
    pub(super) fn start_lists(&mut self) -> Option<Weak<()>> {
        if self.picker.is_some() || self.busy() {
            return None;
        }
        let picker = self.picker.insert(ListPicker::default());
        Some(Arc::downgrade(picker.ticket.insert(Arc::new(()))))
    }

    pub(super) fn finish_lists(&mut self, ticket: &Weak<()>, result: Result<Vec<String>>) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        if !picker
            .ticket
            .as_ref()
            .is_some_and(|t| ticket.ptr_eq(&Arc::downgrade(t)))
        {
            return;
        }
        picker.ticket = None;
        match result {
            Ok(names) => {
                // Do not normalize a malformed stored name to another, valid list.
                if names.iter().any(|n| {
                    n.is_empty() || n.trim() != n || n.len() > 64 || n.chars().any(char::is_control)
                }) {
                    picker.error =
                        Some("Cannot read watchlists: invalid name in this workspace.".into());
                    return;
                }
                picker.names = names;
                picker.refilter();
                // Keep type-ahead while the worker was reading the workspace.
                if picker.filter.is_empty() {
                    picker.at = picker
                        .names
                        .iter()
                        .position(|n| n == &self.list_name)
                        .unwrap_or(0);
                }
            }
            Err(err) => picker.error = Some(format!("Cannot read watchlists: {err:#}")),
        }
    }

    pub(super) fn picker_action(&mut self, command: Command) {
        let Some(picker) = &mut self.picker else {
            return;
        };
        match command {
            Command::Close => self.picker = None,
            _ if picker.message().is_some() => (),
            Command::ListPage(index) => {
                picker.at = index.min(picker.match_count().saturating_sub(1))
            }
            Command::PickList(index) => {
                let Some(name) = picker.name(index) else {
                    return;
                };
                if !self.watch || self.list_name != name {
                    self.list_name = name.to_owned();
                    self.scope_changed(true);
                }
                self.picker = None;
            }
            _ => (),
        }
    }
}

impl Desk {
    pub(super) fn open_screen_lists(&mut self, cx: &mut Context<Self>) {
        let Some(ticket) = self
            .controls
            .screens
            .as_mut()
            .and_then(Screens::start_lists)
        else {
            return;
        };
        let demo = self.view.demo;
        let reply = ticket.clone();
        let sent = self.dispatch(
            |tx| Job::ScreenLists(demo, ticket.clone(), tx),
            move |desk, result| {
                if let Some(state) = &mut desk.controls.screens {
                    state.finish_lists(&reply, result);
                }
            },
            cx,
        );
        if !sent && let Some(state) = &mut self.controls.screens {
            state.finish_lists(
                &ticket,
                Err(anyhow::anyhow!("Workspace worker unavailable. Try again.")),
            );
        }
    }
}
