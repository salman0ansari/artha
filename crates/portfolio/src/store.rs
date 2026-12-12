use super::{Action, Book, Entry, Snapshot, State};
use anyhow::{Context, Result, bail, ensure};
use artha_domain::normalize_instrument;
use rusqlite::{Connection, OpenFlags, Row, Transaction, TransactionBehavior, params};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

/// Append the suffix, don't replace the extension: a.db and a.csv have
/// different ledgers. Resolving a path does not create or inspect any files.
pub fn ledger_path(workspace: impl AsRef<Path>) -> Result<PathBuf> {
    let path = workspace.as_ref();
    ensure!(
        path != Path::new(":memory:"),
        "expected a workspace filename"
    );
    let mut name = path
        .file_name()
        .context("expected a workspace filename")?
        .to_owned();
    name.push(".ledger.sqlite3");
    Ok(path.with_file_name(name))
}

/// A local, unencrypted SQLite journal. Keep its directory private. The
/// market DB is never attached, created or opened by the ledger.
pub struct Ledger {
    db: Connection,
}

impl Ledger {
    /// In-memory only, e.g. for isolated synthetic demos.
    pub fn memory() -> Result<Self> {
        let mut db = Connection::open_in_memory()?;
        initialize(&mut db)?;
        Ok(Self { db })
    }

    /// Open the ledger beside a workspace. A new journal is initialized
    /// privately and published without replacement. Never adopt existing
    /// empty files, unrecognized databases or other ledger versions.
    pub fn open_for(workspace: impl AsRef<Path>) -> Result<Self> {
        let path = checked_path(workspace.as_ref())?;
        if metadata(&path)?.is_none() {
            create_new(&path)?;
        }
        check_private(&fs::symlink_metadata(&path)?)?;
        let db = open_existing(&path, OpenFlags::SQLITE_OPEN_READ_WRITE)?;
        check_identity(&db)?;
        Ok(Self { db })
    }

    /// Inspect an existing journal without creating the workspace, directory,
    /// ledger or any initial entries. Missing is distinct from an invalid file.
    /// The connection itself is read-only, not just the caller's UI.
    pub fn existing_for(workspace: impl AsRef<Path>) -> Result<Option<Self>> {
        let path = checked_path(workspace.as_ref())?;
        let Some(meta) = metadata(&path)? else {
            return Ok(None);
        };
        check_private(&meta)?;
        let db = open_existing(&path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
        ensure!(
            db.is_readonly(rusqlite::MAIN_DB)?,
            "expected a read-only ledger"
        );
        check_identity(&db)?;
        Ok(Some(Self { db }))
    }

    /// Append one event. The write lock is taken *before* computing
    /// available cash, shares and sequence, including across CLI processes.
    pub fn post(&self, book: Book, date: &str, mut action: Action) -> Result<Entry> {
        ensure!(
            !self.db.is_readonly(rusqlite::MAIN_DB)?,
            "ledger is read-only"
        );
        if let Action::Buy { instrument, .. } | Action::Sell { instrument, .. } = &mut action {
            *instrument = normalize_instrument(instrument)?;
        }
        let tx = Transaction::new_unchecked(&self.db, TransactionBehavior::Immediate)?;
        let mut state = replay(&tx, book, |_| {})?;
        let entry = Entry {
            book,
            sequence: state.sequence.checked_add(1).context("ledger is full")?,
            date: date.to_owned(),
            action,
        };
        state.apply(&entry)?;
        let (kind, amount, instrument, quantity, fees) = match &entry.action {
            Action::Deposit { amount_paise } => ("deposit", *amount_paise, None, None, 0),
            Action::Withdraw { amount_paise } => ("withdraw", *amount_paise, None, None, 0),
            Action::Buy {
                instrument,
                quantity,
                price_paise,
                fees_paise,
            }
            | Action::Sell {
                instrument,
                quantity,
                price_paise,
                fees_paise,
            } => {
                let kind = if matches!(entry.action, Action::Buy { .. }) {
                    "buy"
                } else {
                    "sell"
                };
                (
                    kind,
                    *price_paise,
                    Some(instrument),
                    Some(*quantity),
                    *fees_paise,
                )
            }
        };
        let inserted = tx.execute(
            "INSERT INTO entries(book,sequence,date,kind,paise,instrument,quantity,fees_paise)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)",
            params![
                book.as_str(),
                entry.sequence,
                date,
                kind,
                amount,
                instrument,
                quantity,
                fees
            ],
        )?;
        ensure!(inserted == 1, "entry not recorded");
        tx.commit()?;
        Ok(entry)
    }

    pub fn history(&self, book: Book) -> Result<Vec<Entry>> {
        let mut entries = Vec::new();
        replay(&self.db, book, |entry| entries.push(entry))?;
        Ok(entries)
    }

    pub fn snapshot(&self, book: Book) -> Result<Snapshot> {
        Ok(replay(&self.db, book, |_| {})?.snapshot(book))
    }
}

fn replay(db: &Connection, book: Book, mut visit: impl FnMut(Entry)) -> Result<State> {
    let mut stmt = db.prepare(
        "SELECT sequence,date,kind,paise,instrument,quantity,fees_paise
         FROM entries WHERE book=?1 ORDER BY sequence",
    )?;
    let mut rows = stmt.query([book.as_str()])?;
    let mut state = State::default();
    while let Some(row) = rows.next()? {
        let entry = Entry {
            book,
            sequence: row.get(0)?,
            date: row.get(1)?,
            action: read_action(row)?,
        };
        state
            .apply(&entry)
            .with_context(|| format!("invalid ledger entry {}", entry.sequence))?;
        visit(entry);
    }
    Ok(state)
}

fn read_action(row: &Row<'_>) -> Result<Action> {
    let kind: String = row.get(2)?;
    let amount = row.get(3)?;
    Ok(match kind.as_str() {
        "deposit" => Action::Deposit {
            amount_paise: amount,
        },
        "withdraw" => Action::Withdraw {
            amount_paise: amount,
        },
        "buy" => Action::Buy {
            instrument: row.get(4)?,
            quantity: row.get(5)?,
            price_paise: amount,
            fees_paise: row.get(6)?,
        },
        "sell" => Action::Sell {
            instrument: row.get(4)?,
            quantity: row.get(5)?,
            price_paise: amount,
            fees_paise: row.get(6)?,
        },
        _ => bail!("invalid ledger action"),
    })
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn checked_path(workspace: &Path) -> Result<PathBuf> {
    let path = ledger_path(workspace)?;
    if let Some(meta) = metadata(workspace)? {
        ensure!(meta.is_file(), "expected a regular workspace file");
    }
    Ok(path)
}

fn check_private(meta: &fs::Metadata) -> Result<()> {
    ensure!(meta.is_file(), "expected a regular ledger file");
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            meta.mode() & 0o077 == 0 && meta.nlink() == 1,
            "ledger must be private and not hard-linked"
        );
    }
    Ok(())
}

