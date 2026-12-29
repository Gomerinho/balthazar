-- sidecar_session no longer repeats the list of banks and what each may store: SQLite cannot alter a
-- CHECK, so every new bank rebuilt the table. The writes check these rules from the connector
-- registry instead (connectors/sidecar/session.rs). The table is rebuilt as V23 left it, with the
-- same columns, index, row ids and the constraints that name no bank.
CREATE TABLE sidecar_session_new (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bank TEXT NOT NULL,
    member_id INTEGER NOT NULL,
    session_state TEXT NOT NULL,
    encrypted_credentials TEXT,
    unsupported_contracts TEXT,
    last_validated_at TEXT,
    is_active INTEGER NOT NULL DEFAULT 1 CHECK (is_active IN (0, 1)),
    sync_status TEXT NOT NULL DEFAULT 'IDLE',
    last_sync_started_at TEXT,
    last_sync_completed_at TEXT,
    last_sync_error TEXT,
    last_sync_life_ambiguous INTEGER NOT NULL DEFAULT 0,
    created_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    updated_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
    region TEXT,
    skipped_accounts TEXT,
    last_successful_sync_at TEXT,
    CONSTRAINT uq_sidecar_session_bank_member UNIQUE (bank, member_id),
    CONSTRAINT ck_sidecar_session_failed_error CHECK (((sync_status = 'FAILED') AND (last_sync_error IS NOT NULL)) OR ((sync_status <> 'FAILED') AND (last_sync_error IS NULL))),
    CONSTRAINT ck_sidecar_session_life_ambiguous CHECK (last_sync_life_ambiguous >= 0),
    CONSTRAINT ck_sidecar_session_sync_status CHECK (sync_status IN ('IDLE', 'QUEUED', 'RUNNING', 'SUCCESS', 'FAILED')),
    CONSTRAINT fk_sidecar_session_member FOREIGN KEY (member_id) REFERENCES family_member(id) ON DELETE CASCADE
);

INSERT INTO sidecar_session_new (id, bank, member_id, session_state, encrypted_credentials, unsupported_contracts, last_validated_at, is_active, sync_status, last_sync_started_at, last_sync_completed_at, last_sync_error, last_sync_life_ambiguous, created_at, updated_at, region, skipped_accounts, last_successful_sync_at)
SELECT id, bank, member_id, session_state, encrypted_credentials, unsupported_contracts, last_validated_at, is_active, sync_status, last_sync_started_at, last_sync_completed_at, last_sync_error, last_sync_life_ambiguous, created_at, updated_at, region, skipped_accounts, last_successful_sync_at FROM sidecar_session;

-- Copying the rows sets the new sequence to the highest live id only. Carry the old high-water mark
-- so an id freed by a deleted row is never handed out again.
INSERT INTO sqlite_sequence (name, seq)
SELECT 'sidecar_session_new', seq FROM sqlite_sequence WHERE name = 'sidecar_session'
  AND NOT EXISTS (SELECT 1 FROM sqlite_sequence WHERE name = 'sidecar_session_new');
UPDATE sqlite_sequence
SET seq = max(seq, coalesce((SELECT seq FROM sqlite_sequence WHERE name = 'sidecar_session'), 0))
WHERE name = 'sidecar_session_new';

DROP TABLE sidecar_session;
ALTER TABLE sidecar_session_new RENAME TO sidecar_session;
CREATE INDEX ix_sidecar_session_member ON sidecar_session (member_id);
