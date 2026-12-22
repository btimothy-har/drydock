//! The toolchain's tree: the files of `toolchain/` this program carries beside the server's tree,
//! each tree with a name of its own.

mod support;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::{Command, Stdio};

use drydock::server_tree::{File, name_of};
use drydock::toolchain_tree::{files, name, tar};
use drydock::tree_walk::walk;
use drydock_core::sha256::sha256_hex;
use support::Scratch;

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

fn put(root: &Path, path: &str, mode: u32, bytes: &[u8]) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
}

// The name of the tree the walk takes from `root`, as the program names a tree it carries.
fn name_at(root: &Path) -> String {
    let read: Vec<(String, u32, Vec<u8>)> = walk(root, &[])
        .unwrap()
        .into_iter()
        .map(|entry| (entry.path, entry.mode, fs::read(entry.source).unwrap()))
        .collect();
    let files: Vec<File> = read
        .iter()
        .map(|(path, mode, bytes)| File {
            path,
            mode: *mode,
            bytes,
        })
        .collect();
    name_of(&files).to_string()
}

#[test]
fn the_tar_unpacks_to_the_toolchain_folder_under_the_name_the_program_gives_it() {
    let scratch = Scratch::new();
    let out = scratch.path("out");
    fs::create_dir(&out).unwrap();
    let mut child = Command::new("tar")
        .args(["-x", "-p", "-C"])
        .arg(&out)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(&tar().unwrap())
        .unwrap();
    assert!(child.wait().unwrap().success());

    let folder = name_at(&repository().join("toolchain"));
    assert_eq!(name_at(&out), folder, "the unpacked tar");
    assert_eq!(name().to_string(), folder, "the program's name");
}

#[test]
fn the_toolchain_tree_this_program_carries_is_every_file_git_tracks_in_the_toolchain_folder() {
    let listed = Command::new("git")
        .arg("-C")
        .arg(repository())
        .args(["ls-files", "-s", "toolchain"])
        .output()
        .unwrap();
    // `git ls-files -s` prints `<mode> <object> <stage>\t<path>`.
    let tracked: Vec<(String, u32, String)> = String::from_utf8(listed.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let (meta, path) = line.split_once('\t').unwrap();
            let mode = if meta.starts_with("100755") {
                0o755
            } else {
                0o644
            };
            let bytes = fs::read(repository().join(path)).unwrap();
            (
                path["toolchain/".len()..].to_owned(),
                mode,
                sha256_hex(&bytes),
            )
        })
        .collect();

    let carried: Vec<(String, u32, String)> = files()
        .iter()
        .map(|file| (file.path.to_owned(), file.mode, sha256_hex(file.bytes)))
        .collect();
    assert_eq!(carried, tracked);
}

#[test]
fn toolchain_sh_is_the_only_file_of_the_toolchain_tree_that_may_run() {
    let runnable: Vec<&str> = files()
        .iter()
        .filter(|file| file.mode == 0o755)
        .map(|file| file.path)
        .collect();

    assert_eq!(runnable, ["toolchain.sh"]);
}

#[test]
fn a_change_in_one_tree_leaves_the_name_of_the_other() {
    type Change = fn(&Path);
    let rows: [(&str, Change, &str); 2] = [
        (
            "a toolchain file changed",
            |r| put(r, "toolchain/profiles/base.nix", 0o644, b"changed"),
            "server",
        ),
        (
            "a server file changed",
            |r| put(r, "server/flake.nix", 0o644, b"changed"),
            "toolchain",
        ),
    ];

    for (case, change, other) in rows {
        let scratch = Scratch::new();
        let root = scratch.path("repository");
        put(&root, "server/flake.nix", 0o644, b"server flake");
        put(&root, "server/setup.sh", 0o755, b"setup");
        put(&root, "toolchain/flake.nix", 0o644, b"toolchain flake");
        put(&root, "toolchain/profiles/base.nix", 0o644, b"base");
        put(&root, "toolchain/toolchain.sh", 0o755, b"switch");
        let before = name_at(&root.join(other));

        change(&root);

        assert_eq!(name_at(&root.join(other)), before, "{case}");
    }
}
