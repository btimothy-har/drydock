//! The files of a tree this program carries: the server's, found in `server/` through the links
//! that put the crates' sources there, and the toolchain's, in `toolchain/`. The build script and
//! the crate both read this file, so it uses nothing but `std`.

use std::collections::HashSet;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

/// The links of `server/`, by path under it. Each stands for a file or folder of a crate that
/// exists once, under `crates/`; a copy in their place would fork the code.
pub const LINKS: [&str; 5] = [
    "drydock-core/Cargo.toml",
    "drydock-core/src",
    "drydock-server/Cargo.lock",
    "drydock-server/Cargo.toml",
    "drydock-server/src",
];

// A tree holds source, locks, values and its scripts; a stray editor or system file is not part
// of it, and must not change its name. `server/` holds none of the toolchain's scripts and
// no JSON, so the server tree's name does not depend on them.
const NAMES: [&str; 7] = [
    "flake.nix",
    "flake.lock",
    "setup.sh",
    "toolchain.sh",
    "store-clean-up.sh",
    "Cargo.toml",
    "Cargo.lock",
];
const EXTENSIONS: [&str; 5] = ["rs", "nix", "service", "timer", "json"];

#[derive(Debug)]
pub struct Entry {
    /// Where the file is in the tree: relative, with `/`.
    pub path: String,
    /// The file the bytes come from, with the links resolved.
    pub source: PathBuf,
    /// 0755 when anyone may run the file, 0644 otherwise, whatever the umask that made it.
    pub mode: u32,
}

/// The files of `root`, sorted by path, links followed. Names that start with a dot are
/// skipped. A dangling link, or a path of `links` that is not a link, is an error.
pub fn walk(root: &Path, links: &[&str]) -> Result<Vec<Entry>, String> {
    for link in links {
        let linked = fs::symlink_metadata(root.join(link)).is_ok_and(|m| m.is_symlink());
        if !linked {
            return Err(format!("{link} must be a link into the crates, and is not"));
        }
    }
    let mut entries = Vec::new();
    visit(root, "", &mut entries)?;
    entries.sort_by(|a, b| a.path.cmp(&b.path));
    Ok(entries)
}

/// The paths of `entries` whose files git does not track: `tracked` is the output of
/// `git ls-files -z` run in `repository`. A file that resolves outside `repository` is not
/// tracked either, so no link can reach out of it.
pub fn not_tracked(entries: &[Entry], repository: &Path, tracked: &str) -> Vec<String> {
    let tracked: HashSet<&str> = tracked.split('\0').collect();
    let is_tracked = |entry: &Entry| {
        let inside = entry.source.strip_prefix(repository).ok();
        inside
            .and_then(Path::to_str)
            .is_some_and(|path| tracked.contains(path))
    };
    entries
        .iter()
        .filter(|entry| !is_tracked(entry))
        .map(|entry| entry.path.clone())
        .collect()
}

fn visit(dir: &Path, prefix: &str, entries: &mut Vec<Entry>) -> Result<(), String> {
    let items = fs::read_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    for item in items {
        let item = item.map_err(|e| format!("{}: {e}", dir.display()))?;
        let name = item.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let path = format!("{prefix}{name}");
        let on_disk = item.path();
        let meta = fs::metadata(&on_disk).map_err(|e| {
            let dangling = fs::symlink_metadata(&on_disk).is_ok_and(|m| m.is_symlink());
            if dangling {
                format!("{path} is a link that points nowhere")
            } else {
                format!("{path}: {e}")
            }
        })?;
        if meta.is_dir() {
            visit(&on_disk, &format!("{path}/"), entries)?;
        } else if meta.is_file() && is_wanted(&name) {
            let source = fs::canonicalize(&on_disk).map_err(|e| format!("{path}: {e}"))?;
            let mode = if meta.permissions().mode() & 0o111 != 0 {
                0o755
            } else {
                0o644
            };
            entries.push(Entry { path, source, mode });
        }
    }
    Ok(())
}

fn is_wanted(name: &str) -> bool {
    NAMES.contains(&name)
        || Path::new(name)
            .extension()
            .is_some_and(|ext| EXTENSIONS.iter().any(|wanted| ext == *wanted))
}
