use std::str::FromStr;

use picsou::db::sqlite::SqliteDb;
use picsou::db::sqlite::decimal::{from_sqlite_text, to_sqlite_text};
use picsou::db::sqlite::migrate::{self, expected_schema_from_tsv, introspect_sqlite_schema};
use rust_decimal::Decimal;

#[test]
fn linked_sqlite_includes_the_wal_page_size_fix() {
    // RUSTSEC-2026-0459 applies to the SQLite library loaded by the process.
    // Check the runtime even when a build overrides the bundled copy.
    picsou::db::sqlite::initialize_library();
    assert!(
        rusqlite::version_number() >= 3_054_000,
        "SQLite {}",
        rusqlite::version()
    );
}

#[test]
fn schema_parity_matches_postgresql_schema_tsv() {
    let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");

    // First migrate applies all embedded migrations; second migrate is a no-op (idempotent).
    let expected_migrations = migrate::migrations().len();
    assert_eq!(db.migrate().expect("initial migrate"), expected_migrations);
    assert_eq!(db.migrate().expect("idempotent migrate"), 0);

    let expected = expected_schema_from_tsv();
    assert!(
        !expected.is_empty(),
        "schema.tsv must contain application tables"
    );

    let actual = db
        .with_conn(|conn| Ok(introspect_sqlite_schema(conn)?))
        .expect("introspect sqlite schema");

    // 1. Exact table set parity (0 missing, 0 extra stray tables).
    let expected_tables: Vec<&String> = expected.keys().collect();
    let actual_tables: Vec<&String> = actual.keys().collect();
    assert_eq!(
        actual_tables, expected_tables,
        "SQLite tables must match PostgreSQL schema.tsv 1:1"
    );

    // 2. Exact column parity for every single table + zero REAL/FLOAT/DOUBLE columns.
    let mut total_columns = 0usize;
    for (table, expected_cols) in &expected {
        let actual_cols = &actual[table];
        let exp_names: Vec<&String> = expected_cols.keys().collect();
        let act_names: Vec<&String> = actual_cols.keys().collect();
        assert_eq!(
            act_names, exp_names,
            "SQLite columns for table [{table}] must match PostgreSQL schema.tsv 1:1"
        );
        for (col, decl_type) in actual_cols {
            let upper = decl_type.to_ascii_uppercase();
            assert!(
                !upper.contains("REAL") && !upper.contains("FLOAT") && !upper.contains("DOUBLE"),
                "table [{table}.{col}] must never use a binary float type, found [{decl_type}]"
            );
            if expected_cols[col] == "numeric" {
                assert_eq!(
                    upper, "TEXT",
                    "PostgreSQL NUMERIC column [{table}.{col}] must map to SQLite TEXT"
                );
            }
        }
        total_columns += expected_cols.len();
    }

    // 3. Built-in verifier & PRAGMA integrity checks pass.
    let report = db.verify_schema().expect("verify_schema");
    assert_eq!(report.tables_verified, expected.len());
    assert_eq!(report.columns_verified, total_columns);
    assert_eq!(report.migrations_applied, expected_migrations);

    let integrity = db.check_integrity().expect("check_integrity");
    assert!(integrity.integrity_ok, "{:?}", integrity.integrity_messages);
    assert!(integrity.foreign_key_violations.is_empty());

    // 4. Tampering with migration checksum fails validation cleanly.
    db.with_conn(|conn| {
        conn.execute(
            "UPDATE picsou_sqlite_migrations SET checksum = 'deadbeef' WHERE version = '1'",
            [],
        )?;
        Ok(())
    })
    .unwrap();
    let err = db.verify_schema().unwrap_err().to_string();
    assert!(err.contains("checksum mismatch"), "unexpected error: {err}");
}

