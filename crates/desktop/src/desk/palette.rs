//! Search never edits the chart: only Enter (or an explicit click) commits.
use super::company::{Command, Section};
use crate::{Action, Desk, Edit, Panel, Presets, store::Snapshot};
use artha_portfolio::Book;
use gpui::{Context, KeyDownEvent};

const LIMIT: usize = 8;

#[derive(Clone)]
pub enum Pick {
    Symbol(String),
    Compare(String),
    Command(&'static str, &'static str, Action),
}

#[derive(Default)]
pub struct Palette {
    pub text: String,
    pub compare: bool,
    pub at: usize,
    pub picks: Vec<Pick>,
    replace: bool,
}

impl Palette {
    fn update(&mut self, snapshot: &Snapshot, chart: bool, demo: bool) {
        self.at = 0;
        self.picks.clear();
        let query = self.text.trim();
        let current = snapshot.selected().map(|r| r.symbol.as_str());
        let mut exact = Vec::new();
        let mut starts = Vec::new();
        let mut contains = Vec::new();
        for symbol in &snapshot.inventory {
            if self.compare && Some(symbol.as_str()) == current {
                continue;
            }
            let ticker = symbol.split_once(':').map_or(symbol.as_str(), |p| p.1);
            let bucket = if query == symbol || query == ticker {
                &mut exact
            } else if ticker.starts_with(query) || symbol.starts_with(query) {
                &mut starts
            } else if symbol.contains(query) {
                &mut contains
            } else {
                continue;
            };
            if bucket.len() < LIMIT {
                bucket.push(symbol.clone());
            }
        }
        // An explicit command name remains usable even in an inventory
        // full of matching prefixes. Qualified symbol searches are unchanged.
        let screens = Pick::Command(
            "Screens · Stock screener",
            "Ctrl J",
            Action::Screens(super::screens::Command::Open),
        );
        let explicit = matches!(query, "SCREEN" | "SCREENS" | "SCREENER");
        if !self.compare && explicit {
            self.picks.push(screens.clone());
        }
        let max = if query.is_empty() && !self.compare {
            4
        } else {
            LIMIT - self.picks.len()
        };
        let symbols = exact.into_iter().chain(starts).chain(contains).take(max);
        if self.compare {
            self.picks.extend(symbols.map(Pick::Compare));
            return;
        }
        self.picks.extend(symbols.map(Pick::Symbol));
        let mut add = |title: &'static str, shortcut, action| {
            if title.to_ascii_uppercase().contains(query) && self.picks.len() < LIMIT {
                self.picks.push(Pick::Command(title, shortcut, action))
            }
        };
        if !explicit && let Pick::Command(title, shortcut, action) = screens {
            add(title, shortcut, action);
        }
        if chart && !snapshot.bars.is_empty() {
            add(
                "Financials",
                "F",
                Action::Company(Command::Section(Section::Financials)),
            );
            add(
                "Company news",
                "N",
                Action::Company(Command::Section(Section::News)),
            );
        }
        add(
            "Company filings",
            "Ctrl 4",
            Action::Panel(Some(Panel::Filings)),
        );
        add(
            "Event calendar",
            "Ctrl 5",
            Action::Panel(Some(Panel::Calendar)),
        );
        add(
            "Option chain",
            "Ctrl 6",
            Action::Panel(Some(Panel::Options)),
        );
        add(
            "Market movers & sector heatmap",
            "Ctrl 2",
            Action::Panel(Some(Panel::Movers)),
        );
        add(
            "Market breadth",
            "Sectors",
            Action::Panel(Some(Panel::Breadth)),
        );
        add(
            "Strategy Lab backtest",
            "Ctrl L",
            Action::Lab(crate::lab::Command::Open),
        );
        add(
            "Walk-forward · equity holdouts",
            "Ctrl T",
            Action::Lab(crate::lab::Command::Forward),
        );
        add(
            "Basket replay · stock strategies",
            "Ctrl B",
            Action::Lab(crate::lab::Command::Basket(
                crate::lab::basket::Command::Open,
            )),
        );
        add("Crypto spot", "Ctrl 0", Action::Panel(Some(Panel::Crypto)));
        add("Macro & flows", "Ctrl 3", Action::Panel(Some(Panel::Macro)));
        add("Research desk", "Ctrl 1", Action::Panel(None));
        add("Portfolio", "Ctrl 7", Action::Book(Book::Portfolio));
        add("Paper book", "Ctrl 8", Action::Book(Book::Paper));
        if chart {
            add("Saved charts", "Ctrl S", Action::Presets);
            add("Watchlist", "Tab", Action::Watch(true));
            if !snapshot.bars.is_empty() {
                add("Report preview", "Ctrl E", Action::Report);
            }
            if !demo {
                add("Choose CSV for current view", "Ctrl O", Action::Open);
            }
        }
    }

    fn input(&mut self, text: &str) {
        if text.is_empty()
            || text.len() > 48
            || !text
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b" :._&-".contains(&c))
        {
            return;
        }
        if self.replace {
            self.text.clear();
            self.replace = false;
        }
        if self.text.len() + text.len() <= 48 {
            self.text.push_str(&text.to_ascii_uppercase());
        }
    }
}

impl Desk {
    fn chart_active(&self) -> bool {
        self.pane.is_none() && self.explorer.panel.is_none() && !self.presets.open
    }

    pub fn open_launcher(&mut self, compare: bool, cx: &mut Context<Self>) {
        if self.picking || self.loading {
            return;
        }
        let mut menu = Palette {
            compare,
            ..Default::default()
        };
        menu.update(&self.data, self.chart_active(), self.view.demo);
        self.controls.palette = Some(menu);
        cx.notify();
    }

