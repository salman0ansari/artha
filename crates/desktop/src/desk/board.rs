//! State for the two dated boards. Price and research inputs converge only on
//! the worker. UI navigation never opens a file or queries SQLite.
use crate::{Action, Desk, Panel, research::Sheet};
use anyhow::Result;
use artha_data::Database;
use artha_overview::{Mover, Movers};
use artha_research::EventKind;
use gpui::Context;
use std::collections::BTreeMap;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct CalendarFilter {
    pub watch: bool,
    pub kind: Option<EventKind>,
}

impl CalendarFilter {
    pub const KINDS: [(&'static str, Option<EventKind>); 9] = [
        ("All types", None),
        ("Earnings", Some(EventKind::Earnings)),
        ("Dividend", Some(EventKind::Dividend)),
        ("Split", Some(EventKind::Split)),
        ("Bonus", Some(EventKind::Bonus)),
        ("Buyback", Some(EventKind::Buyback)),
        ("Corporate", Some(EventKind::Corporate)),
        ("Macro", Some(EventKind::Macro)),
        ("Policy", Some(EventKind::Policy)),
    ];

    pub fn toggle_scope(self) -> Self {
        let watch = !self.watch;
        let kind = match (watch, self.kind) {
            (true, Some(EventKind::Macro | EventKind::Policy)) => None,
            _ => self.kind,
        };
        Self { watch, kind }
    }

    pub fn choices(self) -> &'static [(&'static str, Option<EventKind>)] {
        if self.watch {
            &Self::KINDS[..7]
        } else {
            &Self::KINDS
        }
    }

    pub fn cycle(self, back: bool) -> Self {
        let items = self.choices();
        let at = items.iter().position(|v| v.1 == self.kind).unwrap_or(0);
        let next = (at + if back { items.len() - 1 } else { 1 }) % items.len();
        Self {
            kind: items[next].1,
            ..self
        }
    }
}

#[derive(Default, Clone, Copy, PartialEq, Eq)]
pub enum List {
    #[default]
    Gainers,
    Losers,
    Active,
}

impl List {
    pub const ALL: [Self; 3] = [Self::Gainers, Self::Losers, Self::Active];

    fn cycle(self, back: bool) -> Self {
        Self::ALL[(self as usize + if back { 2 } else { 1 }) % 3]
    }
}

#[derive(Default)]
pub struct Navigation {
    pub list: List,
    pub heat_offset: usize,
}

pub struct Market {
    pub report: Movers,
    pub trends: BTreeMap<String, crate::chart::Plot>,
}

impl Market {
    pub fn read(db: &Database, report: Movers) -> Result<Self> {
        // Request at most 251 closes for each distinct displayed ticker, never
        // include later observations in a historical sparkline. On much older
        // cutoffs leave the trend unavailable rather than show today's line.
        let mut trends = BTreeMap::new();
        for row in report
            .gainers
            .iter()
            .chain(&report.losers)
            .chain(&report.active)
        {
            if trends.contains_key(&row.instrument) {
                continue;
            }
            let bars = db.recent_bars(&row.instrument, super::TAIL)?;
            let end = bars.partition_point(|b| b.date <= report.as_of);
            let visible = &bars[end.saturating_sub(21)..end];
            if visible.len() >= 2
                && visible
                    .last()
                    .is_some_and(|b| b.date == report.as_of && b.close_paise == row.close_paise)
            {
                // A 20-session / 21-point chart needs 19 earlier closes for its first
                // simple moving average. No derived warmup is synthesized.
                let history = &bars[end.saturating_sub(40)..end];
                let data = crate::store::Snapshot {
                    indicators: artha_analytics::indicators(history)?.into(),
                    bars: history.to_vec().into(),
                    ..Default::default()
                };
                if let Some(plot) = crate::chart::Plot::through(&data, history.len(), 20) {
                    trends.insert(row.instrument.clone(), plot);
                }
            }
        }
        Ok(Self { report, trends })
    }

    pub fn leaders(&self, list: List) -> &[Mover] {
        match list {
            List::Gainers => &self.report.gainers,
            List::Losers => &self.report.losers,
            List::Active => &self.report.active,
        }
    }
}

#[derive(Clone, Copy)]
pub enum Command {
    Filter(CalendarFilter),
    Leaders(List, usize),
    SectorPage(usize),
    OpenChart,
}

impl Desk {
    pub fn board_symbol(&self) -> Option<&str> {
        let state = &self.explorer;
        let key = match state.sheet.as_ref()? {
            Sheet::Movers(market) => {
                &market
                    .leaders(state.navigation.list)
                    .get(state.at)?
                    .instrument
            }
            Sheet::Calendar(events) => events.get(state.at)?.instrument.as_ref()?,
            Sheet::Breadth(report) if state.members => &report.rows.get(state.at)?.instrument,
            _ => return None,
        };
        self.data.inventory.iter().any(|s| s == key).then_some(key)
    }

    pub fn board_command(&mut self, command: Command, cx: &mut Context<Self>) {
        if self.loading || self.picking || self.explorer.panel.is_none() {
            return;
        }
        match command {
            Command::Filter(filter) if self.explorer.panel == Some(Panel::Calendar) => {
                self.explorer.set_calendar(filter);
                if self.explorer.ready(self.view.demo) {
                    self.research(cx);
                }
            }
            Command::Leaders(list, index) if self.explorer.panel == Some(Panel::Movers) => {
                self.explorer.navigation.list = list;
                self.explorer.select(index);
            }
            Command::SectorPage(index) => {
                if let Some(Sheet::Movers(market)) = self.explorer.sheet.as_ref()
                    && index < market.report.heatmap.len()
                {
                    self.explorer.navigation.heat_offset = index;
                }
            }
            Command::OpenChart => {
                if let Some(symbol) = self.board_symbol() {
                    let date = match self.explorer.sheet.as_ref() {
                        Some(Sheet::Movers(market)) => Some(market.report.as_of.clone()),
                        Some(Sheet::Breadth(breadth)) => Some(breadth.as_of.clone()),
                        _ => None,
                    };
                    self.open_symbol(symbol.to_owned(), date, cx);
                }
            }
            _ => return,
        }
        cx.notify();
    }

