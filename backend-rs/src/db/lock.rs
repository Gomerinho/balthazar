//! `<db>.lock`: keeps an archive import and a running server from opening the same file together.

use std::path::{Path, PathBuf};

use super::error::{Error, Result};

/// Companion advisory lock path for a file-backed SQLite database (`<db>.lock`).
///
/// [`super::Db::open`] holds a shared lock on this file for its lifetime; offline maintenance
/// commands that replace the database file (such as `db::archive::import_archive`) take an
/// exclusive lock so startup cannot open a half-replaced database and an import cannot move
/// files out from under a running server.
pub(crate) fn db_lock_path(db_path: &Path) -> PathBuf {
    let mut name = db_path.as_os_str().to_os_string();
    name.push(".lock");
    PathBuf::from(name)
}

fn open_db_lock_file(db_path: &Path) -> Result<std::fs::File, Error> {
    let lock_path = db_lock_path(db_path);
    let mut options = std::fs::OpenOptions::new();
    options.read(true).write(true).create(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    Ok(options.open(&lock_path)?)
}

/// Acquires a shared non-blocking advisory lock on `<db_path>.lock`, failing with
/// [`Error::Locked`] if an exclusive holder (such as `import_archive`) owns it.
///
/// The shared lock only guards against an offline archive import: a filesystem that cannot
/// create or lock `<db>.lock` (some network or FUSE mounts) must not stop the server from
/// starting or a SQLite export from running, so non-`WouldBlock` errors are logged and the
/// caller proceeds without the lock.
pub(crate) fn try_lock_db_shared(db_path: &Path) -> Result<Option<std::fs::File>, Error> {
    let file = match open_db_lock_file(db_path) {
        Ok(file) => file,
        Err(e) => {
            tracing::warn!(error = %e, "cannot create the SQLite lock file; opening without it");
            return Ok(None);
        }
    };
    match file.try_lock_shared() {
        Ok(()) => Ok(Some(file)),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Locked(db_path.to_path_buf())),
        Err(std::fs::TryLockError::Error(e)) => {
            tracing::warn!(error = %e, "cannot lock the SQLite lock file; opening without it");
            Ok(None)
        }
    }
}

/// Acquires an exclusive non-blocking advisory lock on `<db_path>.lock`, failing with
/// [`Error::Locked`] if any [`super::Db`] handle or another exclusive caller holds it.
pub(crate) fn try_lock_db_exclusive(db_path: &Path) -> Result<std::fs::File, Error> {
    let file = open_db_lock_file(db_path)?;
    match file.try_lock() {
        Ok(()) => Ok(file),
        Err(std::fs::TryLockError::WouldBlock) => Err(Error::Locked(db_path.to_path_buf())),
        Err(std::fs::TryLockError::Error(e)) => Err(Error::Io(e)),
    }
}
