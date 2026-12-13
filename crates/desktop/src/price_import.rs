//! A local price path is a draft, not a file selection. Review is purely
//! lexical. Only a separate confirmation may hand the path to the DB worker.
use crate::{Desk, Edit, View, desk::company::Section};
use gpui::{Context, KeyDownEvent};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy)]
pub enum Command {
    Cancel,
    Edit,
    Review,
    Confirm,
}

#[derive(Default)]
pub struct Prompt {
    draft: String,
    pub replace: bool,
    pub filename: Option<String>,
    pub problem: Option<&'static str>,
}

impl Prompt {
    pub fn display_path(&self) -> String {
        // Keep the insertion point visible without splitting a UTF-8 code point.
        match self.draft.char_indices().rev().nth(54) {
            Some((i, c)) => format!("…{}", &self.draft[i + c.len_utf8()..]),
            None => self.draft.clone(),
        }
    }

    fn edit(&mut self, input: Option<&str>) {
        self.problem = None;
        self.filename = None;
        if std::mem::take(&mut self.replace) {
            self.draft.clear();
        }
        let Some(text) = input else {
            self.draft.pop();
            return;
        };
        if text.len() > 4096 - self.draft.len()
            || text.chars().any(|c| {
                c.is_control() || matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}')
            })
        {
            // Never allow a rejected paste to leave an older file armed.
            self.draft.clear();
            self.problem = Some("Use one plain, single-line path of at most 4,096 bytes.");
            return;
        }
        self.draft.push_str(text);
    }

    fn review(&mut self) {
        let path = Path::new(&self.draft);
        let name = path.file_name().and_then(|n| n.to_str());
        self.replace = false;
        if name.is_some_and(|name| name.len() > 255) {
            self.problem = Some("Use a filename of at most 255 UTF-8 bytes.");
        } else if path.is_absolute()
            && !self.draft.starts_with("//")
            && !self.draft.starts_with(r"\\")
            && path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("csv"))
            && let Some(name) = name
            && self.draft.ends_with(name)
        {
            self.problem = None;
            self.filename = Some(name.to_owned());
        } else {
            self.problem = Some("Enter one absolute local path ending in .csv.");
        }
    }

    fn confirm(&mut self) -> Option<PathBuf> {
        self.filename.take()?;
        Some(std::mem::take(&mut self.draft).into())
    }
}

impl Desk {
    pub fn accepts_prices(&self) -> bool {
        !self.view.demo
            && self.pane.is_none()
            && self.explorer.panel.is_none()
            && self.controls.reader.section == Section::Overview
    }

