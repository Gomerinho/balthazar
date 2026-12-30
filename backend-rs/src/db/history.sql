-- The migrations applied to this database: created before the first one, and by `sql!` to check against.
CREATE TABLE IF NOT EXISTS picsou_sqlite_migrations (
    version TEXT PRIMARY KEY,
    description TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    execution_time_ms INTEGER NOT NULL
);
