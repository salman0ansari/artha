use crate::input;
use anyhow::{Context, Result, ensure};
use artha_domain::{Bar, normalize_instrument, validate_date};
use serde::Serialize;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, BTreeSet, HashSet},
    fmt,
    path::Path,
};

const HEADER: [&str; 5] = [
    "instrument",
    "effective_on",
    "published_on",
    "sector",
    "source",
];
const MAX_BARS: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Overview {
    pub as_of: String,
    pub previous_session: Option<String>,
    pub breadth: Breadth,
    pub sectors: Vec<Sector>,
    pub rows: Vec<Row>,
    pub unmapped: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize)]
pub struct Breadth {
    pub total: usize,
    pub advanced: usize,
    pub declined: usize,
    pub unchanged: usize,
    pub missing: usize,
    pub stale: usize,
    pub no_baseline: usize,
    pub equal_weight_return_pct: Option<f64>,
}

impl Breadth {
    pub fn compared(&self) -> usize {
        self.advanced + self.declined + self.unchanged
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Sector {
    pub sector: String,
    pub breadth: Breadth,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Row {
    /// Competition rank among comparable observations only. Equal returns tie.
    pub rank: Option<usize>,
    pub instrument: String,
    pub sector: String,
    pub effective_on: String,
    pub published_on: String,
    /// Provenance of the sector classification, not of the bars.
    pub source: String,
    pub status: SessionStatus,
    pub last_date: Option<String>,
    pub last_close_paise: Option<i64>,
    pub previous_close_paise: Option<i64>,
    pub return_pct: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionStatus {
    Advanced,
    Declined,
    Unchanged,
    Missing,
    Stale,
    NoBaseline,
}

impl fmt::Display for SessionStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Advanced => "advanced",
            Self::Declined => "declined",
            Self::Unchanged => "unchanged",
            Self::Missing => "missing",
            Self::Stale => "stale",
            Self::NoBaseline => "no_baseline",
        })
    }
}

struct Assignment {
    effective_on: String,
    published_on: String,
    sector: String,
    source: String,
}

fn assignments(path: &Path, as_of: &str) -> Result<BTreeMap<String, Assignment>> {
    let mut map = BTreeMap::<String, Assignment>::new();
    let mut seen = HashSet::new();
    input::read(
        path,
        HEADER,
        |[symbol, effective_on, published_on, sector, source]| {
            let symbol = normalize_instrument(&symbol)?;
            validate_date(&effective_on).context("invalid effective_on")?;
            validate_date(&published_on).context("invalid published_on")?;
            input::label(&sector, 96).context("invalid sector")?;
            input::label(&source, 256).context("invalid source")?;
            ensure!(
                seen.insert((symbol.clone(), effective_on.clone(), published_on.clone())),
                "ambiguous sector assignment"
            );
            if effective_on.as_str() > as_of || published_on.as_str() > as_of {
                return Ok(());
            }
            if map.get(&symbol).is_some_and(|old| {
                (&old.effective_on, &old.published_on) > (&effective_on, &published_on)
            }) {
                return Ok(());
            }
            map.insert(
                symbol,
                Assignment {
                    effective_on,
                    published_on,
                    sector,
                    source,
                },
            );
            Ok(())
        },
    )?;
    // Explicit removal supersedes a prior classification. Never infer removal
    // from the absence of a bar or from a missing sector in another row.
    map.retain(|_, record| record.sector != "-");
    Ok(map)
}

#[derive(Default)]
struct History<'a> {
    current: Option<&'a Bar>,
    prior: Option<&'a Bar>,
}

