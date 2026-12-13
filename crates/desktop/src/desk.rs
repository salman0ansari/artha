//! Research-desk data. Only instrument keys, a page of short close series,
//! one optional comparison and bounded research excerpts cross to GPUI.
pub mod board;
pub mod company;
pub mod crypto;
mod palette;
pub mod screens;
pub use palette::{Palette, Pick};

use crate::{
    research::{Field, Form, Panel, Query, Sheet},
    store::Snapshot,
};
use artha_domain::Bar;
use artha_research::{Event, Fundamental};

pub const TAIL: usize = 251;

#[derive(Default)]
pub struct Controls {
    pub palette: Option<Palette>,
    pub screens: Option<screens::Screens>,
    pub expanded: bool,
    pub reader: company::Reader,
}

pub struct Close {
    date: String,
    price: i64,
}

pub fn closes(bars: &[Bar]) -> Vec<Close> {
    bars[bars.len().saturating_sub(TAIL)..]
        .iter()
        .map(|bar| Close {
            date: bar.date.clone(),
            price: bar.close_paise,
        })
        .collect()
}

fn price_on(closes: &[Close], date: &str) -> Option<i64> {
    let index = closes
        .binary_search_by(|p| p.date.as_str().cmp(date))
        .ok()?;
    Some(closes[index].price)
}

fn change(start: i64, end: i64) -> f64 {
    (end - start) as f64 * 100.0 / start as f64
}

/// Every row in the matrix uses the selected ticker's exact endpoints, not
/// "last N" in each series. A stale quote cannot masquerade as today's move.
pub fn period(closes: &[Close], reference: &[Bar], sessions: usize) -> Option<f64> {
    let last = reference.len().checked_sub(1)?;
    let start = reference.get(last.checked_sub(sessions)?)?;
    Some(change(
        price_on(closes, &start.date)?,
        price_on(closes, &reference[last].date)?,
    ))
}

pub struct Comparison {
    pub points: Vec<(f64, Option<f64>)>,
    pub spread: Option<f64>,
    pub correlation: Option<f64>,
    pub pairs: usize,
    pub low: f64,
    pub high: f64,
}

impl Comparison {
    /// Rebase to zero at the first selected close. Missing peer dates remain
    /// explicit gaps; never interpolate them or silently change the baseline.
    pub fn new(bars: &[Bar], peer: &[Close]) -> Option<Self> {
        let start = bars.first()?.close_paise;
        let other = price_on(peer, &bars[0].date);
        let mut low = 0.0_f64;
        let mut high = 0.0_f64;
        let mut points = Vec::with_capacity(bars.len());
        let mut previous: Option<(i64, i64)> = None;
        let mut stats = Correlation::default();
        for bar in bars {
            let main = change(start, bar.close_paise);
            let price = price_on(peer, &bar.date);
            let compared = other.zip(price).map(|(s, e)| change(s, e));
            for point in [Some(main), compared].into_iter().flatten() {
                low = low.min(point);
                high = high.max(point);
            }
            if let (Some((a, b)), Some(p)) = (previous, price) {
                stats.add(change(a, bar.close_paise), change(b, p));
            }
            previous = price.map(|p| (bar.close_paise, p));
            points.push((main, compared));
        }
        // Keep paise exact through subtraction, even for very large prices.
        let last = bars.last()?;
        let spread = other
            .zip(price_on(peer, &last.date))
            .map(|(b0, b1)| {
                let a1 = i128::from(last.close_paise);
                let numerator = a1 * i128::from(b0) - i128::from(start) * i128::from(b1);
                100.0 * numerator as f64 / (start as f64 * b0 as f64)
            })
            .filter(|_| bars.len() > 1);
        let padding = ((high - low) * 0.1).max(0.02);
        Some(Self {
            points,
            spread,
            correlation: stats.value(),
            pairs: stats.n,
            low: low - padding,
            high: high + padding,
        })
    }
}

// Welford's update on paired returns between adjacent reference observations.
#[derive(Default)]
struct Correlation {
    n: usize,
    x: f64,
    y: f64,
    xx: f64,
    yy: f64,
    xy: f64,
}

