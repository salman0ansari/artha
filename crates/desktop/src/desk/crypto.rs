//! Separate spot research: one explicit CSV, strict market identity, UTC only.
//! No stock-workspace prices or credentials are consulted here.
use crate::{
    Desk, Panel,
    research::{Explorer, Field, Form, Sheet},
};
use anyhow::{Context as _, Result, ensure};
use artha_crypto::{Candle, DEMO_CSV, Decimal, Series, load_csv, read_csv};
use gpui::{Context, KeyDownEvent};
use std::{ops::Range, sync::Arc};

pub fn atoms(value: u128) -> String {
    let whole = value / Decimal::SCALE;
    let fraction = value % Decimal::SCALE;
    if fraction == 0 {
        whole.to_string()
    } else {
        format!("{whole}.{}", format!("{fraction:08}").trim_end_matches('0'))
    }
}

pub const SPANS: [usize; 4] = [20, 60, 120, 240];
pub const PAGE: usize = 6;

pub struct Market {
    pub key: String,
    pub venue: String,
    pub pair: String,
    pub interval: String,
    pub data: Result<Arc<Series>, String>,
}

pub struct Collection {
    pub markets: Vec<Market>,
}

impl Collection {
    pub fn read(form: &Form, demo: bool) -> Result<Self> {
        let rows = if demo {
            ensure!(
                form.path.is_none(),
                "Local crypto files are unavailable in the demo."
            );
            read_csv(DEMO_CSV.as_bytes())?
        } else {
            load_csv(form.path.as_deref().context("Choose a crypto CSV first.")?)?
        };
        let bound = |field| {
            let value = form.value(field);
            (!value.is_empty()).then_some(value)
        };
        let bounds = (bound(Field::FromUtc), bound(Field::ThroughUtc));
        let markets = rows
            .into_iter()
            .map(|s| {
                let key = s.key();
                let (venue, pair, interval) = (s.venue.clone(), s.pair.clone(), s.interval.clone());
                let data = if bounds == (None, None) {
                    Ok(s)
                } else {
                    s.window(bounds.0, bounds.1).map_err(|e| format!("{e:#}"))
                };
                Market {
                    key,
                    venue,
                    pair,
                    interval,
                    data: data.map(Arc::new),
                }
            })
            .collect();
        Ok(Self { markets })
    }

    fn find(&self, key: Option<&str>) -> Option<usize> {
        match key {
            Some(exact) => self.markets.iter().position(|m| m.key == exact),
            None => (!self.markets.is_empty()).then_some(0),
        }
    }

    pub fn matches(&self, query: Option<&str>) -> Vec<usize> {
        self.markets
            .iter()
            .enumerate()
            .filter_map(|(i, m)| {
                query
                    .is_none_or(|q| q.is_empty() || m.key.to_ascii_uppercase().contains(q))
                    .then_some(i)
            })
            .collect()
    }
}

pub struct Viewer {
    pub active: Option<usize>,
    pub start: usize,
    pub cursor: usize,
    pub hover: Option<usize>,
    pub span: usize,
    pub line: bool,
    pub query: Option<String>,
    pub candidate: usize,
}

impl Default for Viewer {
    fn default() -> Self {
        Self {
            active: None,
            start: 0,
            cursor: 0,
            hover: None,
            span: SPANS[1],
            line: false,
            query: None,
            candidate: 0,
        }
    }
}

impl Viewer {
    pub fn range(&self, len: usize) -> Range<usize> {
        let start = self.start.min(len.saturating_sub(self.span));
        start..(start + self.span).min(len)
    }

    fn select(&mut self, index: usize, len: usize) {
        self.active = Some(index);
        self.cursor = len.saturating_sub(1);
        self.start = len.saturating_sub(self.span);
        self.hover = None;
        self.query = None;
        self.candidate = 0;
    }

    fn jump(&mut self, index: usize, len: usize) {
        self.hover = None;
        self.cursor = index.min(len.saturating_sub(1));
        let range = self.range(len);
        self.start = if self.cursor < range.start {
            self.cursor
        } else if self.cursor >= range.end {
            self.cursor.saturating_sub(self.span - 1)
        } else {
            range.start
        };
    }

    fn pan(&mut self, back: bool, len: usize) {
        let max = len.saturating_sub(self.span);
        let start = if back {
            self.start.saturating_sub(self.span)
        } else {
            (self.start + self.span).min(max)
        };
        let offset = self.cursor.saturating_sub(self.start);
        self.start = start;
        self.jump(start + offset, len);
    }

    fn zoom(&mut self, n: usize, len: usize) {
        self.span = SPANS[n.min(SPANS.len() - 1)];
        self.start = self
            .cursor
            .saturating_sub(self.span / 2)
            .min(len.saturating_sub(self.span));
        self.jump(self.cursor, len);
    }

