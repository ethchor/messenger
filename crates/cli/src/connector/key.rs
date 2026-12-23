//! The key to a connector's copy of the chats: in the Mac's Keychain, and
//! elsewhere, for now, in a file only its owner can read.

use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::Mutex,
};

use anyhow::{bail, Context, Result};

const LENGTH: usize = 32;

pub struct Key {
    place: Place,
    /// Read once: the Keychain may ask the person each time.
    known: Mutex<Option<Vec<u8>>>,
}

enum Place {
    File(PathBuf),
    #[cfg(target_os = "macos")]
    Keychain {
        /// The folder it opens: each has its own.
        account: String,
    },
}

impl Key {
    /// `file` if it's to be kept in one; otherwise where this system keeps
    /// such things.
    pub fn of(dir: &Path, file: Option<PathBuf>) -> Self {
        let place = match file {
            Some(file) => Place::File(file),
            #[cfg(target_os = "macos")]
            None => Place::Keychain { account: dir.to_string_lossy().into_owned() },
            #[cfg(not(target_os = "macos"))]
            None => Place::File(dir.join("key")),
        };
        Self { place, known: Mutex::new(None) }
    }

    /// The key; a new one if there's nothing it has to open yet.
    pub fn get(&self, anything_yet: bool) -> Result<Vec<u8>> {
        let mut known = self.known.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(key) = known.as_ref() {
            return Ok(key.clone());
        }
        let key = match self.read()? {
            Some(key) if key.len() == LENGTH => key,
            Some(_) => bail!("the key to this connection is damaged"),
            None if anything_yet => {
                bail!("the key to this connection is gone, and without it nothing here can be read")
            }
            None => {
                let mut key = vec![0; LENGTH];
                getrandom::fill(&mut key).map_err(|e| anyhow::anyhow!("no randomness: {e}"))?;
                self.keep(&key)?;
                key
            }
        };
        *known = Some(key.clone());
        Ok(key)
    }

    /// Reads it anew the next time: another program may have started over.
    pub fn doubt(&self) {
        *self.known.lock().unwrap_or_else(|e| e.into_inner()) = None;
    }

    #[cfg(target_os = "macos")]
    const SERVICE: &str = "Messenger Connector";
    /// `errSecItemNotFound`.
    #[cfg(target_os = "macos")]
    const NOT_THERE: i32 = -25300;

    fn read(&self) -> Result<Option<Vec<u8>>> {
        match &self.place {
            Place::File(file) => match std::fs::read(file) {
                Ok(key) => Ok(Some(key)),
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e).with_context(|| format!("reading the key in {}", file.display())),
            },
            #[cfg(target_os = "macos")]
            Place::Keychain { account } => {
                match security_framework::passwords::get_generic_password(Self::SERVICE, account) {
                    Ok(key) => Ok(Some(key)),
                    Err(e) if e.code() == Self::NOT_THERE => Ok(None),
                    Err(e) => bail!("the Keychain didn't give out this connection's key: {e}"),
                }
            }
        }
    }

    fn keep(&self, key: &[u8]) -> Result<()> {
        match &self.place {
            Place::File(file) => {
                let mut options = std::fs::OpenOptions::new();
                options.write(true).create_new(true);
                #[cfg(unix)]
                std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                let mut out = options.open(file).with_context(|| format!("keeping the key in {}", file.display()))?;
                out.write_all(key)?;
                Ok(out.sync_all()?)
            }
            #[cfg(target_os = "macos")]
            Place::Keychain { account } => {
                security_framework::passwords::set_generic_password(Self::SERVICE, account, key)
                    .context("keeping this connection's key in the Keychain")
            }
        }
    }

    /// Once there's nothing left for it to open.
    pub fn forget(&self) -> Result<()> {
        self.doubt();
        match &self.place {
            Place::File(file) => match std::fs::remove_file(file) {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e).context("removing the key"),
                _ => Ok(()),
            },
            #[cfg(target_os = "macos")]
            Place::Keychain { account } => {
                match security_framework::passwords::delete_generic_password(Self::SERVICE, account) {
                    Err(e) if e.code() != Self::NOT_THERE => bail!("removing the key from the Keychain: {e}"),
                    _ => Ok(()),
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_in_a_file() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("key");
        let key = Key::of(dir.path(), Some(file.clone()));
        let made = key.get(false).unwrap();
        assert_eq!((made.len(), key.get(true).unwrap()), (LENGTH, made.clone()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        }
        // Another program finds the same.
        assert_eq!(Key::of(dir.path(), Some(file.clone())).get(true).unwrap(), made);
        key.forget().unwrap();
        assert!(!file.exists());
        assert!(key.get(true).is_err(), "a new one wouldn't open what's there");
        assert_ne!(key.get(false).unwrap(), made);
    }
}
