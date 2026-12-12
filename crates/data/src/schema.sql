-- This is Artha's own workspace, never a provider cache or broker session.
CREATE TABLE bars (
    instrument TEXT NOT NULL,
    date TEXT NOT NULL CHECK(length(date) = 10),
    open_paise INTEGER NOT NULL,
    high_paise INTEGER NOT NULL,
    low_paise INTEGER NOT NULL CHECK(low_paise > 0),
    close_paise INTEGER NOT NULL,
    volume INTEGER NOT NULL CHECK(volume >= 0),
    CHECK(open_paise BETWEEN low_paise AND high_paise),
    CHECK(close_paise BETWEEN low_paise AND high_paise),
    PRIMARY KEY(instrument, date)
) STRICT, WITHOUT ROWID;
CREATE TABLE bar_sources (
    instrument TEXT NOT NULL,
    date TEXT NOT NULL,
    source TEXT NOT NULL CHECK(length(source) BETWEEN 1 AND 256),
    PRIMARY KEY(instrument, date, source),
    FOREIGN KEY(instrument, date) REFERENCES bars(instrument, date)
) STRICT, WITHOUT ROWID;
CREATE TABLE watchlists (
    name TEXT PRIMARY KEY CHECK(length(name) BETWEEN 1 AND 64)
) STRICT, WITHOUT ROWID;
-- A symbol may be watched before any price history is available.
CREATE TABLE watch_members (
    name TEXT NOT NULL REFERENCES watchlists(name) ON DELETE CASCADE,
    instrument TEXT NOT NULL,
    PRIMARY KEY(name, instrument)
) STRICT, WITHOUT ROWID;
PRAGMA application_id = 0x41525448;
PRAGMA user_version = 1;
