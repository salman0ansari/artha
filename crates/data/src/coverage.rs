//! Coverage is measured against the latest date actually stored in the
//! workspace. It does not use a clock, infer holidays, or claim live quotes.
use super::{Database, label};
use anyhow::{Result, ensure};
use artha_domain::validate_date;
use rusqlite::{Transaction, TransactionBehavior, params};
use serde::Serialize;

pub const MAX_COVERAGE_ROWS: u16 = 1_000;
const MAX_LATEST_SOURCES: usize = 16;
const NO_CUTOFF: &str = "9999-12-31";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CoverageStatus {
    MissingHistory,
    BehindLatestStoredSession,
    AtLatestStoredSession,
}

impl CoverageStatus {
    pub const fn label(self) -> &'static str {
        match self {
            Self::MissingHistory => "no history",
            Self::BehindLatestStoredSession => "behind stored session",
            Self::AtLatestStoredSession => "at stored session",
        }
    }
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct InstrumentCoverage {
    pub instrument: String,
    pub first_observation: Option<String>,
    pub last_observation: Option<String>,
    pub sessions: u64,
    pub status: CoverageStatus,
    pub latest_sources: Vec<String>,
    pub latest_sources_truncated: bool,
}

#[derive(Clone, Debug, Eq, PartialEq, Serialize)]
pub struct MarketCoverage {
    /// Inclusive optional upper bound, as supplied by the caller.
    pub as_of: Option<String>,
    pub watchlist: Option<String>,
    /// Reference across the *workspace*, even if a watchlist is selected.
    pub latest_stored_session: Option<String>,
    pub first_scoped_observation: Option<String>,
    pub last_scoped_observation: Option<String>,
    pub instruments: u64,
    pub sessions: u64,
    pub at_latest_stored_session: u64,
    pub behind_latest_stored_session: u64,
    pub missing_history: u64,
    pub rows: Vec<InstrumentCoverage>,
}

// Positions are shared by both queries: cutoff (?1), optional watchlist
// name (?2), workspace reference date (?3), and, for detail, row limit (?4).
const MARKET_COVERAGE: &str = "
WITH covered AS (
  SELECT instrument, min(date) AS first_day, max(date) AS last_day, count(*) AS sessions
  FROM bars WHERE date <= ?1
  GROUP BY instrument
)
";

// Start from the watchlist's primary-key prefix, then range-seek each
// member in bars' (instrument, date) key. Keeping the date bound in the
// JOIN preserves members whose first observation is after the cutoff.
const WATCHLIST_COVERAGE: &str = "
WITH covered AS (
  SELECT member.instrument, min(bar.date) AS first_day, max(bar.date) AS last_day,
         count(bar.date) AS sessions
  FROM watch_members AS member
  LEFT JOIN bars AS bar ON bar.instrument = member.instrument AND bar.date <= ?1
  WHERE member.name = ?2
  GROUP BY member.instrument
)
";

impl Database {
    /// A consistent, bounded report; only the shown rows get source details.
    ///
    /// Future observations do not influence a historical cutoff. A watchlist
    /// member without any data is visible; a nonexistent watchlist is an error.
    pub fn coverage(
        &self,
        as_of: Option<&str>,
        watchlist: Option<&str>,
        limit: u16,
    ) -> Result<MarketCoverage> {
        ensure!(
            (1..=MAX_COVERAGE_ROWS).contains(&limit),
            "coverage limit must be between 1 and {MAX_COVERAGE_ROWS}"
        );
        if let Some(date) = as_of {
            validate_date(date)?;
        }
        let watchlist = watchlist.map(|name| label(name, 64)).transpose()?;
        let cutoff = as_of.unwrap_or(NO_CUTOFF);
        let covered = if watchlist.is_some() {
            WATCHLIST_COVERAGE
        } else {
            MARKET_COVERAGE
        };
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
        if let Some(name) = watchlist {
            let exists = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM watchlists WHERE name = ?1)",
                [name],
                |row| row.get::<_, bool>(0),
            )?;
            ensure!(exists, "unknown watchlist");
        }
        let latest: Option<String> = tx.query_row(
            "SELECT max(date) FROM bars WHERE date <= ?1",
            [cutoff],
            |r| r.get(0),
        )?;
        let mut result = tx.query_row(
            &format!(
                "{covered}
                 SELECT min(first_day), max(last_day), count(*), coalesce(sum(sessions), 0),
                        count(CASE WHEN last_day = ?3 THEN 1 END),
                        count(CASE WHEN last_day < ?3 THEN 1 END),
                        count(CASE WHEN last_day IS NULL THEN 1 END)
                 FROM covered"
            ),
            params![cutoff, watchlist, latest.as_deref()],
            |r| {
                Ok(MarketCoverage {
                    as_of: as_of.map(str::to_owned),
                    watchlist: watchlist.map(str::to_owned),
                    latest_stored_session: latest.clone(),
                    first_scoped_observation: r.get(0)?,
                    last_scoped_observation: r.get(1)?,
                    instruments: r.get::<_, i64>(2)? as u64,
                    sessions: r.get::<_, i64>(3)? as u64,
                    at_latest_stored_session: r.get::<_, i64>(4)? as u64,
                    behind_latest_stored_session: r.get::<_, i64>(5)? as u64,
                    missing_history: r.get::<_, i64>(6)? as u64,
                    rows: Vec::new(),
                })
            },
        )?;
        {
            let mut query = tx.prepare(&format!(
                "{covered}
                 SELECT instrument, first_day, last_day, sessions FROM covered
                 ORDER BY last_day IS NULL DESC, last_day = ?3, instrument ASC LIMIT ?4"
            ))?;
            let mut sources = tx.prepare(
                "SELECT source FROM bar_sources WHERE instrument = ?1 AND date = ?2
                 ORDER BY source LIMIT ?3",
            )?;
            let rows =
                query.query_map(params![cutoff, watchlist, latest.as_deref(), limit], |r| {
                    let last: Option<String> = r.get(2)?;
                    let status = match last.as_ref() {
                        None => CoverageStatus::MissingHistory,
                        Some(last) if latest.as_ref() == Some(last) => {
                            CoverageStatus::AtLatestStoredSession
                        }
                        Some(_) => CoverageStatus::BehindLatestStoredSession,
                    };
                    Ok(InstrumentCoverage {
                        instrument: r.get(0)?,
                        first_observation: r.get(1)?,
                        last_observation: last,
                        sessions: r.get::<_, i64>(3)? as u64,
                        status,
                        latest_sources: Vec::new(),
                        latest_sources_truncated: false,
                    })
                })?;
            for row in rows {
                let mut row = row?;
                if let Some(last) = &row.last_observation {
                    row.latest_sources = sources
                        .query_map(
                            params![row.instrument, last, (MAX_LATEST_SOURCES + 1) as i64],
                            |r| r.get(0),
                        )?
                        .collect::<rusqlite::Result<_>>()?;
                    row.latest_sources_truncated = row.latest_sources.len() > MAX_LATEST_SOURCES;
                    row.latest_sources.truncate(MAX_LATEST_SOURCES);
                }
                result.rows.push(row);
            }
        }
        tx.commit()?;
        Ok(result)
    }
}
