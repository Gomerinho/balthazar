//! The tables and columns the migrations create, one line each (`schema.tsv`): what
//! `SqliteDb::verify_schema` checks a database against, and where decimal scales come from.

/// The schema an empty database has after every migration.
pub const EXPECTED: &str = include_str!("schema.tsv");
