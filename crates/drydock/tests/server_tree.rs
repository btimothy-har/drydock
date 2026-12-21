//! The tree a server is built from: the files this program carries, the name a server knows
//! them by, and the tar that stages them.

mod support;

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

use drydock::server_tree::{File, files, name_of, tar, tar_of};
use drydock::tree_walk::{LINKS, walk};
use drydock_core::paths::{DRYDOCK_HOME, PLATFORM_USER};
use drydock_core::sha256::sha256_hex;
use support::Scratch;

type Tree = Vec<(String, u32, Vec<u8>)>;

fn server_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../server")
}

// The files under `root` as the program carries them: what the walk takes, with their bytes.
fn read_tree(root: &Path) -> Tree {
    walk(root, &[])
        .unwrap()
        .into_iter()
        .map(|entry| (entry.path, entry.mode, fs::read(entry.source).unwrap()))
        .collect()
}

fn carried() -> Tree {
    files()
        .iter()
        .map(|file| (file.path.to_owned(), file.mode, file.bytes.to_vec()))
        .collect()
}

fn named(tree: &Tree) -> String {
    let files: Vec<File> = tree
        .iter()
        .map(|(path, mode, bytes)| File {
            path,
            mode: *mode,
            bytes,
        })
        .collect();
    name_of(&files).to_string()
}

fn put(root: &Path, path: &str, mode: u32, bytes: &[u8]) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, bytes).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
}

fn write_tree(root: &Path) {
    put(root, "flake.nix", 0o644, b"flake");
    put(root, "setup.sh", 0o755, b"setup");
    put(root, "src/a.rs", 0o644, b"a");
}

fn symlinks_under(dir: &Path, prefix: &str, found: &mut Vec<String>) {
    for item in fs::read_dir(dir).unwrap() {
        let item = item.unwrap();
        let path = format!("{prefix}{}", item.file_name().to_string_lossy());
        let kind = item.file_type().unwrap();
        if kind.is_symlink() {
            found.push(path);
        } else if kind.is_dir() {
            symlinks_under(&item.path(), &format!("{path}/"), found);
        }
    }
}

#[test]
fn the_links_of_the_server_folder_are_the_ones_the_tree_names_and_each_stays_in_the_repository() {
    let mut found = Vec::new();
    symlinks_under(&server_dir(), "", &mut found);
    found.sort();

    let named = [
        "drydock-core/Cargo.toml",
        "drydock-core/src",
        "drydock-server/Cargo.lock",
        "drydock-server/Cargo.toml",
        "drydock-server/src",
    ];
    assert_eq!(found, named);
    assert_eq!(LINKS, named);
    let repository = fs::canonicalize(server_dir().join("..")).unwrap();
    for link in LINKS {
        let at = server_dir().join(link);
        assert_eq!(
            fs::read_link(&at).unwrap(),
            Path::new("../../crates").join(link),
            "{link} is not the relative link to the same path under crates/"
        );
        let target = fs::canonicalize(&at).unwrap_or_else(|e| panic!("{link} points nowhere: {e}"));
        assert!(
            target.starts_with(&repository),
            "{link} leaves the repository: {target:?}"
        );
    }
}

#[test]
fn the_tree_this_program_carries_is_what_the_server_folder_holds_with_its_links_followed() {
    let on_disk = read_tree(&server_dir());

    // A tree that is not most of the folder is a walk that found nothing.
    assert!(on_disk.len() > 30, "{} files", on_disk.len());
    assert_eq!(carried(), on_disk);
}

#[test]
fn setup_sh_is_the_only_file_of_the_tree_a_server_may_run() {
    let runnable: Vec<&str> = files()
        .iter()
        .filter(|file| file.mode == 0o755)
        .map(|file| file.path)
        .collect();

    assert_eq!(runnable, ["setup.sh"]);
}

#[test]
fn a_tree_has_the_name_its_framed_files_hash_to() {
    // The first 40 hex digits of the SHA-256 of each file's path length, path, mode, length and
    // bytes (numbers big-endian, of 8, 4 and 8 bytes), worked out outside this program.
    let rows: [(&str, Tree, &str); 3] = [
        (
            "no files",
            vec![],
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4",
        ),
        (
            "one file",
            vec![("a".to_owned(), 0o644, b"x".to_vec())],
            "0a79228f09aa3ee0bb694c21e274994452464f7e",
        ),
        (
            "two files",
            vec![
                ("a".to_owned(), 0o755, b"x".to_vec()),
                ("dir/b.rs".to_owned(), 0o644, Vec::new()),
            ],
            "26a9cc81c707fa4b848abaf92a686dc7d3762b34",
        ),
    ];

    for (case, tree, expected) in rows {
        assert_eq!(named(&tree), expected, "{case}");
    }
}

