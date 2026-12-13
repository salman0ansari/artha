//! One-symbol, read-only inspection. No prices, source labels or signals leave
//! this module. In particular, never return bars to bypass simulation_history.
use super::{Database, checked_bar, restricted};
use crate::{check_existing_file, check_filename, demo};
use anyhow::{Context, Result, ensure};
use artha_domain::{normalize_instrument, validate_date};
use chrono::{Datelike, NaiveDate};
use rusqlite::{Connection, OpenFlags, TransactionBehavior};
use serde::Serialize;
use std::{fs::File, io::Read, path::Path, time::Duration};

pub enum ReplayInput<'a> {
    Demo,
    Workspace(&'a Path),
}

#[derive(Debug, Default, Serialize)]
pub struct ObservationSpan {
    pub rows: usize,
    pub first_date: Option<String>,
    pub last_date: Option<String>,
}

impl ObservationSpan {
    fn observe(&mut self, date: &str) {
        self.rows += 1;
        self.first_date.get_or_insert_with(|| date.to_owned());
        self.last_date = Some(date.to_owned());
    }
}

#[derive(Debug, Serialize)]
pub struct ReplayCoverage {
    pub instrument: String,
    pub available: ObservationSpan,
    pub selected: ObservationSpan,
    pub research_only: bool,
    pub first_possible_decision_date: Option<String>,
    pub first_possible_open_date: Option<String>,
    /// These describe only the outer bounds of a nonempty selection, not gaps
    /// inside the series. There is no assumption of an exchange calendar.
    pub starts_before_history: bool,
    pub ends_after_history: bool,
}

impl ReplayInput<'_> {
    /// Count observed daily records in an inclusive window. minimum_bars
    /// includes the next open, as in Strategy::minimum_bars.
    pub fn coverage(
        self,
        symbol: &str,
        from: Option<&str>,
        through: Option<&str>,
        minimum_bars: usize,
    ) -> Result<ReplayCoverage> {
        let symbol = normalize_instrument(symbol)?;
        ensure!(
            minimum_bars >= 2,
            "expected a decision close and a following open"
        );
        for date in [from, through].into_iter().flatten() {
            validate_date(date)?;
        }
        ensure!(
            from.zip(through).is_none_or(|(a, b)| a <= b),
            "from must be on or before through"
        );
        let mut report = ReplayCoverage {
            instrument: symbol.clone(),
            available: ObservationSpan::default(),
            selected: ObservationSpan::default(),
            research_only: false,
            first_possible_decision_date: None,
            first_possible_open_date: None,
            starts_before_history: false,
            ends_after_history: false,
        };
        match self {
            Self::Demo => {
                for bar in demo::bars()
                    .into_iter()
                    .filter(|bar| bar.instrument == symbol)
                {
                    bar.validate()?;
                    report.observe(&bar.date, from, through, minimum_bars)?;
                }
            }
            Self::Workspace(path) => {
                let mut db = read_only_workspace(path)?;
                let tx = db.transaction_with_behavior(TransactionBehavior::Deferred)?;
                ensure!(
                    !Database::needs_schema(&tx)?,
                    "uninitialized historical workspace"
                );
                // Same snapshot and exact whole-symbol gate as simulation_history:
                // a date filter must never hide a research-only tag.
                report.research_only = restricted(&tx, &symbol, None)?;
                if report.research_only {
                    let mut stmt =
                        tx.prepare("SELECT date FROM bars WHERE instrument=?1 ORDER BY date")?;
                    for row in stmt.query_map([symbol], |r| r.get::<_, String>(0))? {
                        let date = row?;
                        validate_date(&date)?;
                        report.observe(&date, from, through, minimum_bars)?;
                    }
                } else {
                    // Match simulation_history validation even outside the requested
                    // window. Stream the rows instead of retaining the whole series.
                    let mut stmt = tx.prepare(super::HISTORY_QUERY)?;
                    for row in stmt.query_and_then([symbol], checked_bar)? {
                        report.observe(&row?.date, from, through, minimum_bars)?;
                    }
                }
                tx.commit()?;
            }
        }
        if report.selected.rows > 0 {
            if let (Some(start), Some(first)) = (from, &report.available.first_date) {
                report.starts_before_history = has_weekday(start.parse()?, first.parse()?);
            }
            if let (Some(last), Some(end)) = (&report.available.last_date, through) {
                // Convert (last, end] to [last + 1, end + 1). Validated dates
                // are in years 0001..9999, safely inside chrono's range.
                report.ends_after_history = has_weekday(
                    last.parse::<NaiveDate>()?
                        .succ_opt()
                        .context("invalid final date")?,
                    end.parse::<NaiveDate>()?
                        .succ_opt()
                        .context("invalid end date")?,
                );
            }
        }
        Ok(report)
    }
}

impl ReplayCoverage {
    fn observe(
        &mut self,
        date: &str,
        from: Option<&str>,
        through: Option<&str>,
        minimum: usize,
    ) -> Result<()> {
        ensure!(
            self.available
                .last_date
                .as_deref()
                .is_none_or(|last| last < date),
            "expected unique dates in ascending order"
        );
        self.available.observe(date);
        if from.is_some_and(|start| date < start) || through.is_some_and(|end| date > end) {
            return Ok(());
        }
        self.selected.observe(date);
        if !self.research_only {
            if self.selected.rows == minimum - 1 {
                self.first_possible_decision_date = Some(date.to_owned());
            } else if self.selected.rows == minimum {
                self.first_possible_open_date = Some(date.to_owned());
            }
        }
        Ok(())
    }
}

// No more than two consecutive weekend days. Never expand a date range or
// invent a missing session, and always keep actual weekend observations.
fn has_weekday(start: NaiveDate, end_exclusive: NaiveDate) -> bool {
    start
        .iter_days()
        .take(3)
        .take_while(|day| *day < end_exclusive)
        .any(|day| day.weekday().number_from_monday() <= 5)
}

fn read_only_workspace(path: &Path) -> Result<Connection> {
    check_filename(path)?;
    check_existing_file(path).context("expected an existing historical workspace")?;
    // Even a read-only SQLite connection can create WAL sidecars. Reject WAL
    // before opening; immutable mode could ignore newer provenance in the WAL.
    let mut header = [0; 20];
    File::open(path)?
        .read_exact(&mut header)
        .context("empty or truncated historical workspace")?;
    ensure!(
        header[..16] == *b"SQLite format 3\0",
        "not a SQLite workspace"
    );
    ensure!(
        header[18..20] == [1, 1],
        "read-only inspection requires a rollback-journal workspace, not WAL"
    );
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(4))?;
    db.execute_batch("PRAGMA trusted_schema=OFF; PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    ensure!(
        db.is_readonly(rusqlite::MAIN_DB)?,
        "expected a read-only workspace"
    );
    Ok(db)
}
