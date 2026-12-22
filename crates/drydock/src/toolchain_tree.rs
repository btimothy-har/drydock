//! The toolchain's tree, carried in this program beside the server's: the files of `toolchain/`
//! (only what the switch reads), their name and their tar. It is named and packed as the
//! server's tree is; each name covers only its own folder's files, so a change in one tree leaves
//! the other's name as it was.

use drydock_core::error::Result;
use drydock_core::types::CommitSha;

use crate::server_tree::{File, name_of, tar_of};

// Written by build.rs, sorted by path.
static FILES: &[File<'static>] = include!(concat!(env!("OUT_DIR"), "/toolchain_tree_files.rs"));

pub fn files() -> &'static [File<'static>] {
    FILES
}

/// The name of the toolchain tree this program carries.
pub fn name() -> CommitSha {
    name_of(FILES)
}

/// The tar of the toolchain tree this program carries.
pub fn tar() -> Result<Vec<u8>> {
    tar_of(FILES)
}