#[test]
fn the_name_changes_with_any_byte_path_or_mode_of_any_file_and_not_with_a_file_the_tree_leaves_out()
{
    let scratch = Scratch::new();
    let root = scratch.path("server");
    write_tree(&root);
    let before = named(&read_tree(&root));
    type Change = fn(&Path);
    let changes: [(&str, Change); 7] = [
        ("a byte of a file", |r| put(r, "src/a.rs", 0o644, b"b")),
        ("a byte of the last file", |r| {
            put(r, "setup.sh", 0o755, b"setuq")
        }),
        ("the length of a file", |r| put(r, "src/a.rs", 0o644, b"aa")),
        ("a path", |r| {
            fs::rename(r.join("src/a.rs"), r.join("src/b.rs")).unwrap()
        }),
        ("a mode", |r| put(r, "src/a.rs", 0o755, b"a")),
        ("a file added", |r| put(r, "src/c.rs", 0o644, b"")),
        ("a file removed", |r| {
            fs::remove_file(r.join("src/a.rs")).unwrap()
        }),
    ];

    for (case, change) in changes {
        let scratch = Scratch::new();
        let copy = scratch.path("server");
        write_tree(&copy);
        change(&copy);

        assert_ne!(named(&read_tree(&copy)), before, "{case}");
    }

    for left_out in ["README.md", ".DS_Store", "src/.a.rs.swp", "notes/n.txt"] {
        put(&root, left_out, 0o644, b"left out");
    }
    assert_eq!(
        named(&read_tree(&root)),
        before,
        "files the tree leaves out"
    );
}

#[test]
fn the_tar_holds_the_files_with_their_bytes_and_modes() {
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

    let extracted: Tree = walk(&out, &[])
        .unwrap()
        .into_iter()
        .map(|entry| {
            let mode = fs::metadata(&entry.source).unwrap().permissions().mode() & 0o777;
            (entry.path, mode, fs::read(entry.source).unwrap())
        })
        .collect();
    assert_eq!(extracted, carried());
}

#[test]
fn the_tar_is_ustar_with_the_folders_above_the_files_owned_by_root_and_with_no_time() {
    // The SHA-256 of the archive worked out outside this program: the folder `d/` (0755), then
    // `d/a` (0644, "x") and `setup.sh` (0755, empty); every header with owner, group and time 0,
    // the ustar magic and its checksum; contents padded to 512 bytes; two empty blocks at the end.
    let tree = [
        File {
            path: "d/a",
            mode: 0o644,
            bytes: b"x",
        },
        File {
            path: "setup.sh",
            mode: 0o755,
            bytes: b"",
        },
    ];

    let archive = tar_of(&tree).unwrap();

    assert_eq!(archive.len(), 3072);
    assert_eq!(
        sha256_hex(&archive),
        "42acf66b127903946ae3e2cf4b3b1d2563abe390943108e26ebd4456d39c2d9b"
    );
}

#[test]
fn a_path_over_one_hundred_bytes_cannot_be_in_the_tar_and_one_of_a_hundred_can() {
    let fits = format!("d/{}", "n".repeat(98));
    let too_long = format!("d/{}", "n".repeat(99));
    let file = |path| {
        [File {
            path,
            mode: 0o644,
            bytes: b"x",
        }]
    };

    assert_eq!(fits.len(), 100);
    assert!(tar_of(&file(&fits)).is_ok());
    let error = tar_of(&file(&too_long)).unwrap_err();
    assert!(error.message.contains(&too_long), "{}", error.message);
}

#[test]
fn the_flake_builds_the_profile_of_the_user_the_server_program_calls_the_platform_user() {
    let flake = files()
        .iter()
        .find(|file| file.path == "flake.nix")
        .unwrap();
    let flake = std::str::from_utf8(flake.bytes).unwrap();
    let value = |key: &str| {
        let rest = flake
            .lines()
            .find_map(|line| line.trim().strip_prefix(&format!("{key} = \"")))
            .unwrap_or_else(|| panic!("no {key} in the flake"));
        rest.trim_end_matches("\";").to_owned()
    };

    assert_eq!(value("username"), PLATFORM_USER);
    assert_eq!(value("homeDirectory"), DRYDOCK_HOME);
}

#[test]
fn the_example_prints_the_tar_and_nothing_else() {
    // Cargo may keep the test binaries apart from the target folder, so the example is not looked
    // for beside this one: cargo builds it if it is not built and runs it.
    let out = Command::new(env!("CARGO"))
        .args(["run", "--quiet", "--locked", "--example", "server_tree"])
        .current_dir(env!("CARGO_MANIFEST_DIR"))
        .output()
        .unwrap();

    assert!(out.status.success());
    assert_eq!(out.stdout, tar().unwrap());
}