    fn next_gap(&mut self, bars: &[Candle]) {
        let after = self.cursor.saturating_add(1).min(bars.len());
        let next = bars
            .iter()
            .enumerate()
            .skip(after)
            .chain(bars.iter().enumerate().take(after))
            .find(|(_, bar)| bar.missing_before > 0);
        if let Some((at, _)) = next {
            self.start = at
                .saturating_sub(self.span / 2)
                .min(bars.len().saturating_sub(self.span));
            self.jump(at, bars.len());
        }
    }
}

impl Explorer {
    pub fn spot(&self) -> Option<&Collection> {
        match self.sheet.as_ref()? {
            Sheet::Crypto(data) => Some(data),
            _ => None,
        }
    }

    pub fn series(&self) -> Option<&Series> {
        self.series_arc().map(AsRef::as_ref)
    }

    pub fn series_arc(&self) -> Option<&Arc<Series>> {
        self.spot()?
            .markets
            .get(self.crypto.active?)?
            .data
            .as_ref()
            .ok()
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    Select(usize),
    Filter,
    AllDates,
    Candle(usize),
    Zoom(usize),
    Pan(bool),
    Style(bool),
    NextGap,
    Replay,
}

impl Desk {
    pub fn crypto_loaded(&mut self) {
        let key = self.explorer.form().crypto_key.as_deref();
        let selected = self.explorer.spot().and_then(|data| data.find(key));
        if let Some(index) = selected {
            self.choose_crypto(index);
        }
    }

    fn choose_crypto(&mut self, index: usize) {
        let Some(market) = self
            .explorer
            .spot()
            .and_then(|data| data.markets.get(index))
        else {
            return;
        };
        let len = market.data.as_ref().map_or(0, |s| s.bars.len());
        let key = market.key.clone();
        self.explorer.crypto.select(index, len);
        self.explorer.pin_crypto(key);
    }

    pub fn crypto_command(&mut self, cmd: Command, cx: &mut Context<Self>) {
        if self.loading || self.picking || self.explorer.panel != Some(Panel::Crypto) {
            return;
        }
        self.explorer.field = None;
        let len = self.explorer.series().map_or(0, |s| s.bars.len());
        let view = &mut self.explorer.crypto;
        match cmd {
            Command::Replay => self.open_spot_lab(cx),
            Command::Select(i) => self.choose_crypto(i),
            Command::Filter => {
                view.query = Some(String::new());
                view.candidate = 0;
            }
            Command::AllDates => {
                self.explorer.clear_utc();
                if self.explorer.ready(self.view.demo) {
                    self.research(cx)
                }
            }
            Command::Candle(i) => view.jump(i, len),
            Command::Zoom(n) => view.zoom(n, len),
            Command::Pan(back) => view.pan(back, len),
            Command::Style(line) => view.line = line,
            Command::NextGap => {
                if let Some(Sheet::Crypto(data)) = &self.explorer.sheet
                    && let Some(market) = view.active.and_then(|i| data.markets.get(i))
                    && let Ok(series) = &market.data
                {
                    view.next_gap(&series.bars);
                }
            }
        }
        cx.notify();
    }