#[tokio::test]
async fn exact_decimal_precision_and_aggregate_functions() {
    let db = SqliteDb::open_in_memory().expect("open in-memory SQLite");
    db.migrate().expect("migrate");

    // Verify async interact works on Tokio blocking pool and PRAGMA foreign_keys = 1.
    let fk_on: i64 = db
        .interact(|conn| {
            let v: i64 = conn.pragma_query_value(None, "foreign_keys", |r| r.get(0))?;
            Ok(v)
        })
        .await
        .expect("pragma foreign_keys");
    assert_eq!(fk_on, 1);

    db.with_conn(|conn| {
        // Classic IEEE-754 trap: 0.1 + 0.2 MUST equal exact "0.3".
        let sum: String = conn.query_row("SELECT dec_add('0.1', '0.2')", [], |r| r.get(0))?;
        assert_eq!(sum, "0.3");
        assert_eq!(
            from_sqlite_text(&sum).unwrap(),
            Decimal::from_str("0.3").unwrap()
        );

        // 19,8 precision & trailing-zero scale preservation.
        let scale8 = Decimal::from_str("99999999999.99999999").unwrap();
        let encoded = to_sqlite_text(scale8);
        assert_eq!(encoded, "99999999999.99999999");
        let round_trip = from_sqlite_text(&encoded).unwrap();
        assert_eq!(round_trip, scale8);
        assert_eq!(round_trip.scale(), 8);

        let large_sub: String = conn.query_row(
            "SELECT dec_sub('99999999999.99999999', '0.00000001')",
            [],
            |r| r.get(0),
        )?;
        assert_eq!(large_sub, "99999999999.99999998");

        let neg_mul: String =
            conn.query_row("SELECT dec_mul('-12345678901.12345678', '2')", [], |r| {
                r.get(0)
            })?;
        assert_eq!(neg_mul, "-24691357802.24691356");

        let div_rounded: String =
            conn.query_row("SELECT dec_div('1', '3', 8)", [], |r| r.get(0))?;
        assert_eq!(div_rounded, "0.33333333");

        let abs_val: String =
            conn.query_row("SELECT dec_abs('-99999999999.99999999')", [], |r| r.get(0))?;
        assert_eq!(abs_val, "99999999999.99999999");

        let neg_val: String = conn.query_row("SELECT dec_neg('-0.00000001')", [], |r| r.get(0))?;
        assert_eq!(neg_val, "0.00000001");

        // Exact dec_sum aggregate over 1,000 rows (positive, negative, 8-dp fractions, plus NULLs).
        conn.execute_batch("CREATE TEMP TABLE dec_bench (id INTEGER PRIMARY KEY, amt TEXT);")?;
        let mut expected_sum = Decimal::ZERO;
        {
            let mut stmt = conn.prepare("INSERT INTO dec_bench (id, amt) VALUES (?1, ?2)")?;
            for i in 1..=1_000i64 {
                if i % 100 == 0 {
                    stmt.execute(rusqlite::params![i, Option::<String>::None])?;
                    continue;
                }
                // Repeating decimal-unfriendly step 0.00000007 * i + alternating signs.
                let base = Decimal::new(10_000_000_007 + i * 7, 8);
                let val = if i % 3 == 0 { -base } else { base };
                expected_sum += val;
                stmt.execute(rusqlite::params![i, to_sqlite_text(val)])?;
            }
        }
        let sql_sum: String =
            conn.query_row("SELECT dec_sum(amt) FROM dec_bench", [], |r| r.get(0))?;
        let parsed_sum = from_sqlite_text(&sql_sum).unwrap();
        assert_eq!(parsed_sum, expected_sum);
        assert_eq!(sql_sum, to_sqlite_text(expected_sum));

        // Empty aggregate returns NULL (matching PostgreSQL SUM).
        let empty_sum: Option<String> =
            conn.query_row("SELECT dec_sum(amt) FROM dec_bench WHERE id < 0", [], |r| {
                r.get(0)
            })?;
        assert_eq!(empty_sum, None);

        // Passing SQLite REAL float into decimal functions MUST fail.
        assert!(
            conn.query_row("SELECT dec_add(0.1, '0.2')", [], |r| r.get::<_, String>(0))
                .is_err()
        );

        // Verify schema CHECK constraints using dec_add / dec_cmp work with exact decimal precision.
        // 14.1 + 14.2 + 14.3 + 57.4 == 100 exactly in Decimal (whereas binary float64 gives 100.00000000000001).
        conn.execute(
            "INSERT INTO family_member (id, display_name) VALUES (1, 'Alice')",
            [],
        )?;
        conn.execute(
            "INSERT INTO member_allocation_profile \
             (member_id, real_estate_pct, equity_pct, crypto_pct, alternative_pct) \
             VALUES (1, '14.10', '14.20', '14.30', '57.40')",
            [],
        )?;
        // Sum != 100 MUST be rejected by ck_member_allocation_profile_sum.
        let bad_sum = conn.execute(
            "INSERT INTO member_allocation_profile \
             (member_id, real_estate_pct, equity_pct, crypto_pct, alternative_pct) \
             VALUES (1, '14.10', '14.20', '14.30', '57.41')",
            [],
        );
        assert!(
            bad_sum.is_err(),
            "CHECK constraint must reject allocation sum != 100"
        );

        Ok(())
    })
    .unwrap();
}
