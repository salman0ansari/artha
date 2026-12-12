//! Dated leaderboards over the same universe and price pairs as breadth.
//! No separate "latest" lookup, currency conversion or inferred market cap.
use crate::{Breadth, Row, Sector, overview};
use anyhow::{Context, Result, ensure};
use artha_domain::Bar;
use serde::Serialize;
use std::{cmp::Reverse, collections::HashMap, path::Path};

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Movers {
    pub as_of: String,
    pub previous_session: Option<String>,
    /// Maximum number of entries in each leaderboard, not a filter on breadth.
    pub limit: usize,
    pub breadth: Breadth,
    pub gainers: Vec<Mover>,
    pub losers: Vec<Mover>,
    pub active: Vec<Mover>,
    /// Equal-area sector cells in label order. Color by signed
    /// `breadth.equal_weight_return_pct`; null is unobserved, never neutral.
    pub heatmap: Vec<Sector>,
    /// All mapped members without a valid common price pair, with reason.
    pub unavailable: Vec<Row>,
    pub unmapped: Vec<String>,
    pub notes: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Mover {
    /// Competition rank within this list (1, 1, 3). Ties sort by canonical key.
    pub rank: usize,
    pub instrument: String,
    pub sector: String,
    pub close_paise: i64,
    pub previous_close_paise: i64,
    pub return_pct: f64,
    /// Observed share volume on `as_of`, not rupee turnover or market cap.
    pub volume: u64,
}

/// The overview's exact integer-ratio rank is an order key, including ties.
/// Do not compare rounded percentages or reverse the order of tied symbols.
fn leaders<K: Ord>(rows: &[Mover], limit: usize, key: impl Fn(&Mover) -> Option<K>) -> Vec<Mover> {
    let mut sorted: Vec<_> = rows
        .iter()
        .filter_map(|row| Some((key(row)?, row)))
        .collect();
    sorted
        .sort_unstable_by(|(a, x), (b, y)| a.cmp(b).then_with(|| x.instrument.cmp(&y.instrument)));
    let mut rank = 0;
    sorted
        .iter()
        .take(limit)
        .enumerate()
        .map(|(i, (k, row))| {
            if i == 0 || sorted[i - 1].0 != *k {
                rank = i + 1;
            }
            Mover {
                rank,
                ..(*row).clone()
            }
        })
        .collect()
}

/// Rank active mapped NSE/BSE instruments at one explicit daily cutoff.
/// Requires the same two dates for all three lists, including activity. Only
/// positive observed volumes qualify as active; flats can still be active.
/// Limit each list to 1..=100 rows, even across a tie at its boundary.
pub fn movers(
    bars: &[Bar],
    sectors_path: impl AsRef<Path>,
    as_of: &str,
    limit: usize,
) -> Result<Movers> {
    ensure!((1..=100).contains(&limit), "movers limit must be 1..=100");
    let mut report = overview(bars, sectors_path, as_of)?;
    // overview validated every bar and rejected duplicates, so the join is
    // one-to-one and cannot silently overwrite a competing volume observation.
    let volumes: HashMap<_, _> = bars
        .iter()
        .filter(|bar| bar.date == as_of)
        .map(|bar| (bar.instrument.as_str(), bar.volume))
        .collect();
    let mut rows = Vec::with_capacity(report.breadth.compared());
    let mut unavailable = Vec::new();
    for row in report.rows {
        let Some(rank) = row.rank else {
            unavailable.push(row);
            continue;
        };
        rows.push(Mover {
            rank,
            volume: *volumes
                .get(row.instrument.as_str())
                .context("ranked bar missing session volume")?,
            instrument: row.instrument,
            sector: row.sector,
            close_paise: row.last_close_paise.context("missing ranked close")?,
            previous_close_paise: row
                .previous_close_paise
                .context("missing ranked baseline")?,
            return_pct: row.return_pct.context("missing ranked return")?,
        });
    }
    report.notes.push(
        "Gainers and losers exclude flats. Activity ranks positive share volume on the selected date, only for comparable instruments.".into(),
    );
    report.notes.push(
        "Sector cells have equal area; color by signed equal-weight return. Missing returns are unavailable, not flat. No market-cap weights.".into(),
    );
    Ok(Movers {
        as_of: report.as_of,
        previous_session: report.previous_session,
        limit,
        breadth: report.breadth,
        gainers: leaders(&rows, limit, |r| {
            (r.close_paise > r.previous_close_paise).then_some(r.rank)
        }),
        losers: leaders(&rows, limit, |r| {
            (r.close_paise < r.previous_close_paise).then_some(Reverse(r.rank))
        }),
        active: leaders(&rows, limit, |r| {
            (r.volume > 0).then_some(Reverse(r.volume))
        }),
        heatmap: report.sectors,
        unavailable,
        unmapped: report.unmapped,
        notes: report.notes,
    })
}
