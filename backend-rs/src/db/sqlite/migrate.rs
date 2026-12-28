//! Idempotent SQLite schema migrator and physical schema parity verifier.
//!
//! Tracks applied scripts in `picsou_sqlite_migrations` with SHA-256 checksums, applies the
//! consolidated baseline matching PostgreSQL Flyway `V1..V155`, and verifies that every single
//! table and column declared in `backend-rs/src/db/schema.tsv` exists with zero drift.

use std::collections::{BTreeMap, BTreeSet};
use std::time::Instant;

use rusqlite::{Connection, params};
use sha2::{Digest, Sha256};

/// The consolidated SQLite baseline schema matching PostgreSQL Flyway `V1..V155`.
pub const BASELINE_SCHEMA: &str = include_str!("schema.sql");

const V2_REAL_ESTATE_ENERGY_CLASS_CHECK: &str =
    include_str!("migrations/V2__real_estate_energy_class_check.sql");

const V3_ACCOUNT_HOLDING_ISIN: &str = include_str!("migrations/V3__account_holding_isin.sql");

const V4_ACCOUNT_TRACKED_ISIN: &str = include_str!("migrations/V4__account_tracked_isin.sql");

const V5_REQUISITION_ERROR_CODE: &str = include_str!("migrations/V5__requisition_error_code.sql");

const V6_BOURSO_SKIPPED_ACCOUNTS: &str = include_str!("migrations/V6__bourso_skipped_accounts.sql");

const V7_ACCOUNT_DASHBOARD_PINNED: &str =
    include_str!("migrations/V7__account_dashboard_pinned.sql");

const V8_REVOLUT_SESSION_MEMBER_CASCADE: &str =
    include_str!("migrations/V8__revolut_session_member_cascade.sql");

const V9_SCHEMA_INDEX_CLEANUP: &str = include_str!("migrations/V9__schema_index_cleanup.sql");

const V10_ACCOUNT_TYPE_CROWDFUNDING: &str =
    include_str!("migrations/V10__account_type_crowdfunding.sql");

const V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS: &str =
    include_str!("migrations/V11__widen_downstream_ticker_columns.sql");
const V12_IBKR_TRADE_HISTORY: &str = include_str!("migrations/V12__ibkr_trade_history.sql");
const V13_YOMONI_CONNECTION: &str = include_str!("migrations/V13__yomoni_connection.sql");
const V14_PRICE_ALIAS: &str = include_str!("migrations/V14__price_alias.sql");
const V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER: &str =
    include_str!("migrations/V15__trade_republic_trades_as_transfer.sql");
const V16_IBKR_CASH_HISTORY: &str = include_str!("migrations/V16__ibkr_cash_history.sql");
const V17_PREMIERE_BRIQUE_SIDECAR_SESSION: &str =
    include_str!("migrations/V17__premiere_brique_sidecar_session.sql");

const V18_LAST_SUCCESSFUL_SIDECAR_SYNC: &str =
    include_str!("migrations/V18__last_successful_sidecar_sync.sql");
const V19_BRICKS_SIDECAR_SESSION: &str = include_str!("migrations/V19__bricks_sidecar_session.sql");
const V20_CROWDFUNDING_LOAN: &str = include_str!("migrations/V20__crowdfunding_loan.sql");
const V21_AMEX_STORED_CREDENTIALS: &str =
    include_str!("migrations/V21__amex_stored_credentials.sql");
const V22_IBKR_CASH_HISTORY_BACKFILL: &str =
    include_str!("migrations/V22__ibkr_cash_history_backfill.sql");
const V23_LINXEA_SIDECAR_SESSION: &str = include_str!("migrations/V23__linxea_sidecar_session.sql");

const V24_BALANCE_SNAPSHOT_CARRIED_BACK: &str =
    include_str!("migrations/V24__balance_snapshot_carried_back.sql");

const V25_REVOLUT_FORGET_STORED_CREDENTIALS: &str =
    include_str!("migrations/V25__revolut_forget_stored_credentials.sql");

