//! The tree a server is built from, carried in this program: the files of `server/` (its links
//! followed, only what the build and the bundle need), the name a server knows them by, and
//! the tar that stages them. The server builds what the tar holds, so the same files give the
//! same name on every machine, and a server that holds that name holds that build.

use std::collections::HashSet;

use drydock_core::error::{Error, Result};
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{CommitSha, ReleaseVersion, ServerRelease, Sha256};

pub struct File<'a> {
    /// Where the file is in the tree: relative, with `/`, at most 100 bytes.
    pub path: &'a str,
    /// 0755 or 0644.
    pub mode: u32,
    pub bytes: &'a [u8],
}

// Written by build.rs, sorted by path.
static FILES: &[File<'static>] = include!(concat!(env!("OUT_DIR"), "/server_tree_files.rs"));

pub fn files() -> &'static [File<'static>] {
    FILES
}

/// The name of the tree this program carries.
pub fn name() -> CommitSha {
    name_of(FILES)
}

// Written by build.rs: the SHA-256 of the release's server program for x86_64 and for aarch64.
const RELEASE_HASHES: Option<(&str, &str)> =
    include!(concat!(env!("OUT_DIR"), "/release_hashes.rs"));

/// The release this program was built for: the version of this crate and the hashes of its
/// server programs. `None` for a build from a clone, whose server builds the tree itself.
pub fn release() -> Option<ServerRelease> {
    RELEASE_HASHES.map(|(x86_64, aarch64)| {
        let valid = "build.rs checked the hashes and the crate version is a release version";
        ServerRelease {
            version: ReleaseVersion::try_from(env!("CARGO_PKG_VERSION").to_owned()).expect(valid),
            sha256_x86_64: Sha256::try_from(x86_64.to_owned()).expect(valid),
            sha256_aarch64: Sha256::try_from(aarch64.to_owned()).expect(valid),
        }
    })
}

/// The tar of the tree this program carries.
pub fn tar() -> Result<Vec<u8>> {
    tar_of(FILES)
}

/// The first 40 hex digits of the SHA-256 of the files, each framed by the length of its path,
/// its path, its mode, the length of its bytes and its bytes (numbers big-endian), so that
/// no byte can move between a path and a content unseen. The name is a `CommitSha` because the
/// server program keeps the name of its build in that type; it is not the id of a git commit.
pub fn name_of(tree: &[File]) -> CommitSha {
    let mut framed = Vec::new();
    for file in tree {
        framed.extend((file.path.len() as u64).to_be_bytes());
        framed.extend(file.path.as_bytes());
        framed.extend(file.mode.to_be_bytes());
        framed.extend((file.bytes.len() as u64).to_be_bytes());
        framed.extend(file.bytes);
    }
    CommitSha::try_from(sha256_hex(&framed)[..40].to_owned()).expect("a SHA-256 is lowercase hex")
}

const BLOCK: usize = 512;
// The ustar name field; a longer path would need a field the server's `tar -x` reads
// differently on another system.
const NAME_MAX: usize = 100;

/// A ustar archive of the files and the folders above them, owned by root, with no times:
/// extracting it never depends on the person or the day that made it.
pub fn tar_of(tree: &[File]) -> Result<Vec<u8>> {
    let mut out = Vec::new();
    let mut made = HashSet::new();
    for file in tree {
        for (at, _) in file.path.match_indices('/') {
            let folder = &file.path[..=at];
            if made.insert(folder) {
                out.extend(header(folder, 0o755, 0, b'5')?);
            }
        }
        out.extend(header(file.path, file.mode, file.bytes.len(), b'0')?);
        out.extend(file.bytes);
        out.resize(out.len().next_multiple_of(BLOCK), 0);
    }
    out.resize(out.len() + 2 * BLOCK, 0);
    Ok(out)
}

fn header(name: &str, mode: u32, size: usize, kind: u8) -> Result<[u8; BLOCK]> {
    if name.len() > NAME_MAX {
        return Err(Error::failure(format!(
            "{name} is longer than {NAME_MAX} bytes, the most the name of a tar entry holds"
        )));
    }
    let mut head = [0u8; BLOCK];
    head[..name.len()].copy_from_slice(name.as_bytes());
    octal(&mut head[100..108], u64::from(mode));
    octal(&mut head[108..116], 0); // owner
    octal(&mut head[116..124], 0); // group
    octal(&mut head[124..136], size as u64);
    octal(&mut head[136..148], 0); // time
    head[148..156].fill(b' '); // the checksum is of the header with spaces here
    head[156] = kind;
    head[257..263].copy_from_slice(b"ustar\0");
    head[263..265].copy_from_slice(b"00");
    let sum: u32 = head.iter().map(|&byte| u32::from(byte)).sum();
    head[148..156].copy_from_slice(format!("{sum:06o}\0 ").as_bytes());
    Ok(head)
}

// `value` in octal, zero-padded to the field less its closing NUL.
fn octal(field: &mut [u8], value: u64) {
    let digits = field.len() - 1;
    field[..digits].copy_from_slice(format!("{value:0digits$o}").as_bytes());
}
