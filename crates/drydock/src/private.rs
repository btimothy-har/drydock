//! A folder only its owner can enter, made for one piece of plaintext or ciphertext and
//! removed when it goes out of scope, and the random characters its name is made of.

use std::fs::{self, DirBuilder, File};
use std::io::Read;
use std::os::unix::fs::{DirBuilderExt, MetadataExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use drydock_core::error::{Error, Result};
use drydock_core::files;

const ALPHABET: &[u8; 36] = b"abcdefghijklmnopqrstuvwxyz0123456789";

// A folder this old was left by a program that could not clean up.
const STALE: Duration = Duration::from_secs(24 * 60 * 60);

/// `len` random characters of `[a-z0-9]` from the system's random source.
pub fn random_chars(len: usize) -> Result<String> {
    let mut random = File::open("/dev/urandom")
        .map_err(|e| Error::failure(format!("cannot read /dev/urandom: {e}")))?;
    let mut text = String::with_capacity(len);
    let mut byte = [0u8; 1];
    while text.len() < len {
        random
            .read_exact(&mut byte)
            .map_err(|e| Error::failure(format!("cannot read /dev/urandom: {e}")))?;
        // 252 is the largest multiple of 36 below 256: no character is likelier than another.
        if byte[0] < 252 {
            text.push(ALPHABET[usize::from(byte[0]) % 36] as char);
        }
    }
    Ok(text)
}

pub struct PrivateDir(PathBuf);

impl PrivateDir {
    /// A new folder of mode 0700 under the system's temporary folder, named `prefix`, a dash
    /// and 12 unpredictable characters. It is never reused: a name that exists is an error.
    pub fn new(prefix: &str) -> Result<PrivateDir> {
        let path = std::env::temp_dir().join(format!("{prefix}-{}", random_chars(12)?));
        DirBuilder::new()
            .mode(0o700)
            .create(&path)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", path.display())))?;
        Ok(PrivateDir(path))
    }

    /// Removes the folders beside this one that carry the same prefix, belong to the same
    /// user and were last changed more than a day ago: what a program killed past handling
    /// left behind. It is best effort; a folder that cannot be removed stays.
    pub fn remove_stale(&self) {
        let base = self.0.parent().expect("a folder of the temporary folder");
        let name = self.0.file_name().expect("a folder has a name");
        let name = name.to_string_lossy();
        let prefix = &name[..name.rfind('-').map_or(0, |dash| dash + 1)];
        let (Ok(own), Ok(entries)) = (fs::metadata(&self.0), fs::read_dir(base)) else {
            return;
        };
        for entry in entries.flatten() {
            if !entry.file_name().to_string_lossy().starts_with(prefix) {
                continue;
            }
            let stale = fs::symlink_metadata(entry.path()).is_ok_and(|meta| {
                meta.uid() == own.uid()
                    && meta
                        .modified()
                        .ok()
                        .and_then(|changed| SystemTime::now().duration_since(changed).ok())
                        .is_some_and(|age| age > STALE)
            });
            if stale {
                let _ = fs::remove_dir_all(entry.path());
            }
        }
    }

    /// Where `name` is in the folder, for a program that makes the file itself.
    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// Writes `bytes` to `name` in the folder with mode 0600.
    pub fn write(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let path = self.0.join(name);
        files::write_atomic(&path, bytes, 0o600, 0o700)?;
        Ok(path)
    }
}

impl Drop for PrivateDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