const V26_RECURRING_SERIES_EDITED: &str =
    include_str!("migrations/V26__recurring_series_edited.sql");

const V27_OPENING_BALANCE_STATEMENTS: &str =
    include_str!("migrations/V27__opening_balance_statements.sql");

const V28_POINTS_A_SOURCE_GAVE: &str = include_str!("migrations/V28__points_a_source_gave.sql");

const V29_ACCOUNT_CASH_HISTORY: &str = include_str!("migrations/V29__account_cash_history.sql");

const V32_SOLANA_ROWS_READ_AGAIN: &str = include_str!("migrations/V32__solana_rows_read_again.sql");

const V33_INSTRUMENT_LOGO_ISIN_SOURCE: &str =
    include_str!("migrations/V33__instrument_logo_isin_source.sql");

/// Metadata table tracking applied SQLite schema migrations.
pub const HISTORY_TABLE: &str = "picsou_sqlite_migrations";

/// How a SQLite migration script is executed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MigrationMode {
    /// Standard DDL / data migration executed atomically inside `BEGIN IMMEDIATE ... COMMIT`
    /// with `PRAGMA foreign_keys = ON`.
    Transactional,
    /// SQLite 12-step table-rebuild migration: disables `PRAGMA foreign_keys = OFF` outside the
    /// transaction (restoring `ON` unconditionally via a drop-guard), executes the script inside
    /// `BEGIN IMMEDIATE`, verifies `PRAGMA foreign_key_check` before commit, and rolls back if any
    /// foreign-key violation is detected.
    TableRebuild,
}

/// One embedded SQLite migration script.
#[derive(Debug, Clone)]
pub struct SqliteMigration {
    pub version: &'static str,
    pub description: &'static str,
    pub sql: &'static str,
    pub checksum: String,
    pub mode: MigrationMode,
}

/// Summary returned by [`verify`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SchemaVerificationReport {
    pub tables_verified: usize,
    pub columns_verified: usize,
    pub migrations_applied: usize,
}

