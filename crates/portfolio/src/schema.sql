-- Separate application id from the market workspace. Only accepted entries
-- are stored; all balances, cost lots and gains are derived by replay.
CREATE TABLE entries (
    book TEXT NOT NULL CHECK (book IN ('portfolio', 'paper')),
    sequence INTEGER NOT NULL CHECK (sequence > 0),
    date TEXT NOT NULL CHECK (length(date) = 10),
    kind TEXT NOT NULL,
    -- Cash amount for deposits/withdrawals, unit price for buys/sells.
    paise INTEGER NOT NULL CHECK (paise > 0),
    instrument TEXT,
    quantity INTEGER,
    fees_paise INTEGER NOT NULL CHECK (fees_paise >= 0),
    CHECK (
        (kind IN ('deposit', 'withdraw') AND instrument IS NULL
            AND quantity IS NULL AND fees_paise = 0)
        OR
        (kind IN ('buy', 'sell') AND instrument IS NOT NULL
            AND quantity IS NOT NULL AND quantity > 0)
    ),
    PRIMARY KEY (book, sequence)
) STRICT, WITHOUT ROWID;

-- INSERT OR REPLACE can otherwise bypass delete triggers.
CREATE TRIGGER append_only BEFORE INSERT ON entries
WHEN NEW.sequence != (SELECT coalesce(max(sequence), 0) + 1 FROM entries WHERE book = NEW.book)
BEGIN
    SELECT RAISE(ABORT, 'entries must be appended in order');
END;

CREATE TRIGGER no_update BEFORE UPDATE ON entries
BEGIN
    SELECT RAISE(ABORT, 'entries are immutable');
END;

CREATE TRIGGER no_delete BEFORE DELETE ON entries
BEGIN
    SELECT RAISE(ABORT, 'entries are immutable');
END;

PRAGMA application_id = 0x41524C47;
PRAGMA user_version = 1;
