//! Private, local SQLite workspace. No downloads or automatic demo rows.
//! All imports commit or roll back as a unit, including source associations.
mod coverage;
mod csv;
mod demo;
mod simulation;

use anyhow::{Context, Result, bail, ensure};
use artha_domain::{Bar, normalize_instrument, validate_date};
use directories::BaseDirs;
use rusqlite::{Connection, OpenFlags, Params, Row, Transaction, TransactionBehavior, params};
use serde::Serialize;
use std::{
    env,
    fs::{self, File, OpenOptions},
    io::Read,
    path::{Path, PathBuf},
    time::Duration,
};

const NO_CUTOFF: &str = "9999-12-31";
pub const DEMO_SOURCE: &str = "Synthetic demo";
pub use coverage::{CoverageStatus, InstrumentCoverage, MAX_COVERAGE_ROWS, MarketCoverage};
pub use csv::CSV_HEADER;
pub use simulation::{
    NSE_UDIFF_RESEARCH_PREFIX, ObservationSpan, ReplayCoverage, ReplayInput, SimulationClose,
};

/// Merely resolving the path never writes to disk.
pub fn default_path() -> Result<PathBuf> {
    if let Some(path) = env::var_os("ARTHA_DB") {
        ensure!(!path.is_empty(), "ARTHA_DB is empty");
        return Ok(PathBuf::from(path));
    }
    Ok(BaseDirs::new()
        .context("no local data directory; set ARTHA_DB")?
        .data_local_dir()
        .join("artha")
        .join("market.sqlite3"))
}

#[derive(Clone, Copy, Default, Debug, Eq, PartialEq, Serialize)]
pub struct ImportReport {
    pub inserted: usize,
    pub duplicates: usize,
}

pub struct Database {
    db: Connection,
}

fn check_filename(path: &Path) -> Result<()> {
    ensure!(
        path.file_name().is_some()
            && path != Path::new(":memory:")
            && !path.as_os_str().as_encoded_bytes().starts_with(b"file:"),
        "expected a workspace filename"
    );
    Ok(())
}