    pub fn board_key(&mut self, key: &str, cx: &mut Context<Self>) -> bool {
        let command = match (self.explorer.panel, key) {
            (Some(Panel::Calendar), "w") => {
                Command::Filter(self.explorer.form().calendar.toggle_scope())
            }
            (Some(Panel::Calendar), "left" | "right") => {
                Command::Filter(self.explorer.form().calendar.cycle(key == "left"))
            }
            (Some(Panel::Movers), "left" | "right") => {
                Command::Leaders(self.explorer.navigation.list.cycle(key == "left"), 0)
            }
            (Some(Panel::Calendar | Panel::Movers | Panel::Breadth), "g") => Command::OpenChart,
            _ => return false,
        };
        self.action(Action::Board(command), cx);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        research::{Explorer, Field, Form, Query},
        store::WATCH,
    };

    fn request(panel: Panel) -> Query {
        Query {
            panel,
            form: Form::initial(panel, true, "", ""),
            demo: true,
        }
    }

    #[test]
    fn watchlist_is_opt_in_never_all_when_empty_and_cleared_from_desk_excerpts() {
        let db = Database::memory().unwrap();
        db.load_demo().unwrap();
        let mut q = request(Panel::Calendar);
        q.form.calendar.watch = true;
        assert!(q.read(None).is_err());
        let Sheet::Calendar(empty) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert!(empty.is_empty());
        db.watch_add(WATCH, "NSE:ALPHA").unwrap();
        let Sheet::Calendar(rows) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert!(!rows.is_empty());
        assert!(
            rows.iter()
                .all(|e| e.instrument.as_deref() == Some("NSE:ALPHA"))
        );
        q.form.calendar.kind = Some(EventKind::Dividend);
        let Sheet::Calendar(rows) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert_eq!(rows.len(), 1);
        assert_eq!(rows[0].kind, EventKind::Dividend);
        let mut explorer = Explorer::default();
        explorer.enter(Some(Panel::Calendar), true, "", "");
        explorer.set_calendar(q.form.calendar);
        explorer.link_result(true);
        let excerpt = explorer.links.brief(true, "BSE:900001");
        let crate::desk::Excerpt::Ready { rows, .. } = excerpt.events else {
            panic!()
        };
        assert!(
            rows.iter()
                .any(|e| e.instrument.as_deref() == Some("BSE:900001"))
        );
        assert!(rows.iter().any(|e| e.instrument.is_none()));
        assert!(
            rows.iter()
                .all(|e| e.instrument.as_deref() != Some("NSE:ALPHA"))
        );
        db.watch_remove(WATCH, "NSE:ALPHA").unwrap();
        let Sheet::Calendar(empty) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert!(empty.is_empty());
    }

    #[test]
    fn cycling_scope_does_not_leave_unselectable_market_wide_kinds() {
        let policy = CalendarFilter::default().cycle(true);
        assert_eq!(policy.kind, Some(EventKind::Policy));
        let watched = policy.toggle_scope();
        assert!(watched.watch);
        assert!(watched.kind.is_none());
        assert_eq!(watched.cycle(true).kind, Some(EventKind::Corporate));
        assert_eq!(watched.cycle(false).kind, Some(EventKind::Earnings));
        assert!(watched.cycle(true).cycle(false).kind.is_none());
    }

    #[test]
    fn movers_share_sector_inputs_and_never_include_prices_after_the_cutoff() {
        let db = Database::memory().unwrap();
        db.load_demo().unwrap();
        let mut explorer = Explorer::default();
        explorer.enter(Some(Panel::Movers), true, "", "");
        explorer.focus(Field::AsOf);
        explorer.type_text(Some("2025-05-05"));
        let mut q = request(Panel::Movers);
        q.form = explorer.form().clone();
        let Sheet::Movers(market) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert_eq!(market.report.as_of, "2025-05-05");
        assert_eq!(
            market.report.previous_session.as_deref(),
            Some("2025-05-02")
        );
        assert_eq!(market.leaders(List::Gainers).len(), 3);
        assert_eq!(market.leaders(List::Losers).len(), 1);
        assert_eq!(market.leaders(List::Active).len(), 4);
        for row in market.leaders(List::Active) {
            let bars = market.trends[&row.instrument].bars();
            assert_eq!(bars.len(), 21);
            let last = bars.last().unwrap();
            assert_eq!(last.date, market.report.as_of);
            assert_eq!(last.close_paise, row.close_paise);
            assert_eq!(last.volume, row.volume);
        }
        explorer.enter(Some(Panel::Breadth), true, "", "");
        assert_eq!(explorer.form().value(Field::AsOf), "2025-05-05");
        let q = Query {
            panel: Panel::Breadth,
            form: explorer.form().clone(),
            demo: true,
        };
        let Sheet::Breadth(breadth) = q.read(Some(&db)).unwrap() else {
            panic!()
        };
        assert_eq!(market.report.breadth, breadth.breadth);
        assert_eq!(market.report.heatmap, breadth.sectors);
    }
}
