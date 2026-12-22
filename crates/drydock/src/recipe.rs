//! The OpenTofu recipes the binary carries: the files of `recipe/server/` (a server's) and
//! of `recipe/volume/` (a volume's), embedded when it is built, and the name that tells one
//! version of them from another.

use drydock_core::error::{Error, Result};
use drydock_core::sha256::sha256_hex;

include!(concat!(env!("OUT_DIR"), "/recipe_files.rs"));
include!(concat!(env!("OUT_DIR"), "/volume_files.rs"));

/// The files of the server's recipe by name, in name order.
pub fn files() -> &'static [(&'static str, &'static [u8])] {
    FILES
}

pub fn hash() -> RecipeHash {
    RecipeHash::of(FILES)
}

/// The files of the volume's recipe by name, in name order: a recipe of its own, so that the
/// servers' recipe folder, named by its hash, does not change with it.
pub fn volume_files() -> &'static [(&'static str, &'static [u8])] {
    VOLUME_FILES
}

/// The name of a recipe's folder: a SHA-256 as 64 lower-case hex digits, so it cannot name a
/// place outside the state folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RecipeHash(String);

impl RecipeHash {
    pub fn parse(text: &str) -> Result<RecipeHash> {
        let hex = |b: u8| matches!(b, b'0'..=b'9' | b'a'..=b'f');
        if text.len() == 64 && text.bytes().all(hex) {
            Ok(RecipeHash(text.to_owned()))
        } else {
            Err(Error::failure(
                "a recipe hash is 64 lower-case hexadecimal digits",
            ))
        }
    }

    /// The hash of `files`: each name and its length frame the bytes, so no two lists of files
    /// give the same input to the digest.
    pub fn of(files: &[(&str, &[u8])]) -> RecipeHash {
        let mut framed = Vec::new();
        for (name, bytes) in files {
            framed.extend(format!("{name}\0{}\0", bytes.len()).into_bytes());
            framed.extend_from_slice(bytes);
        }
        RecipeHash(sha256_hex(&framed))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}
