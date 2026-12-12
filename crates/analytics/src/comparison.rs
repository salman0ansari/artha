//! Same-date price comparisons for a named peer set and one benchmark.
//! No implicit universe, nearest-date lookup, adjustment or synthetic prices.
use anyhow::{Result, ensure};
use artha_domain::{Bar, normalize_instrument, validate_date};
use serde::Serialize;
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashSet},
    fmt,
};

const MAX_PEERS: usize = 256;
const MAX_BARS: usize = 1_000_000;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PeriodComparison {
    pub from: String,
    pub through: String,
    pub benchmark: PeriodReturn,
    /// Number of peers with two closes, regardless of benchmark coverage.
    pub complete: usize,
    /// Complete peers first, in descending return order. Benchmark excluded.
    pub rows: Vec<PeerReturn>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PeerReturn {
    #[serde(flatten)]
    pub observation: PeriodReturn,
    /// Competition ranking of complete peers only: 1, 1, 3.
    pub rank: Option<usize>,
    /// Peer return minus benchmark return, in percentage points.
    pub excess_return_pp: Option<f64>,
    /// Percentage change in the peer / benchmark price ratio.
    pub relative_return_pct: Option<f64>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct PeriodReturn {
    pub instrument: String,
    pub status: EndpointStatus,
    pub start_close_paise: Option<i64>,
    pub end_close_paise: Option<i64>,
    pub return_pct: Option<f64>,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum EndpointStatus {
    Complete,
    MissingStart,
    MissingEnd,
    MissingBoth,
}

impl fmt::Display for EndpointStatus {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Complete => "complete",
            Self::MissingStart => "missing_start",
            Self::MissingEnd => "missing_end",
            Self::MissingBoth => "missing_both",
        })
    }
}

#[derive(Default)]
struct Endpoints {
    start: Option<i64>,
    end: Option<i64>,
}

impl Endpoints {
    fn observation(self, instrument: String) -> PeriodReturn {
        let status = match (self.start, self.end) {
            (Some(_), Some(_)) => EndpointStatus::Complete,
            (None, Some(_)) => EndpointStatus::MissingStart,
            (Some(_), None) => EndpointStatus::MissingEnd,
            (None, None) => EndpointStatus::MissingBoth,
        };
        let return_pct = self.start.zip(self.end).map(|(start, end)| {
            // Subtract in integer paise before converting. Even a one-paisa
            // move between two very large closes remains observable.
            100.0 * (end - start) as f64 / start as f64
        });
        PeriodReturn {
            instrument,
            status,
            start_close_paise: self.start,
            end_close_paise: self.end,
            return_pct,
        }
    }
}

impl PeriodReturn {
    fn prices(&self) -> Option<(i128, i128)> {
        Some((self.start_close_paise?.into(), self.end_close_paise?.into()))
    }

    fn versus(self, benchmark: &Self) -> PeerReturn {
        let relative = self.prices().zip(benchmark.prices()).map(
            |((start, end), (benchmark_start, benchmark_end))| {
                // Positive i64 products and their difference fit in i128.
                // Subtracting two rounded percentage returns could erase the
                // spread. Both measures use the same exact numerator.
                let difference = end * benchmark_start - start * benchmark_end;
                (
                    100.0 * difference as f64 / (start * benchmark_start) as f64,
                    100.0 * difference as f64 / (start * benchmark_end) as f64,
                )
            },
        );
        let (excess_return_pp, relative_return_pct) = relative.unzip();
        PeerReturn {
            observation: self,
            rank: None,
            excess_return_pp,
            relative_return_pct,
        }
    }
}

// Rank exact growth ratios, not their floating-point approximations.
fn order(a: &PeerReturn, b: &PeerReturn) -> Ordering {
    match (a.observation.prices(), b.observation.prices()) {
        (Some((a0, a1)), Some((b0, b1))) => (b1 * a0).cmp(&(a1 * b0)),
        (Some(_), None) => Ordering::Less,
        (None, Some(_)) => Ordering::Greater,
        (None, None) => Ordering::Equal,
    }
}

/// Compare 1–256 distinct peers with one distinct benchmark. Only observations
/// on the two exact ISO trading dates contribute. Input may be unsorted or
/// restricted to those endpoints; all supplied bars must be valid and unique.
/// A missing benchmark close suppresses relative metrics, not peer returns.
pub fn compare_period(
    bars: &[Bar],
    instruments: &[String],
    benchmark: &str,
    from: &str,
    through: &str,
) -> Result<PeriodComparison> {
    validate_date(from)?;
    validate_date(through)?;
    ensure!(from < through, "comparison start must precede end");
    ensure!(
        (1..=MAX_PEERS).contains(&instruments.len()),
        "expected 1 to {MAX_PEERS} peers"
    );
    ensure!(bars.len() <= MAX_BARS, "comparison exceeds {MAX_BARS} bars");

    let benchmark = normalize_instrument(benchmark)?;
    let mut peers = BTreeMap::new();
    for symbol in instruments {
        let key = normalize_instrument(symbol)?;
        ensure!(key != benchmark, "benchmark cannot also be a peer");
        ensure!(
            peers.insert(key, Endpoints::default()).is_none(),
            "duplicate comparison peer"
        );
    }
    let mut reference = Endpoints::default();
    let mut seen = HashSet::new();
    for bar in bars {
        bar.validate()?;
        ensure!(
            seen.insert((&bar.instrument, &bar.date)),
            "duplicate instrument and date"
        );
        let selected = if bar.instrument == benchmark {
            &mut reference
        } else if let Some(peer) = peers.get_mut(&bar.instrument) {
            peer
        } else {
            continue;
        };
        if bar.date == from {
            selected.start = Some(bar.close_paise);
        } else if bar.date == through {
            selected.end = Some(bar.close_paise);
        }
    }

    let benchmark = reference.observation(benchmark);
    let mut rows: Vec<_> = peers
        .into_iter()
        .map(|(name, prices)| prices.observation(name).versus(&benchmark))
        .collect();
    rows.sort_unstable_by(|a, b| {
        order(a, b).then_with(|| a.observation.instrument.cmp(&b.observation.instrument))
    });
    let complete = rows.partition_point(|row| row.observation.status == EndpointStatus::Complete);
    for i in 0..complete {
        rows[i].rank = if i > 0 && order(&rows[i - 1], &rows[i]) == Ordering::Equal {
            rows[i - 1].rank
        } else {
            Some(i + 1)
        };
    }
    Ok(PeriodComparison {
        from: from.to_owned(),
        through: through.to_owned(),
        benchmark,
        complete,
        rows,
    })
}
