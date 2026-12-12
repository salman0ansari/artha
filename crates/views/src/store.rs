use super::{SavedView, validate_name};
use anyhow::{Context, Result, ensure};
use rusqlite::{Connection, OpenFlags, Row, params};
use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::Duration,
};

// Keep the definition independent of source-file line endings: it is also
// checked on open to reject lookalike tables and changed key collations.
const TABLE: &str = "CREATE TABLE saved_views (\
    name TEXT PRIMARY KEY COLLATE BINARY CHECK(length(name) BETWEEN 1 AND 64), \
    instrument TEXT NOT NULL CHECK(length(instrument) BETWEEN 5 AND 28), \
    sessions INTEGER NOT NULL CHECK(sessions IN (5,20,60,250)), \
    style TEXT NOT NULL CHECK(style IN ('candles','line'))\
    ) STRICT, WITHOUT ROWID";
const APP_ID: i64 = 0x41525657; // ARVW

/// Append a suffix rather than replacing the extension, keeping workspaces
/// with the same stem separate. Does not access either file.
pub fn views_path(workspace: impl AsRef<Path>) -> Result<PathBuf> {
    let path = workspace.as_ref();
    ensure!(
        path != Path::new(":memory:") && !path.as_os_str().as_encoded_bytes().starts_with(b"file:"),
        "expected a local workspace filename"
    );
    let mut name = path
        .file_name()
        .context("expected a workspace filename")?
        .to_owned();
    name.push(".views.sqlite3");
    Ok(path.with_file_name(name))
}

/// Unencrypted SQLite sidecar; keep the containing directory private.
/// The market database itself is never opened or written.
pub struct Views {
    db: Connection,
}

impl Views {
    /// For an isolated demo. Never writes to a workspace.
    pub fn memory() -> Result<Self> {
        let db = Connection::open_in_memory()?;
        initialize(&db)?;
        Ok(Self { db })
    }

    /// Open or privately create the sidecar. Never replace an existing file.
    pub fn open_for(workspace: impl AsRef<Path>) -> Result<Self> {
        let workspace = workspace.as_ref();
        if let Some(views) = Self::existing_for(workspace)? {
            return Ok(views);
        }
        let path = views_path(workspace)?;
        create_new(&path)?;
        Self::existing_for(workspace)?.context("saved views file disappeared")
    }

