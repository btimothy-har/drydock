//! The toolchain's tree: the files of `toolchain/` this program carries beside the server's tree,
//! the name it gives them and the tar that holds them.

mod support;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Stdio};

use drydock::server_tree::{File, name_of, tar_of};
use drydock::toolchain_tree::{files, lock, name_with};
use drydock::tree_walk::walk;
use drydock_core::sha256::sha256_hex;
use support::Scratch;

fn repository() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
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

// A script or file a profile reads, but the walk leaves out, would fail the switch on the machine.
#[test]
fn the_program_carries_every_file_of_the_toolchain_folder() {
    let listed = Command::new("git")
        .arg("-C")
        .arg(repository().join("toolchain"))
        .arg("ls-files")
        .output()
        .unwrap();
    assert!(listed.status.success());
    let listed = String::from_utf8(listed.stdout).unwrap();
    let mut tracked: Vec<&str> = listed.lines().collect();
    tracked.sort_unstable();
    let mut carried: Vec<&str> = files().iter().map(|file| file.path).collect();
    carried.sort_unstable();
    assert_eq!(carried, tracked);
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
        .write_all(&tar_of(files()).unwrap())
        .unwrap();
    assert!(child.wait().unwrap().success());

    let folder = name_at(&repository().join("toolchain"));
    assert_eq!(name_at(&out), folder, "the unpacked tar");
    assert_eq!(name_with(lock()).to_string(), folder, "the program's name");
}

#[test]
fn the_toolchain_tree_this_program_carries_is_every_file_git_tracks_in_the_toolchain_folder() {
    let listed = Command::new("git")
        .arg("-C")
        .arg(repository())
        .args(["ls-files", "-s", "toolchain"])
        .output()
        .unwrap();
    assert!(listed.status.success(), "git ls-files failed");
    // `git ls-files -s` prints `<mode> <object> <stage>\t<path>`.
    let tracked: Vec<(String, u32, String)> = String::from_utf8(listed.stdout)
        .unwrap()
        .lines()
        .map(|line| {
            let (meta, path) = line.split_once('\t').unwrap();
            let mode = match &meta[..6] {
                "100755" => 0o755,
                "100644" => 0o644,
                other => panic!("{path} is tracked with mode {other}, not as a plain file"),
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