fn check_existing_file(path: &Path) -> Result<()> {
    let metadata = fs::symlink_metadata(path)?;
    ensure!(metadata.is_file(), "expected a regular workspace file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(metadata.nlink() == 1, "workspace must not be hard-linked");
    }
    Ok(())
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

impl Database {
    /// A real file, never a URI or a silent in-memory fallback. No permissions
    /// of pre-existing files or directories are changed.
    pub fn open(path: impl AsRef<Path>) -> Result<Self> {
        let path = path.as_ref();
        check_filename(path)?;
        let mut options = OpenOptions::new();
        options.create_new(true).write(true);
        let mut dirs = fs::DirBuilder::new();
        dirs.recursive(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
            options.mode(0o600);
            dirs.mode(0o700);
        }
        if let Some(parent) = path.parent().filter(|p| !p.as_os_str().is_empty()) {
            dirs.create(parent)?;
        }
        match options.open(path) {
            Ok(_) => (),
            Err(err) if err.kind() == std::io::ErrorKind::AlreadyExists => {
                check_existing_file(path)?;
            }
            Err(err) => return Err(err.into()),
        }
        let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
            | OpenFlags::SQLITE_OPEN_NO_MUTEX
            | OpenFlags::SQLITE_OPEN_NOFOLLOW;
        Self::initialize(Connection::open_with_flags(path, flags)?)
    }

    /// Open an existing rollback-journal workspace for inspection. Unlike
    /// `open`, this never creates or initializes a missing or empty database.
    pub fn open_read_only(path: impl AsRef<Path>) -> Result<Self> {
        let mut db = read_only_workspace(path.as_ref())?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Deferred)?;
        ensure!(
            !Self::needs_schema(&tx)?,
            "uninitialized historical workspace"
        );
        tx.commit()?;
        Ok(Self { db })
    }

    pub fn memory() -> Result<Self> {
        Self::initialize(Connection::open_in_memory()?)
    }

    fn initialize(mut db: Connection) -> Result<Self> {
        db.busy_timeout(Duration::from_secs(4))?;
        db.execute_batch(
            "PRAGMA trusted_schema=OFF; PRAGMA foreign_keys=ON; PRAGMA synchronous=FULL;",
        )?;
        let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
        if Self::needs_schema(&tx)? {
            tx.execute_batch(include_str!("schema.sql"))?;
        }
        tx.commit()?;
        Ok(Self { db })
    }

    // Shared by normal initialization and read-only inspection. Only the
    // former can initialize an empty database.
    fn needs_schema(tx: &Transaction<'_>) -> Result<bool> {
        let app: i64 = tx.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        match (app, version) {
            (0, 0) => {
                let empty: bool =
                    tx.query_row("SELECT NOT EXISTS(SELECT 1 FROM sqlite_schema)", [], |r| {
                        r.get(0)
                    })?;
                ensure!(empty, "not an empty or recognized Artha workspace");
                return Ok(true);
            }
            (0x41525448, 1) => {
                // A version tag alone is not enough to adopt a partial DB.
                // Refuse missing tables or columns; never repair in place.
                let count: i64 = tx.query_row(
                    "SELECT count(*) FROM pragma_table_list
                     WHERE schema='main' AND type='table' AND wr=1 AND strict=1
                     AND name IN ('bars','bar_sources','watchlists','watch_members')",
                    [],
                    |r| r.get(0),
                )?;
                ensure!(count == 4, "incomplete Artha workspace schema");
                tx.prepare(
                    "SELECT b.instrument,b.date,b.open_paise,b.high_paise,b.low_paise,
                            b.close_paise,b.volume,s.instrument,s.date,s.source,
                            w.name,m.name,m.instrument
                     FROM bars b, bar_sources s, watchlists w, watch_members m LIMIT 0",
                )
                .context("unexpected Artha workspace columns")?;
            }
            (0x41525448, _) => bail!("unsupported Artha workspace schema version"),
            _ => bail!("not an Artha workspace"),
        }
        Ok(false)
    }

    /// Strict CSV; the first row must be CSV_HEADER. Never infers a source.
    /// Limit: 128 MiB total, 16 KiB per physical line, 1,000,000 data rows.
    pub fn import_csv(&self, reader: impl Read) -> Result<ImportReport> {
        self.import(csv::records(reader)?, false)
    }

    /// For already validated native source adapters. Prices are checked again
    /// at the storage boundary, including strict instrument normalization.
    pub fn import_bars(&self, bars: &[Bar], source: &str) -> Result<ImportReport> {
        self.import(
            bars.iter().cloned().map(|bar| Ok((bar, source.to_owned()))),
            false,
        )
    }

    pub fn load_demo(&self) -> Result<ImportReport> {
        self.import(
            demo::bars()
                .into_iter()
                .map(|bar| Ok((bar, DEMO_SOURCE.to_owned()))),
            true,
        )
    }

    fn import(
        &self,
        rows: impl IntoIterator<Item = Result<(Bar, String)>>,
        demo: bool,
    ) -> Result<ImportReport> {
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        // A workspace can never acquire both demo and imported data through this API.
        let first: Option<String> =
            tx.query_row("SELECT (SELECT source FROM bar_sources LIMIT 1)", [], |r| {
                r.get(0)
            })?;
        ensure!(
            first.is_none_or(|s| (s == DEMO_SOURCE) == demo),
            "use separate workspaces for synthetic and imported data"
        );
        let mut report = ImportReport::default();
        {
            let mut insert = tx.prepare(
                "INSERT INTO bars(
                    instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                 ) VALUES(?1,?2,?3,?4,?5,?6,?7) ON CONFLICT(instrument,date) DO NOTHING",
            )?;
            let mut fetch = tx.prepare(
                "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                 FROM bars WHERE instrument=?1 AND date=?2",
            )?;
            let mut link = tx.prepare(
                "INSERT INTO bar_sources(instrument,date,source) VALUES(?1,?2,?3)
                 ON CONFLICT(instrument,date,source) DO NOTHING",
            )?;
            for (idx, row) in rows.into_iter().enumerate() {
                let line = idx + 1;
                let (bar, source) = row.with_context(|| format!("data row {line}"))?;
                bar.validate().with_context(|| format!("data row {line}"))?;
                let source = label(&source, 256)
                    .with_context(|| format!("invalid source at data row {line}"))?;
                ensure!(
                    demo || !source.eq_ignore_ascii_case(DEMO_SOURCE),
                    "reserved synthetic source at data row {line}"
                );
                let key = params![bar.instrument, bar.date];
                if insert.execute(params![
                    bar.instrument,
                    bar.date,
                    bar.open_paise,
                    bar.high_paise,
                    bar.low_paise,
                    bar.close_paise,
                    i64::try_from(bar.volume)?
                ])? == 1
                {
                    report.inserted += 1;
                } else {
                    ensure!(
                        fetch.query_row(key, read_bar)? == bar,
                        "conflicting OHLCV at data row {line}: {} {}",
                        bar.instrument,
                        bar.date
                    );
                    report.duplicates += 1;
                }
                link.execute(params![bar.instrument, bar.date, source])?;
            }
        }
        ensure!(
            report.inserted + report.duplicates > 0,
            "no data rows to import"
        );
        tx.commit()?;
        Ok(report)
    }

    pub fn instruments(&self) -> Result<Vec<String>> {
        self.strings(
            "SELECT DISTINCT instrument FROM bars ORDER BY instrument",
            [],
        )
    }

    pub fn bars(&self, symbol: &str) -> Result<Vec<Bar>> {
        let symbol = normalize_instrument(symbol)?;
        let mut stmt = self.db.prepare(
            "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
             FROM bars WHERE instrument=?1 ORDER BY date",
        )?;
        stmt.query_and_then([symbol], checked_bar)?.collect()
    }

    /// Read no more than two exact closes per requested instrument from one
    /// SQLite snapshot. No stale fallback; missing endpoints stay missing.
    pub fn endpoint_bars(
        &self,
        instruments: &[String],
        from: &str,
        through: &str,
    ) -> Result<Vec<Bar>> {
        validate_date(from)?;
        validate_date(through)?;
        ensure!(from < through, "comparison start must precede end");
        ensure!(
            (1..=257).contains(&instruments.len()),
            "expected 1 to 257 instruments"
        );
        let mut ids = std::collections::BTreeSet::new();
        for id in instruments {
            ensure!(
                ids.insert(normalize_instrument(id)?),
                "duplicate instrument"
            );
        }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
        let mut bars = Vec::with_capacity(ids.len() * 2);
        {
            let mut stmt = tx.prepare(
                "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                 FROM bars WHERE instrument=?1 AND date IN (?2, ?3) ORDER BY date",
            )?;
            for id in ids {
                for row in stmt.query_and_then(params![id, from, through], checked_bar)? {
                    bars.push(row?);
                }
            }
        }
        tx.commit()?;
        Ok(bars)
    }

    /// At most the last `limit` observations, in ascending trading-date order.
    /// Read the tail of the primary key instead of loading years of history.
    pub fn recent_bars(&self, symbol: &str, limit: usize) -> Result<Vec<Bar>> {
        let symbol = normalize_instrument(symbol)?;
        let limit = i64::try_from(limit).unwrap_or(i64::MAX);
        let mut stmt = self.db.prepare(
            "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
             FROM bars WHERE instrument=?1 ORDER BY date DESC LIMIT ?2",
        )?;
        let mut bars = stmt
            .query_and_then(params![symbol, limit], checked_bar)?
            .collect::<Result<Vec<_>>>()?;
        bars.reverse();
        Ok(bars)
    }

    /// Visit nonempty histories in instrument order, each oldest first.
    /// One SQLite snapshot, one ordered scan, at most one history plus one
    /// lookahead bar buffered. Keep the callback short and read-only.
    pub fn for_each_history(&self, visit: impl FnMut(&[Bar]) -> Result<()>) -> Result<()> {
        self.for_each_history_through(None, visit)
    }

    /// Like `for_each_history`, optionally restricted to observations dated
    /// on or before the cutoff. Exclude future rows before decoding prices;
    /// a symbol without a qualifying observation does not visit the callback.
    pub fn for_each_history_through(
        &self,
        cutoff: Option<&str>,
        visit: impl FnMut(&[Bar]) -> Result<()>,
    ) -> Result<()> {
        self.for_each_scoped_history(cutoff, None, visit)
    }

    /// Restrict histories to an optional watchlist in the same read snapshot.
    /// The cutoff applies to bars only, not membership. An empty list visits
    /// nothing; an unknown list is an error. Never fill in missing sessions.
    pub fn for_each_scoped_history(
        &self,
        cutoff: Option<&str>,
        watchlist: Option<&str>,
        visit: impl FnMut(&[Bar]) -> Result<()>,
    ) -> Result<()> {
        self.visit_scoped_history(cutoff, watchlist, None, visit)
    }

    /// As in `for_each_scoped_history`, with the watchlist's current member
    /// count, including unpriced symbols. Read it in the same transaction as
    /// the bars so a concurrent edit cannot make an empty list look unpriced.
    pub fn for_each_watchlist_history(
        &self,
        cutoff: Option<&str>,
        watchlist: &str,
        visit: impl FnMut(&[Bar]) -> Result<()>,
    ) -> Result<usize> {
        let mut members = 0;
        self.visit_scoped_history(cutoff, Some(watchlist), Some(&mut members), visit)?;
        Ok(members)
    }

    fn visit_scoped_history(
        &self,
        cutoff: Option<&str>,
        watchlist: Option<&str>,
        members: Option<&mut usize>,
        mut visit: impl FnMut(&[Bar]) -> Result<()>,
    ) -> Result<()> {
        if let Some(date) = cutoff {
            validate_date(date)?;
        }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Deferred)?;
        {
            let mut stmt;
            let mut rows = if let Some(name) = watchlist {
                let name = existing_watchlist(&tx, name)?;
                if let Some(members) = members {
                    let count: i64 = tx.query_row(
                        "SELECT count(*) FROM watch_members WHERE name=?1",
                        [name],
                        |row| row.get(0),
                    )?;
                    *members = usize::try_from(count)?;
                }
                // Keep members outermost. Their (name,instrument) key and
                // bars' (instrument,date) key stream results without sorting.
                stmt = tx.prepare(
                    "SELECT b.instrument,b.date,b.open_paise,b.high_paise,b.low_paise,b.close_paise,b.volume
                     FROM watch_members AS m CROSS JOIN bars AS b
                       ON b.instrument = m.instrument AND b.date <= ?2
                     WHERE m.name = ?1 ORDER BY m.instrument,b.date",
                )?;
                stmt.query(params![name, cutoff.unwrap_or(NO_CUTOFF)])?
            } else {
                stmt = tx.prepare(
                    "SELECT instrument,date,open_paise,high_paise,low_paise,close_paise,volume
                     FROM bars WHERE ?1 IS NULL OR date <= ?1 ORDER BY instrument,date",
                )?;
                stmt.query([cutoff])?
            };
            let mut history: Vec<Bar> = Vec::new();
            while let Some(row) = rows.next()? {
                let bar = checked_bar(row)?;
                if history
                    .last()
                    .is_some_and(|b| b.instrument != bar.instrument)
                {
                    visit(&history)?;
                    history.clear();
                }
                history.push(bar);
            }
            if !history.is_empty() {
                visit(&history)?;
            }
        }
        tx.commit()?;
        Ok(())
    }

    pub fn sources(&self, symbol: &str) -> Result<Vec<String>> {
        self.strings(
            "SELECT DISTINCT source FROM bar_sources WHERE instrument=?1 ORDER BY source",
            [normalize_instrument(symbol)?],
        )
    }

    pub fn bar_sources(&self, symbol: &str, date: &str) -> Result<Vec<String>> {
        validate_date(date)?;
        self.strings(
            "SELECT source FROM bar_sources WHERE instrument=?1 AND date=?2 ORDER BY source",
            params![normalize_instrument(symbol)?, date],
        )
    }

    pub fn watchlists(&self) -> Result<Vec<String>> {
        self.strings("SELECT name FROM watchlists ORDER BY name", [])
    }

    pub fn watchlist(&self, name: &str) -> Result<Vec<String>> {
        self.strings(
            "SELECT instrument FROM watch_members WHERE name=?1 ORDER BY instrument",
            [label(name, 64)?],
        )
    }

    pub fn watch_add(&self, name: &str, symbol: &str) -> Result<bool> {
        let name = label(name, 64)?;
        let key = normalize_instrument(symbol)?;
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO watchlists(name) VALUES(?1) ON CONFLICT DO NOTHING",
            [name],
        )?;
        let changed = tx.execute(
            "INSERT INTO watch_members(name,instrument) VALUES(?1,?2)
            ON CONFLICT DO NOTHING",
            params![name, key],
        )?;
        tx.commit()?;
        Ok(changed == 1)
    }

    pub fn watch_remove(&self, name: &str, symbol: &str) -> Result<bool> {
        let changed = self.db.execute(
            "DELETE FROM watch_members WHERE name=?1 AND instrument=?2",
            params![label(name, 64)?, normalize_instrument(symbol)?],
        )?;
        Ok(changed == 1)
    }

    fn strings(&self, sql: &str, args: impl Params) -> Result<Vec<String>> {
        let mut stmt = self.db.prepare(sql)?;
        let rows = stmt.query_map(args, |r| r.get(0))?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn existing_watchlist<'a>(tx: &Transaction<'_>, name: &'a str) -> Result<&'a str> {
    let name = label(name, 64)?;
    let exists = tx.query_row(
        "SELECT EXISTS(SELECT 1 FROM watchlists WHERE name = ?1)",
        [name],
        |row| row.get::<_, bool>(0),
    )?;
    ensure!(exists, "unknown watchlist");
    Ok(name)
}

fn label(input: &str, limit: usize) -> Result<&str> {
    let text = input.trim();
    ensure!(
        !text.is_empty() && text.len() <= limit && !input.chars().any(char::is_control),
        "label must be printable and 1–{limit} bytes"
    );
    Ok(text)
}

fn read_bar(row: &Row<'_>) -> rusqlite::Result<Bar> {
    let volume: i64 = row.get(6)?;
    Ok(Bar {
        instrument: row.get(0)?,
        date: row.get(1)?,
        open_paise: row.get(2)?,
        high_paise: row.get(3)?,
        low_paise: row.get(4)?,
        close_paise: row.get(5)?,
        volume: u64::try_from(volume)
            .map_err(|_| rusqlite::Error::IntegralValueOutOfRange(6, volume))?,
    })
}

fn checked_bar(row: &Row<'_>) -> Result<Bar> {
    let bar = read_bar(row)?;
    bar.validate()?;
    Ok(bar)
}
