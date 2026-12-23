//! The toolchain's tree, carried in this program beside the server's: the files of `toolchain/`
//! (only what the switch reads) and their name. It is named and packed as the
//! server's tree is; each name covers only its own folder's files, so a change in one tree leaves
//! the other's name as it was.

use drydock_core::types::CommitSha;

use crate::server_tree::{File, name_of};

/// The tree's lock of nixpkgs and Home Manager: the pin a switch installs from.
pub const LOCK: &str = "flake.lock";

// Written by build.rs, sorted by path.
static FILES: &[File<'static>] = include!(concat!(env!("OUT_DIR"), "/toolchain_tree_files.rs"));

pub fn files() -> &'static [File<'static>] {
    FILES
}

/// The lock this program carries.
pub fn lock() -> &'static [u8] {
    (FILES.iter())
        .find(|file| file.path == LOCK)
        .expect("build.rs carries the tree's lock")
        .bytes
}

/// The files with `lock` in place of the carried one.
pub fn with_lock(lock: &[u8]) -> Vec<File<'_>> {
    (FILES.iter())
        .map(|file| File {
            bytes: if file.path == LOCK { lock } else { file.bytes },
            ..*file
        })
        .collect()
}

/// The name of the tree with `lock` as its lock: it moves with the pin.
pub fn name_with(lock: &[u8]) -> CommitSha {
    name_of(&with_lock(lock))
}
