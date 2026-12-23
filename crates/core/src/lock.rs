//! One program at a time in a data folder.
//!
//! The apps never need this: the system runs one of each. But every Claude
//! app starts a connector of its own, and they share one folder.

use std::{path::Path, sync::Mutex, time::Duration};

use rusqlite::{Connection, ErrorCode};

use crate::{Error, Result};

/// Held until it's dropped, or its program ends in whatever way.
#[derive(Debug)]
pub struct FolderLock {
    // Behind a mutex only so that threads can share the lock.
    _held: Mutex<Connection>,
}

impl FolderLock {
    /// Waits for `dir` to be free, at most `wait`. `None` if it wasn't.
    pub fn take(dir: &Path, wait: Duration) -> Result<Option<Self>> {
        // SQLite knows how to lock a file on every system, and what to do
        // when a program dies with the lock.
        let conn = Connection::open(dir.join("lock.db"))?;
        conn.busy_timeout(wait)?;
        match conn.execute_batch("BEGIN EXCLUSIVE") {
            Ok(()) => Ok(Some(Self { _held: Mutex::new(conn) })),
            Err(e) if e.sqlite_error_code() == Some(ErrorCode::DatabaseBusy) => Ok(None),
            Err(e) => Err(Error::from(e)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_at_a_time() {
        let dir = tempfile::tempdir().unwrap();
        let first = FolderLock::take(dir.path(), Duration::ZERO).unwrap();
        assert!(first.is_some());
        assert!(FolderLock::take(dir.path(), Duration::from_millis(50)).unwrap().is_none());
        let path = dir.path().to_path_buf();
        let waiting = std::thread::spawn(move || FolderLock::take(&path, Duration::from_secs(10)).unwrap().is_some());
        std::thread::sleep(Duration::from_millis(100));
        drop(first);
        assert!(waiting.join().unwrap(), "it's let in once the first is done");
    }
}