    pub fn open_symbol(&mut self, symbol: String, date: Option<String>, cx: &mut Context<Self>) {
        self.pane = None;
        self.presets = Presets::default();
        self.explorer.enter(None, self.view.demo, "", "");
        self.view.watched = false;
        self.view.query.clear();
        self.searching = false;
        self.controls.expanded = false;
        self.load(Edit::Locate(symbol, date), cx);
    }

    pub fn choose_result(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(pick) = self
            .controls
            .palette
            .as_ref()
            .and_then(|p| p.picks.get(index))
            .cloned()
        else {
            return;
        };
        self.controls.palette = None;
        match pick {
            Pick::Symbol(symbol) => self.open_symbol(symbol, None, cx),
            Pick::Compare(symbol) => {
                self.controls.reader.open(Section::Overview);
                self.controls.expanded = false;
                self.view.peer = Some(symbol);
                self.load(Edit::Browse, cx);
            }
            Pick::Command(_, _, action) => self.action(action, cx),
        }
        cx.notify();
    }

    pub fn desk_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let key = &event.keystroke;
        let cmd = key.modifiers.platform || key.modifiers.control;
        let k = key.key.as_str();
        let chart = self.chart_active();
        if cmd && k == "w" {
            return false;
        }
        if chart && self.controls.palette.is_none() && self.company_key(event, cx) {
            return true;
        }
        let Some(menu) = self.controls.palette.as_mut() else {
            if (cmd && k == "k") || (!cmd && chart && !self.searching && matches!(k, "/" | "slash"))
            {
                self.open_launcher(false, cx);
                return true;
            }
            if !cmd && chart && !self.searching && k == "p" && !self.data.bars.is_empty() {
                self.open_launcher(true, cx);
                return true;
            }
            if !cmd && chart && !self.searching && k == "x" && !event.is_held {
                self.controls.reader.open(Section::Overview);
                self.controls.expanded = !self.controls.expanded;
                cx.notify();
                return true;
            }
            if !cmd
                && chart
                && k == "escape"
                && self.controls.expanded
                && !self.searching
                && self.error.is_none()
                && self.view.query.is_empty()
            {
                self.controls.expanded = false;
                cx.notify();
                return true;
            }
            return false;
        };
        let end = menu.picks.len().saturating_sub(1);
        match (cmd, k) {
            (false, "escape") | (true, "k") => self.controls.palette = None,
            (false, "up") => menu.at = menu.at.saturating_sub(1),
            (false, "down") => menu.at = (menu.at + 1).min(end),
            (false, "home" | "pageup") => menu.at = 0,
            (false, "end" | "pagedown") => menu.at = end,
            (false, "enter") if !event.is_held => {
                let index = menu.at;
                self.choose_result(index, cx);
            }
            (true, "a") => menu.replace = true,
            _ => {
                match (cmd, k) {
                    (false, "tab") if chart && !self.data.bars.is_empty() => {
                        menu.compare = !menu.compare
                    }
                    (false, "backspace" | "delete") => {
                        if menu.replace {
                            menu.text.clear();
                            menu.replace = false;
                        } else {
                            menu.text.pop();
                        }
                    }
                    (true, "v") => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
                            menu.input(text.trim());
                        }
                    }
                    (false, "space") => menu.input(" "),
                    (false, _) => {
                        let c = key.key_char.as_deref().unwrap_or(k);
                        if c.len() == 1 {
                            menu.input(c);
                        }
                    }
                    _ => return true,
                }
                menu.update(&self.data, chart, self.view.demo);
            }
        }
        cx.notify();
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn screen_command_stays_accessible_among_tickers_but_not_in_compare() {
        let snapshot = Snapshot {
            inventory: (0..20).map(|i| format!("NSE:SCREENS{i}")).collect(),
            ..Default::default()
        };
        let mut menu = Palette::default();
        menu.input("screens");
        menu.update(&snapshot, false, false);
        assert_eq!(menu.picks.len(), LIMIT);
        assert!(matches!(
            menu.picks.first(),
            Some(Pick::Command(_, _, Action::Screens(_)))
        ));
        menu.compare = true;
        menu.update(&snapshot, true, true);
        assert_eq!(menu.picks.len(), LIMIT);
        assert!(menu.picks.iter().all(|p| matches!(p, Pick::Compare(_))));
    }

    #[test]
    fn ranks_exact_before_partial_and_keeps_cancel_side_effect_free() {
        let snapshot = Snapshot {
            inventory: ["NSE:ABCD", "NSE:AB", "NSE:CAB", "BSE:900001"]
                .map(String::from)
                .into(),
            ..Default::default()
        };
        let mut menu = Palette::default();
        menu.input("ab");
        menu.update(&snapshot, true, false);
        assert!(matches!(&menu.picks[0], Pick::Symbol(s) if s == "NSE:AB"));
        assert_eq!(snapshot.at, 0);
        menu.replace = true;
        menu.input("filing");
        menu.update(&snapshot, true, false);
        assert!(matches!(
            menu.picks[0],
            Pick::Command(_, _, Action::Panel(Some(Panel::Filings)))
        ));
        menu.compare = true;
        menu.update(&snapshot, true, false);
        assert!(menu.picks.is_empty());
        menu.replace = true;
        menu.input("900001");
        menu.update(&snapshot, true, true);
        assert!(matches!(&menu.picks[0], Pick::Compare(s) if s == "BSE:900001"));
        menu.input("bad\ninput");
        assert_eq!(menu.text, "900001");
    }
}