    pub fn price_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.loading || self.picking || !self.accepts_prices() {
            return;
        }
        let Some(prompt) = &mut self.price_path else {
            return;
        };
        match command {
            Command::Cancel => self.price_path = None,
            Command::Review => prompt.review(),
            Command::Edit => prompt.filename = None,
            Command::Confirm => {
                let Some(path) = prompt.confirm() else {
                    return;
                };
                // Stage the same unfiltered chart as a successful chooser,
                // but keep the selected symbol, cursor and filters on failure.
                let target = View {
                    company: self.view.company.clone(),
                    links: std::sync::Arc::new(self.explorer.links.clone()),
                    ..Default::default()
                };
                self.error = None;
                self.submit_chart(Edit::Import(path), Some(target), cx);
            }
        }
        cx.notify();
    }

    pub fn price_key(&mut self, e: &KeyDownEvent, cx: &mut Context<Self>) {
        let Some(prompt) = &mut self.price_path else {
            return;
        };
        if self.loading {
            return;
        }
        let key = &e.keystroke;
        let cmd = key.modifiers.control || key.modifiers.platform;
        match (cmd, key.key.as_str()) {
            (false, "escape") => self.price_command(Command::Cancel, cx),
            (_, "enter") if e.is_held => return,
            (false, "enter") => self.price_command(Command::Review, cx),
            (true, "enter") => self.price_command(Command::Confirm, cx),
            (true, "a") => {
                prompt.filename = None;
                prompt.replace = true;
            }
            (true, "v") if !e.is_held => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    prompt.replace |= prompt.filename.is_some();
                    prompt.edit(Some(&text));
                } else {
                    *prompt = Prompt::default();
                    prompt.problem = Some("Copy one absolute .csv path as plain text.");
                }
            }
            (false, "backspace" | "delete") if prompt.filename.is_some() => {
                self.price_command(Command::Edit, cx);
            }
            (false, "backspace" | "delete") => prompt.edit(None),
            (false, "space") => prompt.edit(Some(" ")),
            (false, k) => {
                let c = key.key_char.as_deref().unwrap_or(k);
                if c.chars().count() == 1 {
                    prompt.edit(Some(c));
                }
            }
            _ => return,
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_separate_confirmation_releases_the_path_once() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("daily prices ₹.CSV");
        // Review succeeds before the file even exists.
        let mut prompt = Prompt::default();
        prompt.edit(file.to_str());
        assert_eq!(prompt.confirm(), None);
        prompt.review();
        assert_eq!(prompt.filename.as_deref(), Some("daily prices ₹.CSV"));
        prompt.review();
        assert!(!file.exists());
        assert_eq!(prompt.confirm(), Some(file));
        assert_eq!(prompt.confirm(), None);
        assert!(prompt.draft.is_empty());
    }

    #[test]
    fn changes_and_rejected_pastes_disarm_an_earlier_review() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("first.csv");
        let mut prompt = Prompt::default();
        for text in ["\nsecond.csv", "\0", "\t", "\u{202e}", &"x".repeat(4097)] {
            prompt.edit(file.to_str());
            prompt.review();
            assert!(prompt.filename.is_some());
            prompt.edit(Some(text));
            assert!(prompt.problem.is_some() && prompt.draft.is_empty());
            assert_eq!(prompt.confirm(), None);
        }
        prompt.edit(file.to_str());
        prompt.review();
        prompt.edit(None);
        assert_eq!(prompt.confirm(), None);
        prompt.edit(Some("v"));
        prompt.review();
        prompt.replace = true;
        let next = dir.path().join("second.csv");
        prompt.edit(next.to_str());
        assert_eq!(prompt.confirm(), None);
        prompt.review();
        assert_eq!(prompt.confirm(), Some(next));
    }

    #[test]
    fn long_names_keep_the_reviewable_tail_and_fail_closed_past_the_limit() {
        let dir = tempfile::tempdir().unwrap();
        let mut prompt = Prompt::default();
        let name = format!("{}TAIL.csv", "M".repeat(247));
        let path = dir.path().join(&name);
        prompt.edit(path.to_str());
        assert!(prompt.display_path().ends_with("TAIL.csv"));
        prompt.review();
        assert_eq!(prompt.filename.as_deref(), Some(name.as_str()));
        prompt.replace = true;
        prompt.edit(dir.path().join(format!("x{name}")).to_str());
        prompt.review();
        assert!(prompt.problem.is_some());
        assert_eq!(prompt.confirm(), None);
        prompt.edit(Some(&"₹".repeat(1500)));
        assert!(prompt.draft.is_empty() && prompt.problem.is_some());
    }

    #[test]
    fn paths_are_literal_single_file_names_not_urls_or_shell_input() {
        let dir = tempfile::tempdir().unwrap();
        let mut prompt = Prompt::default();
        for path in [
            "",
            "prices.csv",
            "~/prices.csv",
            "file:///prices.csv",
            "https://example.invalid/prices.csv",
            "//host/share/prices.csv",
            r"\\host\share\prices.csv",
            dir.path().join("prices.json").to_str().unwrap(),
            dir.path().join("prices.csv/").to_str().unwrap(),
        ] {
            prompt.replace = true;
            prompt.edit(Some(path));
            prompt.review();
            assert!(prompt.problem.is_some(), "{path}");
            assert_eq!(prompt.confirm(), None);
        }
    }
}
