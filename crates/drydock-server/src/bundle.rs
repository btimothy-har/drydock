//! Installing the stage's tree as the bundle: a root-owned copy that nobody else can write,
//! swapped in whole.

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use drydock_core::error::{Error, Result};
use drydock_core::types::CommitSha;

/// What a tree must have to be a drydock tree: the script that switches the profile and the
/// unit the platform enables.
pub const SETUP: &str = "setup.sh";
pub const UNIT_FILE: &str = "units/drydock-secrets.service";

/// Whether `bundle` is the install of `commit`.
pub fn is_current(bundle: &Path, commit: &CommitSha) -> bool {
    fs::read_to_string(bundle.join("COMMIT")).is_ok_and(|text| text.trim_end() == commit.as_str())
}

/// Replaces `bundle` with a copy of `tree`, which is refused unless it is a real folder with
/// the files of a drydock tree. The copy has no setuid, setgid or sticky bit, no write for group
/// or other, and a `COMMIT` file holding `commit` whatever the tree had under that name.
pub fn install(tree: &Path, commit: &CommitSha, bundle: &Path) -> Result<()> {
    let is_file = |name: &str| fs::symlink_metadata(tree.join(name)).is_ok_and(|m| m.is_file());
    let real_dir = fs::symlink_metadata(tree).is_ok_and(|m| m.is_dir());
    if !(real_dir && is_file(SETUP) && is_file(UNIT_FILE)) {
        return Err(Error::failure(format!(
            "{} is not a drydock tree",
            tree.display()
        )));
    }
    let failed = |e: io::Error| Error::failure(format!("cannot install the bundle: {e}"));
    let parent = bundle.parent().unwrap_or(Path::new("/"));
    let (new, old) = (
        parent.join(".drydock-bundle.new"),
        parent.join(".drydock-bundle.old"),
    );
    for leftover in [&new, &old] {
        let _ = fs::remove_dir_all(leftover);
    }
    copy_tree(tree, &new).map_err(failed)?;
    // A link under this name would send the write below somewhere else.
    let _ = fs::remove_file(new.join("COMMIT"));
    fs::write(new.join("COMMIT"), format!("{commit}\n")).map_err(failed)?;
    if bundle.symlink_metadata().is_ok() {
        fs::rename(bundle, &old).map_err(failed)?;
    }
    fs::rename(&new, bundle).map_err(failed)?;
    let _ = fs::remove_dir_all(&old);
    Ok(())
}

// Copies files, folders and links without following a link, each with its mode through `safe`.
// A folder gets its mode last so that a read-only one can still be filled.
fn copy_tree(from: &Path, to: &Path) -> io::Result<()> {
    fs::create_dir(to)?;
    for entry in fs::read_dir(from)? {
        let entry = entry?;
        let (path, target) = (entry.path(), to.join(entry.file_name()));
        let kind = entry.file_type()?;
        if kind.is_dir() {
            copy_tree(&path, &target)?;
        } else if kind.is_symlink() {
            symlink(fs::read_link(&path)?, &target)?;
        } else if kind.is_file() {
            fs::copy(&path, &target)?;
            let mode = entry.metadata()?.permissions().mode();
            fs::set_permissions(&target, Permissions::from_mode(safe(mode, false)))?;
        } else {
            return Err(io::Error::other(format!(
                "{} is not a file, a folder or a link",
                path.display()
            )));
        }
    }
    let mode = fs::metadata(from)?.permissions().mode();
    fs::set_permissions(to, Permissions::from_mode(safe(mode, true)))
}

// `chmod u-s,g-s,o-t,go-w,a+rX` of a mode.
fn safe(mode: u32, dir: bool) -> u32 {
    let mode = (mode & 0o755) | 0o444;
    if dir || mode & 0o111 != 0 {
        mode | 0o111
    } else {
        mode
    }
}