    pub fn crypto_key(&mut self, event: &KeyDownEvent, cx: &mut Context<Self>) -> bool {
        let k = &event.keystroke;
        let cmd = k.modifiers.control || k.modifiers.platform;
        let key = k.key.as_str();
        if self.explorer.field.is_some() || self.explorer.spot().is_none() {
            return false;
        }
        if cmd && key == "f" {
            self.crypto_command(Command::Filter, cx);
            return true;
        }
        let Some(Sheet::Crypto(data)) = &self.explorer.sheet else {
            return false;
        };
        let state = &mut self.explorer.crypto;
        if let Some(query) = state.query.as_mut() {
            let matches = data.matches(Some(query));
            match (cmd, key) {
                (false, "escape") => state.query = None,
                (false, "up") => state.candidate = state.candidate.saturating_sub(1),
                (false, "down") => {
                    state.candidate = (state.candidate + 1).min(matches.len().saturating_sub(1))
                }
                (false, "enter") => {
                    if let Some(&index) = matches.get(state.candidate) {
                        self.choose_crypto(index)
                    }
                }
                (false, "backspace" | "delete") => {
                    query.pop();
                    state.candidate = 0;
                }
                (true, "a") => {
                    query.clear();
                    state.candidate = 0;
                }
                _ => {
                    let value = if cmd && key == "v" {
                        cx.read_from_clipboard()
                            .and_then(|x| x.text())
                            .unwrap_or_default()
                    } else if !cmd {
                        k.key_char.clone().unwrap_or_else(|| k.key.clone())
                    } else {
                        return false;
                    };
                    if (cmd || value.len() == 1)
                        && value.len() + query.len() <= 72
                        && value
                            .bytes()
                            .all(|b| b.is_ascii_alphanumeric() || b"-_/:@".contains(&b))
                    {
                        query.push_str(&value.to_ascii_uppercase());
                        state.candidate = 0;
                    }
                }
            }
            cx.notify();
            return true;
        }
        if cmd {
            return false;
        }
        let at = state.active.unwrap_or(0);
        let action = match key {
            "r" if !event.is_held => Command::Replay,
            "up" => Command::Select(at.saturating_sub(1)),
            "down" => Command::Select((at + 1).min(data.markets.len().saturating_sub(1))),
            "left" => Command::Candle(state.cursor.saturating_sub(1)),
            "right" => Command::Candle(state.cursor + 1),
            "pageup" => Command::Pan(true),
            "pagedown" => Command::Pan(false),
            "home" => Command::Candle(0),
            "end" => Command::Candle(usize::MAX),
            "g" => Command::NextGap,
            "c" => Command::Style(!state.line),
            "1" | "2" | "3" | "4" => Command::Zoom((key.as_bytes()[0] - b'1') as usize),
            _ => return false,
        };
        self.crypto_command(action, cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::research::Query;

    #[test]
    fn local_dates_keep_exact_venue_pair_and_interval_even_when_one_window_is_empty() {
        let csv = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(csv.path(), DEMO_CSV).unwrap();
        let mut explorer = Explorer::default();
        explorer.enter(Some(Panel::Crypto), false, "NSE:ALPHA", "2025-01-01");
        assert!(!explorer.ready(false));
        explorer.choose(Some(csv.path().into()));
        assert!(explorer.ready(false));
        assert!(Collection::read(explorer.form(), true).is_err());
        explorer.focus(Field::FromUtc);
        explorer.type_text(Some("2025-03-01"));
        explorer.cycle(false);
        explorer.type_text(Some("2025-03-31T00:00:00Z"));
        let q = Query {
            panel: Panel::Crypto,
            form: explorer.form().clone(),
            demo: false,
        };
        let Sheet::Crypto(collection) = q.read(None).unwrap() else {
            panic!()
        };
        let fiat = collection.find(Some("DEMO:BTC/INR@1d")).unwrap();
        let stable = collection.find(Some("DEMO:BTC/USDT@1d")).unwrap();
        let hourly = collection.find(Some("DEMO:ETH/BTC@1h")).unwrap();
        assert_ne!(stable, fiat);
        assert_eq!(
            collection.markets[fiat].data.as_ref().unwrap().bars.len(),
            31
        );
        assert_eq!(
            collection.markets[stable].data.as_ref().unwrap().quote,
            "USDT"
        );
        assert!(collection.markets[hourly].data.is_err());
        assert_eq!(collection.matches(Some("USDT")), vec![stable]);
        assert_eq!(collection.find(Some("OTHER:BTC/INR@1d")), None);
        assert_eq!(collection.find(Some("DEMO:BTC/INR@1h")), None);
        assert_eq!(std::fs::read_to_string(csv.path()).unwrap(), DEMO_CSV);
        explorer.choose(None);
        assert!(Collection::read(explorer.form(), false).is_err());
    }

    #[test]
    fn malformed_files_never_get_a_valid_prefix_or_demo_fallback() {
        let csv = tempfile::NamedTempFile::new().unwrap();
        std::fs::write(csv.path(), format!("{DEMO_CSV}\nbad row\n")).unwrap();
        let mut form = Form::initial(Panel::Crypto, false, "", "");
        form.path = Some(csv.path().into());
        assert!(Collection::read(&form, false).is_err());
    }

    #[test]
    fn viewport_zoom_pan_and_gap_jump_choose_real_observations() {
        let data = Collection::read(&Form::default(), true).unwrap();
        let active = data.find(Some("DEMO:ETH/BTC@1h")).unwrap();
        let bars = &data.markets[active].data.as_ref().unwrap().bars;
        let mut view = Viewer::default();
        view.select(active, bars.len());
        view.zoom(0, bars.len());
        assert_eq!(view.range(bars.len()).end, bars.len());
        view.next_gap(bars);
        assert_eq!(bars[view.cursor].missing_before, 2);
        assert!(view.range(bars.len()).contains(&view.cursor));
        view.pan(true, bars.len());
        assert_eq!(view.start, 0);
        view.jump(usize::MAX, bars.len());
        assert_eq!(view.cursor, bars.len() - 1);
        view.jump(0, bars.len());
        view.pan(false, bars.len());
        assert_eq!(view.start, 20);
        view.zoom(3, bars.len());
        assert_eq!(view.range(bars.len()), 0..bars.len());
    }
}
