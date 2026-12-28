//! `picsou migrate`, `picsou verify`, `picsou export-archive <out>` and
//! `picsou import-archive <in> [--replace]`: database maintenance subcommands.

use std::path::Path;

use crate::config::{DatabaseConfig, Env, SqliteTarget};
use crate::db::archive::{self, ArchiveError, ExportSource, ImportTarget};
use crate::db::sqlite::SqliteDb;

/// Runs `migrate` or `verify` against the configured database; returns the exit code.
pub async fn run(command: &str, env: &Env) -> i32 {
    run_with_args(command, &[], env).await
}

/// Runs `migrate`, `verify`, `export-archive <out>`, or `import-archive <in> [--replace]` against
/// the same database the server reads (`DATABASE_URL` or `SPRING_DATASOURCE_URL`); returns the
/// exit code.
pub async fn run_with_args(command: &str, args: &[String], env: &Env) -> i32 {
    if !matches!(
        command,
        "migrate" | "verify" | "export-archive" | "import-archive"
    ) {
        eprintln!("Command must be migrate, verify, export-archive, or import-archive.");
        return 1;
    }
    if command == "export-archive" {
        if is_help_flag(args) {
            println!("Usage: picsou export-archive <output.picsou-archive>");
            return 0;
        }
        if args.len() != 1 {
            eprintln!("Usage: picsou export-archive <output.picsou-archive>");
            return 1;
        }
    }
    if command == "import-archive" {
        if is_help_flag(args) {
            println!("Usage: picsou import-archive <input.picsou-archive> [--replace]");
            return 0;
        }
        if !import_args_valid(args) {
            eprintln!("Usage: picsou import-archive <input.picsou-archive> [--replace]");
            return 1;
        }
    }
    let database = match resolve_database(env) {
        Ok(database) => database,
        Err(message) => {
            eprintln!("Database command failed; database state was not accepted.");
            eprintln!("Command: {command}");
            eprintln!("Reason: {message}");
            return 1;
        }
    };
    if command == "export-archive" {
        return run_export_archive(database, Path::new(&args[0]), env).await;
    }
    if command == "import-archive" {
        let replace = args.iter().any(|a| a == "--replace");
        let input = args.iter().find(|a| *a != "--replace").map(Path::new);
        return run_import_archive(database, input.unwrap_or(Path::new("")), replace, env).await;
    }
    let DatabaseConfig::Sqlite(target) = database;
    match apply_sqlite(command, &target).await {
        Ok(()) => 0,
        Err(lines) => {
            eprintln!("Migration command failed; database state was not accepted.");
            eprintln!("Command: {command}");
            for line in lines {
                eprintln!("{line}");
            }
            1
        }
    }
}

fn resolve_database(env: &Env) -> Result<DatabaseConfig, String> {
    let var = |key: &str| env.get(key).map(str::trim).filter(|v| !v.is_empty());
    let Some(raw_url) = var("DATABASE_URL").or_else(|| var("SPRING_DATASOURCE_URL")) else {
        return Err("DATABASE_URL or SPRING_DATASOURCE_URL is required.".to_owned());
    };
    DatabaseConfig::parse(raw_url).map_err(|e| e.to_string())
}

async fn apply_sqlite(command: &str, target: &SqliteTarget) -> Result<(), Vec<String>> {
    let path = match target {
        SqliteTarget::File(path) => path.clone(),
        SqliteTarget::InMemory => {
            return Err(vec![
                "Reason: SQLite maintenance commands require a file-backed database URL".to_owned(),
            ]);
        }
    };
    if command == "verify" && !path.exists() {
        return Err(vec![
            "Reason: SQLite database file does not exist".to_owned(),
        ]);
    }
    let command = command.to_owned();
    let sq = tokio::task::spawn_blocking(move || SqliteDb::open(&path))
        .await
        .map_err(|e| vec![format!("Reason: blocking SQLite open failed: {e}")])?
        .map_err(|e| vec![format!("Reason: {e}")])?;
    let sq_for_task = sq.clone();
    let outcome = tokio::task::spawn_blocking(move || -> Result<(), Vec<String>> {
        if command == "migrate" {
            sq_for_task
                .migrate()
                .map_err(|e| vec![format!("Reason: {e}")])?;
        }
        sq_for_task
            .verify_schema()
            .map_err(|e| vec![format!("Schema validation: {e}")])?;
        Ok(())
    })
    .await
    .map_err(|e| vec![format!("Reason: blocking SQLite task failed: {e}")])?;
    sq.close().await;
    outcome
}