fn open_existing(path: &Path, access: OpenFlags) -> Result<Connection> {
    let flags = access | OpenFlags::SQLITE_OPEN_NO_MUTEX | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(4))?;
    db.execute_batch("PRAGMA trusted_schema=OFF;")?;
    if access == OpenFlags::SQLITE_OPEN_READ_ONLY {
        db.execute_batch("PRAGMA query_only=ON; PRAGMA temp_store=MEMORY;")?;
    } else {
        db.execute_batch("PRAGMA synchronous=FULL;")?;
    }
    Ok(db)
}

fn check_identity(db: &Connection) -> Result<()> {
    let app: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
    let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
    ensure!(app == 0x41524C47, "not an Artha ledger");
    ensure!(version == 1, "unsupported Artha ledger version");

    // This format has one strict table and three immutability triggers.
    // Check their definitions too: a copied application ID alone is not enough.
    // SQLite retains their CREATE statements without the trailing semicolon.
    const INVALID: &str = "unexpected Artha ledger schema";
    let schema = include_str!("schema.sql").replace("\r\n", "\n");
    let mut stmt = db.prepare(
        "SELECT name,sql FROM main.sqlite_schema WHERE name NOT GLOB 'sqlite_*' ORDER BY name",
    )?;
    let mut rows = stmt.query([])?;
    for expected in ["append_only", "entries", "no_delete", "no_update"] {
        let row = rows.next()?.context(INVALID)?;
        let name: String = row.get(0)?;
        let sql: String = row.get(1)?;
        ensure!(
            name == expected && schema.contains(&(sql.replace("\r\n", "\n") + ";")),
            INVALID
        );
    }
    ensure!(rows.next()?.is_none(), INVALID);
    Ok(())
}

fn initialize(db: &mut Connection) -> Result<()> {
    let tx = db.transaction_with_behavior(TransactionBehavior::Immediate)?;
    tx.execute_batch(include_str!("schema.sql"))?;
    tx.commit()?;
    Ok(())
}

fn create_new(path: &Path) -> Result<()> {
    let dir = path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .unwrap_or(Path::new("."));
    let mut dirs = fs::DirBuilder::new();
    dirs.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        dirs.mode(0o700);
    }
    dirs.create(dir)?;

    // Don't let SQLite attach unrelated files to a newly initialized journal.
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sidecar = path.as_os_str().to_owned();
        sidecar.push(suffix);
        ensure!(
            metadata(Path::new(&sidecar))?.is_none(),
            "unexpected ledger sidecar file"
        );
    }
    // NamedTempFile defaults to 0600 on Unix. Initialize and close all SQLite
    // handles before publishing; another concurrent creator may win the race.
    let file = tempfile::NamedTempFile::new_in(dir)?;
    let mut db = open_existing(file.path(), OpenFlags::SQLITE_OPEN_READ_WRITE)?;
    initialize(&mut db)?;
    db.close().map_err(|(_, e)| e)?;
    match file.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.into()),
    }
}