impl Correlation {
    fn add(&mut self, x: f64, y: f64) {
        self.n += 1;
        let dx = x - self.x;
        let dy = y - self.y;
        self.x += dx / self.n as f64;
        self.y += dy / self.n as f64;
        self.xx += dx * (x - self.x);
        self.yy += dy * (y - self.y);
        self.xy += dx * (y - self.y);
    }

    fn value(&self) -> Option<f64> {
        (self.n >= 2 && self.xx > 0. && self.yy > 0.)
            .then(|| (self.xy / (self.xx * self.yy).sqrt()).clamp(-1., 1.))
    }
}

impl Snapshot {
    pub fn comparison(&self) -> Option<(&str, &[Close])> {
        let selected = &self.selected()?.symbol;
        if let Some((key, values)) = &self.peer
            && key != selected
        {
            return Some((key, values));
        }
        self.page
            .iter()
            .find(|r| r.symbol != *selected && !r.closes.is_empty())
            .map(|r| (r.symbol.as_str(), r.closes.as_slice()))
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub struct Links {
    pub filings: Option<Form>,
    pub calendar: Option<Form>,
    /// Reapplying an unchanged file path may produce a new snapshot.
    pub revision: u64,
}

#[derive(Default)]
pub enum Excerpt<T> {
    #[default]
    Unlinked,
    Failed(String),
    Ready {
        as_of: String,
        rows: Vec<T>,
    },
}

#[derive(Default)]
pub struct Brief {
    pub filings: Excerpt<Fundamental>,
    pub events: Excerpt<Event>,
}

impl Links {
    // Runs on the SQLite worker. The filing and event cutoffs are explicit
    // research inputs, NOT data known at the price cursor.
    pub fn brief(&self, demo: bool, symbol: &str) -> Brief {
        let query = |panel, form: &Option<Form>| {
            let mut form = form
                .clone()
                .or_else(|| demo.then(|| Form::initial(panel, true, symbol, "")))?;
            if panel == Panel::Filings {
                form.link_symbol(symbol);
            } else if panel == Panel::Calendar {
                // The desk is already filtered to the selected ticker plus
                // market events. Never leak an old watchlist or kind filter.
                form.calendar = Default::default();
            }
            let as_of = form.value(Field::AsOf).to_owned();
            Some((as_of, Query { panel, demo, form }.read(None)))
        };
        let filings = match query(Panel::Filings, &self.filings) {
            Some((as_of, Ok(Sheet::Filings(mut rows)))) => {
                rows.truncate(2);
                Excerpt::Ready { as_of, rows }
            }
            Some((_, Err(err))) => Excerpt::Failed(format!("{err:#}")),
            _ => Excerpt::Unlinked,
        };
        let events = match query(Panel::Calendar, &self.calendar) {
            Some((as_of, Ok(Sheet::Calendar(rows)))) => {
                let rows = rows
                    .into_iter()
                    .filter(|e| e.instrument.as_deref().is_none_or(|s| s == symbol))
                    .take(4)
                    .collect();
                Excerpt::Ready { as_of, rows }
            }
            Some((_, Err(err))) => Excerpt::Failed(format!("{err:#}")),
            _ => Excerpt::Unlinked,
        };
        Brief { filings, events }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn series(prices: &[i64]) -> Vec<Bar> {
        prices
            .iter()
            .enumerate()
            .map(|(i, &price)| Bar {
                instrument: "NSE:TEST".into(),
                date: format!("2025-01-{:02}", i + 1),
                open_paise: price,
                low_paise: price,
                high_paise: price,
                close_paise: price,
                volume: 100,
            })
            .collect()
    }

    #[test]
    fn aligned_curves_do_not_bridge_gaps_or_shift_the_baseline() {
        let reference = series(&[100, 110, 100, 120, 130]);
        let mut peer = closes(&series(&[100, 90, 80, 85, 80]));
        peer.remove(2);
        let view = Comparison::new(&reference, &peer).unwrap();
        assert_eq!(view.points[2], (0., None));
        assert_eq!(view.points[4], (30., Some(-20.)));
        assert_eq!(view.spread, Some(50.));
        assert_eq!(view.pairs, 2);
        assert_eq!(period(&peer, &reference, 2), None);
        assert_eq!(period(&peer, &reference, 4), Some(-20.));
        assert_eq!(period(&peer, &reference, 5), None);
        peer.remove(0);
        let view = Comparison::new(&reference, &peer).unwrap();
        assert!(view.points.iter().all(|p| p.1.is_none()));
        assert_eq!(view.spread, None);
        assert_eq!(view.correlation, None);
        assert_eq!(period(&peer[..peer.len() - 1], &reference, 1), None);
    }

    #[test]
    fn returns_use_paired_observations_and_never_invent_a_correlation() {
        let reference = series(&[100, 125, 120, 135, 100]);
        let matching = closes(&series(&[200, 250, 240, 270, 200]));
        let view = Comparison::new(&reference, &matching).unwrap();
        assert!((view.correlation.unwrap() - 1.).abs() < 1e-12);
        assert_eq!(view.spread, Some(0.));
        let flat = closes(&series(&[100; 5]));
        assert_eq!(
            Comparison::new(&reference, &flat).unwrap().correlation,
            None
        );
        assert!(Comparison::new(&[], &flat).is_none());
        let single = Comparison::new(&reference[..1], &matching).unwrap();
        assert!(single.low < single.high && single.spread.is_none());
        let high = series(&[i64::MAX - 1, i64::MAX]);
        let constant = closes(&series(&[i64::MAX; 2]));
        assert!(Comparison::new(&high, &constant).unwrap().spread.unwrap() > 0.);
    }

    #[test]
    fn brief_tracks_the_exact_ticker_and_separate_research_cutoff() {
        let links = Links::default();
        let alpha = links.brief(true, "NSE:ALPHA");
        let Excerpt::Ready { as_of, rows } = alpha.filings else {
            panic!()
        };
        assert_eq!(as_of, "2025-08-15");
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[0].filed_on, "2025-08-10");
        let Excerpt::Ready { rows, .. } = alpha.events else {
            panic!()
        };
        assert_eq!(rows[0].instrument.as_deref(), Some("NSE:ALPHA"));
        assert!(
            rows.iter()
                .all(|r| r.instrument.as_deref().is_none_or(|s| s == "NSE:ALPHA"))
        );
        let beta = links.brief(true, "NSE:BETA");
        assert!(matches!(beta.filings, Excerpt::Ready { rows, .. } if rows.is_empty()));
        assert!(
            matches!(beta.events, Excerpt::Ready { rows, .. } if rows.iter().all(|e| e.instrument.is_none()))
        );
        let bse = links.brief(true, "BSE:900001");
        assert!(
            matches!(bse.filings, Excerpt::Ready { rows, .. } if rows[0].instrument == "BSE:900001")
        );
        let local = links.brief(false, "NSE:ALPHA");
        assert!(matches!(local.events, Excerpt::Unlinked));
        assert!(matches!(local.filings, Excerpt::Unlinked));
    }

    #[test]
    fn local_source_is_revalidated_and_explicit_clear_removes_it() {
        use crate::research::Explorer;
        use std::io::Write;
        let mut csv = tempfile::NamedTempFile::new().unwrap();
        csv.write_all(include_bytes!("../../research/fixtures/fundamentals.csv"))
            .unwrap();
        let mut explorer = Explorer::default();
        explorer.enter(Some(Panel::Filings), false, "NSE:ALPHA", "2025-09-02");
        explorer.choose(Some(csv.path().to_owned()));
        assert!(explorer.links.filings.is_none());
        explorer.link_result(true);
        let other = explorer.links.brief(false, "BSE:900001");
        assert!(
            matches!(other.filings, Excerpt::Ready { rows, .. } if rows.len() == 1 && rows[0].instrument == "BSE:900001")
        );
        let same = explorer.links.brief(false, "NSE:ALPHA");
        assert!(
            matches!(same.filings, Excerpt::Ready { rows, .. } if rows[0].filed_on == "2025-09-01")
        );
        assert!(matches!(
            explorer.links.brief(true, "NSE:ALPHA").filings,
            Excerpt::Failed(_)
        ));
        csv.write_all(b"malformed\n").unwrap();
        assert!(matches!(
            explorer.links.brief(false, "NSE:ALPHA").filings,
            Excerpt::Failed(_)
        ));
        explorer.choose(None);
        assert!(matches!(
            explorer.links.brief(false, "NSE:ALPHA").filings,
            Excerpt::Unlinked
        ));
    }
}