    /// Open an existing collection; a missing one returns None without writes.
    pub fn existing_for(workspace: impl AsRef<Path>) -> Result<Option<Self>> {
        let workspace = workspace.as_ref();
        let path = views_path(workspace)?;
        if let Some(meta) = metadata(workspace)? {
            ensure!(meta.is_file(), "expected a regular workspace file");
        }
        let Some(meta) = metadata(&path)? else {
            return Ok(None);
        };
        ensure!(meta.is_file(), "expected a regular saved views file");
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            ensure!(
                meta.mode() & 0o077 == 0 && meta.nlink() == 1,
                "saved views must be private and not hard-linked"
            );
        }
        let db = connect(&path)?;
        let app: i64 = db.query_row("PRAGMA application_id", [], |r| r.get(0))?;
        let version: i64 = db.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        ensure!(app == APP_ID, "not an Artha saved views file");
        ensure!(version == 1, "unsupported Artha saved views version");
        let valid: bool = db.query_row(
            "SELECT count(*) = 1 AND count(*) FILTER (WHERE type='table' AND sql=?1) = 1
             FROM sqlite_schema WHERE name NOT GLOB 'sqlite_*'",
            [TABLE],
            |row| row.get(0),
        )?;
        ensure!(valid, "unexpected saved views schema");
        Ok(Some(Self { db }))
    }

    /// Stable, case-sensitive order independent of the machine's locale.
    pub fn list(&self) -> Result<Vec<SavedView>> {
        let mut stmt = self
            .db
            .prepare("SELECT name,instrument,sessions,style FROM saved_views ORDER BY name")?;
        let mut rows = stmt.query([])?;
        let mut views = Vec::new();
        while let Some(row) = rows.next()? {
            views.push(read_view(row)?);
        }
        Ok(views)
    }

    pub fn open(&self, name: &str) -> Result<SavedView> {
        validate_name(name)?;
        let mut stmt = self
            .db
            .prepare("SELECT name,instrument,sessions,style FROM saved_views WHERE name=?1")?;
        let mut rows = stmt.query([name])?;
        read_view(rows.next()?.context("saved view not found")?)
    }

    /// Insert only. A concurrent insert cannot turn this into an overwrite.
    pub fn save(&self, view: &SavedView) -> Result<()> {
        view.validate()?;
        let count = self.db.execute(
            "INSERT INTO saved_views(name,instrument,sessions,style)
             VALUES(?1,?2,?3,?4) ON CONFLICT(name) DO NOTHING",
            params![
                view.name,
                view.instrument,
                i64::try_from(view.sessions)?,
                view.style.as_str()
            ],
        )?;
        ensure!(count == 1, "view already exists; use update to replace it");
        Ok(())
    }

    /// Replace the settings of an exact, existing label. Never inserts.
    pub fn update(&self, view: &SavedView) -> Result<()> {
        view.validate()?;
        let count = self.db.execute(
            "UPDATE saved_views SET instrument=?2,sessions=?3,style=?4 WHERE name=?1",
            params![
                view.name,
                view.instrument,
                i64::try_from(view.sessions)?,
                view.style.as_str()
            ],
        )?;
        ensure!(count == 1, "saved view not found");
        Ok(())
    }

    pub fn delete(&self, name: &str) -> Result<()> {
        validate_name(name)?;
        let count = self
            .db
            .execute("DELETE FROM saved_views WHERE name=?1", [name])?;
        ensure!(count == 1, "saved view not found");
        Ok(())
    }
}

fn read_view(row: &Row<'_>) -> Result<SavedView> {
    let view = SavedView {
        name: row.get(0)?,
        instrument: row.get(1)?,
        sessions: usize::try_from(row.get::<_, i64>(2)?)?,
        style: row.get::<_, String>(3)?.parse()?,
    };
    view.validate()?;
    Ok(view)
}

fn metadata(path: &Path) -> Result<Option<fs::Metadata>> {
    match fs::symlink_metadata(path) {
        Ok(meta) => Ok(Some(meta)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}

fn connect(path: &Path) -> Result<Connection> {
    let flags = OpenFlags::SQLITE_OPEN_READ_WRITE
        | OpenFlags::SQLITE_OPEN_NO_MUTEX
        | OpenFlags::SQLITE_OPEN_NOFOLLOW;
    let db = Connection::open_with_flags(path, flags)?;
    db.busy_timeout(Duration::from_secs(4))?;
    db.execute_batch(
        "PRAGMA trusted_schema=OFF; PRAGMA synchronous=FULL; PRAGMA secure_delete=ON;",
    )?;
    Ok(db)
}

fn initialize(db: &Connection) -> Result<()> {
    let tx = db.unchecked_transaction()?;
    tx.pragma_update(None, "application_id", APP_ID)?;
    tx.pragma_update(None, "user_version", 1)?;
    tx.execute_batch(TABLE)?;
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

    // Never associate stray SQLite recovery files with the new database.
    for suffix in ["-journal", "-wal", "-shm"] {
        let mut sibling = path.as_os_str().to_owned();
        sibling.push(suffix);
        ensure!(
            metadata(Path::new(&sibling))?.is_none(),
            "unexpected saved views recovery file"
        );
    }
    // Publish only a fully initialized file. Another process may win the
    // first-open race; the winner's schema and permissions are checked next.
    let temp = tempfile::NamedTempFile::new_in(dir)?;
    let db = connect(temp.path())?;
    initialize(&db)?;
    db.close().map_err(|(_, e)| e)?;
    match temp.persist_noclobber(path) {
        Ok(_) => Ok(()),
        Err(e) if e.error.kind() == ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e.error.into()),
    }
}
