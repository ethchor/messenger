//! Has the system read the whole database as soon as it's opened.
//!
//! What a chat shows is all over the file. When nothing of it is in memory,
//! as after the phone was started, each piece comes from the disk by itself,
//! thousands of them for a page of a chat. Reading the file once from one end
//! to the other takes a fraction of that.

use std::{
    fs::File,
    io::{Read as _, Seek as _, SeekFrom},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::JoinHandle,
};

/// No more than this, and then the end of the file, where most of what's new
/// is.
const MOST: u64 = 128 << 20;
const PIECE: usize = 1 << 20;

/// What a database starts with if it isn't encrypted.
const PLAIN: &[u8] = b"SQLite format 3\0";

/// Keeps the file open, and has to be dropped after the connection: when a
/// process closes a file, it loses all its locks on it, SQLite's as well, and
/// another process could then take away what was written last.
pub(crate) struct ReadAhead {
    file: Arc<File>,
    stop: Arc<AtomicBool>,
    reading: Option<JoinHandle<()>>,
}

impl ReadAhead {
    /// Starts with the file at `path`, if there is one. One that isn't
    /// encrypted is left alone, as it's about to be replaced.
    pub(crate) fn of(path: &Path) -> Option<Self> {
        let file = Arc::new(File::open(path).ok()?);
        let mut start = [0; PLAIN.len()];
        (&*file).read_exact(&mut start).ok()?;
        if start == PLAIN {
            return None;
        }
        let stop = Arc::new(AtomicBool::new(false));
        let mut ahead = Self { file, stop, reading: None };
        let (file, stop) = (ahead.file.clone(), ahead.stop.clone());
        let read = move || {
            if let Err(e) = read(&file, &stop) {
                log::warn!("reading ahead: {e}");
            }
        };
        ahead.reading = std::thread::Builder::new().name("read-ahead".into()).spawn(read).ok();
        Some(ahead)
    }
}

impl Drop for ReadAhead {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(reading) = self.reading.take() {
            let _ = reading.join();
        }
    }
}

fn read(mut file: &File, stop: &AtomicBool) -> std::io::Result<()> {
    file.seek(SeekFrom::Start(file.metadata()?.len().saturating_sub(MOST)))?;
    let mut piece = vec![0; PIECE];
    while !stop.load(Ordering::Relaxed) && file.read(&mut piece)? > 0 {}
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use super::*;
    use crate::{store, Client};

    const KEY: [u8; 32] = [5; 32];

    /// The other process in the test below.
    #[test]
    #[ignore = "started by the test below"]
    fn somebody_else() {
        let path = std::env::var("MESSENGER_TEST_DB").unwrap();
        let conn = store::open_with_key(Path::new(&path), Some(&KEY)).unwrap();
        conn.close().unwrap();
    }

    /// Whoever closes the database last deletes its log. If our locks were
    /// gone, another process would take itself for the last one, and delete
    /// it while we still write to it.
    #[test]
    fn another_process_sees_that_its_still_open() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("messenger.db");
        drop(Client::open_with_key(dir.path(), "http://127.0.0.1:1", Some(&KEY)).unwrap());
        let client = Client::open_with_key(dir.path(), "http://127.0.0.1:1", Some(&KEY)).unwrap();
        {
            let mut state = client.lock().unwrap();
            store::meta_set(&state.conn, "a test", b"written").unwrap();
            let reading = state.ahead.as_mut().and_then(|ahead| ahead.reading.take());
            reading.expect("it reads ahead").join().unwrap();
        }
        let log = dir.path().join("messenger.db-wal");
        assert!(log.exists());

        let done = Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "ahead::tests::somebody_else"])
            .env("MESSENGER_TEST_DB", &path)
            .output()
            .unwrap();
        assert!(done.status.success(), "{}", String::from_utf8_lossy(&done.stdout));
        assert!(String::from_utf8_lossy(&done.stdout).contains("1 passed"));
        assert!(log.exists());

        let written = store::meta_get(&client.lock().unwrap().conn, "a test").unwrap();
        assert_eq!(written.as_deref(), Some(&b"written"[..]));
        drop(client);
        assert!(!log.exists());
    }

    #[test]
    fn it_reads_to_the_end_and_dropping_it_stops_that() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("long");
        let length = PIECE * 5 / 2;
        std::fs::write(&path, vec![1; length]).unwrap();
        let file = File::open(&path).unwrap();
        read(&file, &AtomicBool::new(true)).unwrap();
        assert_eq!((&file).stream_position().unwrap(), 0);
        read(&file, &AtomicBool::new(false)).unwrap();
        assert_eq!((&file).stream_position().unwrap(), length as u64);

        let ahead = ReadAhead::of(&path).unwrap();
        let stop = ahead.stop.clone();
        drop(ahead);
        assert!(stop.load(Ordering::Relaxed));
        assert_eq!(Arc::strong_count(&stop), 1);

        assert!(ReadAhead::of(&dir.path().join("none")).is_none());
        std::fs::write(&path, [PLAIN, &[0; 4096]].concat()).unwrap();
        assert!(ReadAhead::of(&path).is_none());
    }
}