/// Compare exactly as_of with the greatest earlier observed date across the
/// selected universe. Never substitute a different baseline for one member.
/// Unsorted input is accepted; duplicate instrument/date prices are not.
pub fn overview(bars: &[Bar], sectors_path: impl AsRef<Path>, as_of: &str) -> Result<Overview> {
    validate_date(as_of)?;
    ensure!(bars.len() <= MAX_BARS, "overview exceeds 1000000 bars");
    let sectors = assignments(sectors_path.as_ref(), as_of)?;
    let mut history = BTreeMap::<&str, History<'_>>::new();
    let mut unmapped = BTreeSet::new();
    let mut seen = HashSet::new();
    let mut previous_session = None;
    for bar in bars {
        bar.validate()?;
        ensure!(
            seen.insert((&bar.instrument, &bar.date)),
            "duplicate instrument/date"
        );
        let date = bar.date.as_str();
        if date > as_of {
            continue;
        }
        if !sectors.contains_key(&bar.instrument) {
            unmapped.insert(&bar.instrument);
            ensure!(unmapped.len() <= 50_000, "too many unmapped instruments");
            continue;
        }
        let series = history.entry(&bar.instrument).or_default();
        if date == as_of {
            series.current = Some(bar);
        } else if series.prior.is_none_or(|old| old.date < bar.date) {
            series.prior = Some(bar);
            previous_session = previous_session.max(Some(date));
        }
    }
    let mut rows: Vec<_> = sectors
        .into_iter()
        .map(|(instrument, mapping)| {
            let series = history.remove(instrument.as_str()).unwrap_or_default();
            observation(instrument, mapping, series, previous_session)
        })
        .collect();
    rows.sort_unstable_by(|a, b| rank_order(a, b).then_with(|| a.instrument.cmp(&b.instrument)));
    for i in 0..rows.len() {
        if rows[i].return_pct.is_none() {
            break;
        }
        rows[i].rank = if i > 0 && rank_order(&rows[i - 1], &rows[i]) == Ordering::Equal {
            rows[i - 1].rank
        } else {
            Some(i + 1)
        };
    }

    let mut groups = BTreeMap::<&str, Vec<&Row>>::new();
    for row in &rows {
        groups.entry(&row.sector).or_default().push(row);
    }
    let sectors = groups
        .into_iter()
        .map(|(sector, members)| Sector {
            sector: sector.to_owned(),
            breadth: summarize(members),
        })
        .collect();
    Ok(Overview {
        as_of: as_of.to_owned(),
        previous_session: previous_session.map(str::to_owned),
        breadth: summarize(&rows),
        sectors,
        rows,
        unmapped: unmapped.into_iter().cloned().collect(),
        notes: vec![
            "Local mapped instruments only; previous session is observed, not an exchange calendar.".into(),
            "Returns use only closes on both dates, equally weighted. No stale prices are carried forward.".into(),
            "Prices are as supplied. Splits and other corporate actions can distort returns; no adjustments are applied.".into(),
        ],
    })
}

fn observation(instrument: String, a: Assignment, h: History<'_>, previous: Option<&str>) -> Row {
    let last = h.current.or(h.prior);
    let baseline = h.prior.filter(|bar| Some(bar.date.as_str()) == previous);
    let (status, return_pct) = match (h.current, baseline) {
        (None, _) if last.is_none() => (SessionStatus::Missing, None),
        (None, _) => (SessionStatus::Stale, None),
        (Some(_), None) => (SessionStatus::NoBaseline, None),
        (Some(now), Some(before)) => {
            // Both closes are positive i64 values, so their difference fits.
            let delta = now.close_paise - before.close_paise;
            let status = match delta.cmp(&0) {
                Ordering::Greater => SessionStatus::Advanced,
                Ordering::Less => SessionStatus::Declined,
                Ordering::Equal => SessionStatus::Unchanged,
            };
            (
                status,
                Some(100.0 * delta as f64 / before.close_paise as f64),
            )
        }
    };
    Row {
        rank: None,
        instrument,
        sector: a.sector,
        effective_on: a.effective_on,
        published_on: a.published_on,
        source: a.source,
        status,
        last_date: last.map(|b| b.date.clone()),
        last_close_paise: last.map(|b| b.close_paise),
        previous_close_paise: baseline.map(|b| b.close_paise),
        return_pct,
    }
}

// Products of two positive i64 closes fit i128. Compare exact ratios instead
// of ranking rounded percentages, notably for large, nearly identical values.
fn rank_order(a: &Row, b: &Row) -> Ordering {
    let prices = |r: &Row| {
        r.return_pct?;
        r.last_close_paise.zip(r.previous_close_paise)
    };
    match (prices(a), prices(b)) {
        (Some((ac, ap)), Some((bc, bp))) => {
            (i128::from(bc) * i128::from(ap)).cmp(&(i128::from(ac) * i128::from(bp)))
        }
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

fn summarize<'a>(rows: impl IntoIterator<Item = &'a Row>) -> Breadth {
    let mut summary = Breadth::default();
    let mut sum = 0.0;
    for row in rows {
        summary.total += 1;
        match row.status {
            SessionStatus::Advanced => summary.advanced += 1,
            SessionStatus::Declined => summary.declined += 1,
            SessionStatus::Unchanged => summary.unchanged += 1,
            SessionStatus::Missing => summary.missing += 1,
            SessionStatus::Stale => summary.stale += 1,
            SessionStatus::NoBaseline => summary.no_baseline += 1,
        }
        if let Some(value) = row.return_pct {
            sum += value;
        }
    }
    let n = summary.compared();
    if n > 0 {
        summary.equal_weight_return_pct = Some(sum / n as f64);
    }
    summary
}