fn is_help_flag(args: &[String]) -> bool {
    args.iter().any(|a| a == "--help" || a == "-h")
}

fn import_args_valid(args: &[String]) -> bool {
    let files = args.iter().filter(|a| *a != "--replace").count();
    let flags = args.len() - files;
    files == 1 && flags <= 1
}

fn report_archive_failure(what: &str, error: &ArchiveError) -> i32 {
    eprintln!("{what} failed.");
    eprintln!("Reason: {error}");
    1
}

async fn run_export_archive(database: DatabaseConfig, output: &Path, env: &Env) -> i32 {
    const WHAT: &str = "Archive export";
    let passphrase = match archive::passphrase(env) {
        Ok(passphrase) => passphrase,
        Err(err) => return report_archive_failure(WHAT, &err),
    };
    let outcome = match database {
        DatabaseConfig::Sqlite(SqliteTarget::File(path)) => {
            archive::export_archive(ExportSource::Sqlite(&path), output, &passphrase, env).await
        }
        DatabaseConfig::Sqlite(SqliteTarget::InMemory) => {
            eprintln!("{WHAT} failed.");
            eprintln!("Reason: SQLite maintenance commands require a file-backed database URL");
            return 1;
        }
    };
    match outcome {
        Ok(report) => {
            println!(
                "Archived {} tables ({} rows, source {}, encryption key{}) to {}.",
                report.tables,
                report.rows,
                report.source_engine.as_str(),
                if report.enablebanking_key {
                    " and Enable Banking key"
                } else {
                    ""
                },
                output.display(),
            );
            0
        }
        Err(err) => report_archive_failure(WHAT, &err),
    }
}

async fn run_import_archive(
    database: DatabaseConfig,
    input: &Path,
    replace: bool,
    env: &Env,
) -> i32 {
    const WHAT: &str = "Archive import";
    let passphrase = match archive::passphrase(env) {
        Ok(passphrase) => passphrase,
        Err(err) => return report_archive_failure(WHAT, &err),
    };
    let (target, destination) = match &database {
        DatabaseConfig::Sqlite(SqliteTarget::File(path)) => {
            (ImportTarget::Sqlite(path), path.display().to_string())
        }
        DatabaseConfig::Sqlite(SqliteTarget::InMemory) => {
            eprintln!("{WHAT} failed.");
            eprintln!("Reason: SQLite maintenance commands require a file-backed database URL");
            return 1;
        }
    };
    match archive::import_archive_into(input, target, &passphrase, replace, env).await {
        Ok(report) => {
            println!(
                "Imported {} tables ({} rows) into {destination}.",
                report.tables, report.rows
            );
            if let Some(dir) = &report.backup_dir {
                println!("Previous keys and data moved to {}.", dir.display());
            }
            0
        }
        Err(err) => report_archive_failure(WHAT, &err),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn help_flag_prints_usage_without_touching_database_or_files() {
        let empty_env = Env::default();
        for cmd in ["export-archive", "import-archive"] {
            assert_eq!(
                run_with_args(cmd, &["--help".to_owned()], &empty_env).await,
                0,
                "{cmd} --help"
            );
            assert_eq!(
                run_with_args(cmd, &["-h".to_owned()], &empty_env).await,
                0,
                "{cmd} -h"
            );
        }
        // Explicit relative paths such as `./--help` are treated as filenames, not help flags.
        assert!(!is_help_flag(&["./--help".to_owned()]));
        assert_eq!(
            run_with_args("export-archive", &["./--help".to_owned()], &empty_env).await,
            1
        );
    }
}