#[derive(Debug, thiserror::Error)]
pub enum SqliteMigrationError {
    #[error("SQLite migration validation failed: {0}")]
    Validation(String),
    #[error("SQLite migration {version} ({description}) failed: {source}")]
    Failed {
        version: String,
        description: String,
        source: rusqlite::Error,
    },
    #[error("SQLite schema verification failed: {0}")]
    Schema(String),
    #[error("SQLite error: {0}")]
    Sqlite(#[from] rusqlite::Error),
}

/// Computes the lowercase SHA-256 hex digest of a migration SQL script (normalizing CRLF to LF so
/// checkouts on any platform hash identically).
pub fn sha256_checksum(sql: &str) -> String {
    let normalized = sql.strip_prefix('\u{feff}').unwrap_or(sql);
    let mut hasher = Sha256::new();
    for line in normalized.lines() {
        hasher.update(line.as_bytes());
        hasher.update(b"\n");
    }
    hex::encode(hasher.finalize())
}

/// Returns all embedded SQLite migrations in application order.
pub fn migrations() -> Vec<SqliteMigration> {
    vec![
        SqliteMigration {
            version: "1",
            description: "baseline schema v155",
            sql: BASELINE_SCHEMA,
            checksum: sha256_checksum(BASELINE_SCHEMA),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "2",
            description: "real estate energy_class 1-char check",
            sql: V2_REAL_ESTATE_ENERGY_CLASS_CHECK,
            checksum: sha256_checksum(V2_REAL_ESTATE_ENERGY_CLASS_CHECK),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "3",
            description: "account_holding isin",
            sql: V3_ACCOUNT_HOLDING_ISIN,
            checksum: sha256_checksum(V3_ACCOUNT_HOLDING_ISIN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "4",
            description: "account tracked_isin",
            sql: V4_ACCOUNT_TRACKED_ISIN,
            checksum: sha256_checksum(V4_ACCOUNT_TRACKED_ISIN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "5",
            description: "requisition error code",
            sql: V5_REQUISITION_ERROR_CODE,
            checksum: sha256_checksum(V5_REQUISITION_ERROR_CODE),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "6",
            description: "bourso skipped accounts",
            sql: V6_BOURSO_SKIPPED_ACCOUNTS,
            checksum: sha256_checksum(V6_BOURSO_SKIPPED_ACCOUNTS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "7",
            description: "account dashboard pinned",
            sql: V7_ACCOUNT_DASHBOARD_PINNED,
            checksum: sha256_checksum(V7_ACCOUNT_DASHBOARD_PINNED),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "8",
            description: "revolut session member cascade",
            sql: V8_REVOLUT_SESSION_MEMBER_CASCADE,
            checksum: sha256_checksum(V8_REVOLUT_SESSION_MEMBER_CASCADE),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "9",
            description: "schema index cleanup",
            sql: V9_SCHEMA_INDEX_CLEANUP,
            checksum: sha256_checksum(V9_SCHEMA_INDEX_CLEANUP),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "10",
            description: "account type crowdfunding",
            sql: V10_ACCOUNT_TYPE_CROWDFUNDING,
            checksum: sha256_checksum(V10_ACCOUNT_TYPE_CROWDFUNDING),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "11",
            description: "widen downstream ticker columns",
            sql: V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS,
            checksum: sha256_checksum(V11_WIDEN_DOWNSTREAM_TICKER_COLUMNS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "12",
            description: "ibkr trade history",
            sql: V12_IBKR_TRADE_HISTORY,
            checksum: sha256_checksum(V12_IBKR_TRADE_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "13",
            description: "yomoni connection",
            sql: V13_YOMONI_CONNECTION,
            checksum: sha256_checksum(V13_YOMONI_CONNECTION),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "14",
            description: "price alias",
            sql: V14_PRICE_ALIAS,
            checksum: sha256_checksum(V14_PRICE_ALIAS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "15",
            description: "trade republic trades as transfer",
            sql: V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER,
            checksum: sha256_checksum(V15_TRADE_REPUBLIC_TRADES_AS_TRANSFER),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "16",
            description: "ibkr cash history",
            sql: V16_IBKR_CASH_HISTORY,
            checksum: sha256_checksum(V16_IBKR_CASH_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "17",
            description: "premiere brique sidecar session",
            sql: V17_PREMIERE_BRIQUE_SIDECAR_SESSION,
            checksum: sha256_checksum(V17_PREMIERE_BRIQUE_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "18",
            description: "last successful sidecar sync",
            sql: V18_LAST_SUCCESSFUL_SIDECAR_SYNC,
            checksum: sha256_checksum(V18_LAST_SUCCESSFUL_SIDECAR_SYNC),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "19",
            description: "bricks sidecar session",
            sql: V19_BRICKS_SIDECAR_SESSION,
            checksum: sha256_checksum(V19_BRICKS_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "20",
            description: "crowdfunding loan",
            sql: V20_CROWDFUNDING_LOAN,
            checksum: sha256_checksum(V20_CROWDFUNDING_LOAN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "21",
            description: "amex stored credentials",
            sql: V21_AMEX_STORED_CREDENTIALS,
            checksum: sha256_checksum(V21_AMEX_STORED_CREDENTIALS),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "22",
            description: "ibkr cash history backfill",
            sql: V22_IBKR_CASH_HISTORY_BACKFILL,
            checksum: sha256_checksum(V22_IBKR_CASH_HISTORY_BACKFILL),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "23",
            description: "linxea sidecar session",
            sql: V23_LINXEA_SIDECAR_SESSION,
            checksum: sha256_checksum(V23_LINXEA_SIDECAR_SESSION),
            mode: MigrationMode::TableRebuild,
        },
        SqliteMigration {
            version: "24",
            description: "balance snapshot carried back",
            sql: V24_BALANCE_SNAPSHOT_CARRIED_BACK,
            checksum: sha256_checksum(V24_BALANCE_SNAPSHOT_CARRIED_BACK),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "25",
            description: "revolut forget stored credentials",
            sql: V25_REVOLUT_FORGET_STORED_CREDENTIALS,
            checksum: sha256_checksum(V25_REVOLUT_FORGET_STORED_CREDENTIALS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "26",
            description: "recurring series edited",
            sql: V26_RECURRING_SERIES_EDITED,
            checksum: sha256_checksum(V26_RECURRING_SERIES_EDITED),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "27",
            description: "opening balance statements",
            sql: V27_OPENING_BALANCE_STATEMENTS,
            checksum: sha256_checksum(V27_OPENING_BALANCE_STATEMENTS),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "28",
            description: "points a source gave",
            sql: V28_POINTS_A_SOURCE_GAVE,
            checksum: sha256_checksum(V28_POINTS_A_SOURCE_GAVE),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "29",
            description: "account cash history",
            sql: V29_ACCOUNT_CASH_HISTORY,
            checksum: sha256_checksum(V29_ACCOUNT_CASH_HISTORY),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "32",
            description: "solana rows read again",
            sql: V32_SOLANA_ROWS_READ_AGAIN,
            checksum: sha256_checksum(V32_SOLANA_ROWS_READ_AGAIN),
            mode: MigrationMode::Transactional,
        },
        SqliteMigration {
            version: "33",
            description: "instrument logo isin source",
            sql: V33_INSTRUMENT_LOGO_ISIN_SOURCE,
            checksum: sha256_checksum(V33_INSTRUMENT_LOGO_ISIN_SOURCE),
            mode: MigrationMode::Transactional,
        },
    ]
}

/// Applies all pending embedded SQLite migrations idempotently and returns the number of newly
/// applied scripts.
pub fn migrate(conn: &mut Connection) -> Result<usize, SqliteMigrationError> {
    migrate_with(conn, &migrations())
}

/// Applies all pending migrations from `local` idempotently and returns the number of newly
/// applied scripts.
pub fn migrate_with(
    conn: &mut Connection,
    local: &[SqliteMigration],
) -> Result<usize, SqliteMigrationError> {
    ensure_history_table(conn)?;
    let applied = applied_map(conn)?;
    validate_applied(local, &applied)?;

    let mut newly_applied = 0usize;
    for migration in local {
        if applied.contains_key(migration.version) {
            continue;
        }
        let elapsed_ms = match migration.mode {
            MigrationMode::Transactional => apply_transactional(conn, migration)?,
            MigrationMode::TableRebuild => apply_table_rebuild(conn, migration)?,
        };
        newly_applied += 1;
        tracing::info!(
            "Applied SQLite migration V{} ({}, mode={:?}) in {} ms",
            migration.version,
            migration.description,
            migration.mode,
            elapsed_ms
        );
    }

    Ok(newly_applied)
}

/// Drop-guard that disables `PRAGMA foreign_keys` outside a transaction and unconditionally
/// restores `PRAGMA foreign_keys = ON` even on early error returns or panics.
struct ForeignKeysOffGuard<'a> {
    conn: &'a mut Connection,
    restored: bool,
}

impl<'a> ForeignKeysOffGuard<'a> {
    fn new(conn: &'a mut Connection) -> Result<Self, rusqlite::Error> {
        conn.pragma_update(None, "foreign_keys", "OFF")?;
        Ok(Self {
            conn,
            restored: false,
        })
    }

    fn restore(mut self) -> Result<(), rusqlite::Error> {
        self.conn.pragma_update(None, "foreign_keys", "ON")?;
        self.restored = true;
        Ok(())
    }
}

impl Drop for ForeignKeysOffGuard<'_> {
    fn drop(&mut self) {
        if !self.restored {
            let _ = self.conn.pragma_update(None, "foreign_keys", "ON");
        }
    }
}

fn apply_transactional(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
    tx.execute_batch(migration.sql)
        .map_err(|source| SqliteMigrationError::Failed {
            version: migration.version.to_owned(),
            description: migration.description.to_owned(),
            source,
        })?;
    let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
    record_migration(&tx, migration, elapsed_ms)?;
    tx.commit()?;
    Ok(elapsed_ms)
}

fn apply_table_rebuild(
    conn: &mut Connection,
    migration: &SqliteMigration,
) -> Result<i64, SqliteMigrationError> {
    let started = Instant::now();
    let fk_guard = ForeignKeysOffGuard::new(conn)?;
    let apply_res = (|| -> Result<i64, SqliteMigrationError> {
        let tx = fk_guard
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        tx.execute_batch(migration.sql)
            .map_err(|source| SqliteMigrationError::Failed {
                version: migration.version.to_owned(),
                description: migration.description.to_owned(),
                source,
            })?;
        let violations = super::query_foreign_key_violations(&tx)?;
        if !violations.is_empty() {
            let details = violations
                .iter()
                .map(|v| {
                    format!(
                        "table={} rowid={:?} parent={} fkid={}",
                        v.table, v.rowid, v.parent, v.fkid
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            tx.rollback()?;
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) failed PRAGMA foreign_key_check: {details}",
                migration.version, migration.description
            )));
        }
        let elapsed_ms = i64::try_from(started.elapsed().as_millis()).unwrap_or(i64::MAX);
        record_migration(&tx, migration, elapsed_ms)?;
        tx.commit()?;
        Ok(elapsed_ms)
    })();
    let restore_res = fk_guard.restore();
    let elapsed_ms = apply_res?;
    restore_res?;
    Ok(elapsed_ms)
}

fn record_migration(
    tx: &rusqlite::Transaction<'_>,
    migration: &SqliteMigration,
    elapsed_ms: i64,
) -> Result<(), rusqlite::Error> {
    tx.execute(
        "INSERT INTO picsou_sqlite_migrations (version, description, checksum, execution_time_ms) \
         VALUES (?1, ?2, ?3, ?4)",
        params![
            migration.version,
            migration.description,
            migration.checksum,
            elapsed_ms
        ],
    )?;
    Ok(())
}

/// Verifies that every embedded migration has been applied with matching checksum AND that the
/// physical SQLite schema matches `backend-rs/src/db/schema.tsv` 100% (0 missing tables, 0 missing
/// columns, 0 extra stray tables or columns, and 0 `REAL` columns).
pub fn verify(conn: &Connection) -> Result<SchemaVerificationReport, SqliteMigrationError> {
    let has_history: bool = conn.query_row(
        "SELECT EXISTS (SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        params![HISTORY_TABLE],
        |r| r.get(0),
    )?;
    if !has_history {
        return Err(SqliteMigrationError::Validation(
            "picsou_sqlite_migrations table does not exist".into(),
        ));
    }

    let local = migrations();
    let applied = applied_map(conn)?;
    validate_applied(&local, &applied)?;
    for m in &local {
        if !applied.contains_key(m.version) {
            return Err(SqliteMigrationError::Validation(format!(
                "migration V{} ({}) is pending",
                m.version, m.description
            )));
        }
    }

    let expected = expected_schema_from_tsv();
    let actual = introspect_sqlite_schema(conn)?;

    let mut problems = Vec::new();
    for (table, expected_cols) in &expected {
        match actual.get(table) {
            None => problems.push(format!("missing table [{table}]")),
            Some(actual_cols) => {
                for col in expected_cols.keys() {
                    if !actual_cols.contains_key(col) {
                        problems.push(format!("missing column [{col}] in table [{table}]"));
                    }
                }
                for (col, decl_type) in actual_cols {
                    if !expected_cols.contains_key(col) {
                        problems.push(format!(
                            "unexpected extra column [{col}] in table [{table}]"
                        ));
                    }
                    let upper = decl_type.to_ascii_uppercase();
                    if upper.contains("REAL") || upper.contains("FLOAT") || upper.contains("DOUBLE")
                    {
                        problems.push(format!(
                            "forbidden floating-point type [{decl_type}] on [{table}.{col}]"
                        ));
                    }
                }
            }
        }
    }
    for table in actual.keys() {
        if !expected.contains_key(table) {
            problems.push(format!("unexpected extra table [{table}]"));
        }
    }

    if !problems.is_empty() {
        return Err(SqliteMigrationError::Schema(problems.join("; ")));
    }

    let columns_verified = expected.values().map(BTreeMap::len).sum();
    Ok(SchemaVerificationReport {
        tables_verified: expected.len(),
        columns_verified,
        migrations_applied: applied.len(),
    })
}

/// Parses `crate::db::schema::EXPECTED` (`schema.tsv`) into `table -> (column -> pg_udt_name)`.
pub fn expected_schema_from_tsv() -> BTreeMap<String, BTreeMap<String, String>> {
    let mut tables: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
    for line in crate::db::schema::EXPECTED.lines() {
        let parts: Vec<&str> = line.split('\t').collect();
        if let ["column", table, column, udt] = parts.as_slice() {
            tables
                .entry((*table).to_owned())
                .or_default()
                .insert((*column).to_owned(), (*udt).to_owned());
        }
    }
    tables
}

/// Introspects all user tables (excluding `sqlite_%` and `picsou_sqlite_migrations`) into
/// `table -> (column -> declared_type)`.
pub fn introspect_sqlite_schema(
    conn: &Connection,
) -> Result<BTreeMap<String, BTreeMap<String, String>>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT name FROM sqlite_master \
         WHERE type = 'table' AND name NOT LIKE 'sqlite_%' AND name <> ?1 \
         ORDER BY name",
    )?;
    let table_names: Vec<String> = stmt
        .query_map(params![HISTORY_TABLE], |r| r.get(0))?
        .collect::<Result<_, _>>()?;

    let mut out = BTreeMap::new();
    for table in table_names {
        let escaped = table.replace('"', "\"\"");
        let mut col_stmt = conn.prepare(&format!("PRAGMA table_info(\"{escaped}\")"))?;
        let cols: BTreeMap<String, String> = col_stmt
            .query_map([], |r| Ok((r.get::<_, String>(1)?, r.get::<_, String>(2)?)))?
            .collect::<Result<_, _>>()?;
        out.insert(table, cols);
    }
    Ok(out)
}

fn ensure_history_table(conn: &Connection) -> Result<(), rusqlite::Error> {
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS picsou_sqlite_migrations (
             version TEXT PRIMARY KEY,
             description TEXT NOT NULL,
             checksum TEXT NOT NULL,
             applied_at TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now')),
             execution_time_ms INTEGER NOT NULL
         );",
    )
}

fn applied_map(conn: &Connection) -> Result<BTreeMap<String, (String, String)>, rusqlite::Error> {
    let mut stmt = conn.prepare(
        "SELECT version, description, checksum FROM picsou_sqlite_migrations ORDER BY version",
    )?;
    let rows = stmt.query_map([], |r| {
        Ok((
            r.get::<_, String>(0)?,
            (r.get::<_, String>(1)?, r.get::<_, String>(2)?),
        ))
    })?;
    rows.collect()
}

fn validate_applied(
    local: &[SqliteMigration],
    applied: &BTreeMap<String, (String, String)>,
) -> Result<(), SqliteMigrationError> {
    let local_by_ver: BTreeMap<&str, &SqliteMigration> =
        local.iter().map(|m| (m.version, m)).collect();
    let mut errors = Vec::new();
    let seen: BTreeSet<&str> = local_by_ver.keys().copied().collect();

    for (version, (desc, checksum)) in applied {
        if !seen.contains(version.as_str()) {
            errors.push(format!(
                "applied migration V{version} ({desc}) is not known to this binary"
            ));
            continue;
        }
        let expected = local_by_ver[version.as_str()];
        if expected.checksum != *checksum {
            errors.push(format!(
                "checksum mismatch for migration V{version}: database has {checksum}, binary expects {}",
                expected.checksum
            ));
        }
    }

    if errors.is_empty() {
        Ok(())
    } else {
        Err(SqliteMigrationError::Validation(errors.join("; ")))
    }
}
