//! What the walk of a tree the program carries takes from a folder: only what a server or a
//! toolchain is built from, with the same modes on every machine, through the links that put the
//! crates' sources in the server's tree.

mod support;

use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::Path;

use drydock::tree_walk::{not_tracked, walk};
use support::Scratch;

fn put(root: &Path, path: &str, mode: u32) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("{path}\n")).unwrap();
    fs::set_permissions(&file, fs::Permissions::from_mode(mode)).unwrap();
}

fn link(root: &Path, path: &str, target: &str) {
    let file = root.join(path);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    symlink(target, file).unwrap();
}

fn walked(root: &Path) -> Vec<(String, u32)> {
    walk(root, &[])
        .unwrap()
        .into_iter()
        .map(|entry| (entry.path, entry.mode))
        .collect()
}

#[test]
fn only_the_files_a_tree_is_built_from_are_taken() {
    let scratch = Scratch::new();
    let root = scratch.path("tree");
    for path in [
        "flake.nix",
        "flake.lock",
        "setup.sh",
        "toolchain.sh",
        "Cargo.toml",
        "Cargo.lock",
        "src/a.rs",
        "home/h.nix",
        "units/u.service",
        "machine/values.json",
        "src/deeper/b.rs",
        // Left out: no allowed name or extension, or a name that starts with a dot.
        "other.sh",
        "README.md",
        "notes.txt",
        "image.png",
        "Makefile",
        "src/Cargo.toml.bak",
        ".DS_Store",
        ".hidden/c.rs",
        "src/.d.rs",
    ] {
        put(&root, path, 0o644);
    }

    let paths: Vec<String> = walked(&root).into_iter().map(|(path, _)| path).collect();

    assert_eq!(
        paths,
        [
            "Cargo.lock",
            "Cargo.toml",
            "flake.lock",
            "flake.nix",
            "home/h.nix",
            "machine/values.json",
            "setup.sh",
            "src/a.rs",
            "src/deeper/b.rs",
            "toolchain.sh",
            "units/u.service",
        ]
    );
}

#[test]
fn a_file_has_mode_0755_when_anyone_may_run_it_and_0644_otherwise() {
    let scratch = Scratch::new();
    let root = scratch.path("server");
    let rows = [
        ("a.rs", 0o600, 0o644),
        ("b.rs", 0o664, 0o644),
        ("c.rs", 0o444, 0o644),
        ("d.rs", 0o700, 0o755),
        ("e.rs", 0o777, 0o755),
        ("f.rs", 0o710, 0o755),
        ("g.rs", 0o650, 0o755),
        ("h.rs", 0o605, 0o755),
    ];
    for (path, on_disk, _) in rows {
        put(&root, path, on_disk);
    }

    let modes: Vec<(String, u32)> = rows
        .iter()
        .map(|(path, _, mode)| (path.to_string(), *mode))
        .collect();

    assert_eq!(walked(&root), modes);
}

#[test]
fn a_link_is_followed_to_the_file_or_folder_it_names_and_the_files_keep_the_links_path() {
    let scratch = Scratch::new();
    put(&scratch.0, "crate/src/lib.rs", 0o644);
    put(&scratch.0, "crate/src/deep/mod.rs", 0o644);
    put(&scratch.0, "crate/Cargo.toml", 0o755);
    let root = scratch.path("server");
    link(&root, "tool/src", "../../crate/src");
    link(&root, "tool/Cargo.toml", "../../crate/Cargo.toml");

    let entries = walk(&root, &["tool/src", "tool/Cargo.toml"]).unwrap();

    let seen: Vec<(&str, u32, String)> = entries
        .iter()
        .map(|entry| {
            let content = fs::read_to_string(&entry.source).unwrap();
            (entry.path.as_str(), entry.mode, content)
        })
        .collect();
    assert_eq!(
        seen,
        [
            ("tool/Cargo.toml", 0o755, "crate/Cargo.toml\n".to_owned()),
            (
                "tool/src/deep/mod.rs",
                0o644,
                "crate/src/deep/mod.rs\n".to_owned()
            ),
            ("tool/src/lib.rs", 0o644, "crate/src/lib.rs\n".to_owned()),
        ]
    );
}

#[test]
fn a_link_that_points_nowhere_is_an_error_that_names_it() {
    for (case, path) in [("a folder", "tool/src"), ("a file", "tool/Cargo.toml")] {
        let scratch = Scratch::new();
        let root = scratch.path("server");
        put(&root, "flake.nix", 0o644);
        link(&root, path, "../../gone");

        let error = walk(&root, &[]).unwrap_err();

        assert!(error.contains(path), "{case}: {error}");
        assert!(error.contains("points nowhere"), "{case}: {error}");
    }
}

#[test]
fn a_file_or_folder_where_a_link_is_expected_is_refused() {
    let scratch = Scratch::new();
    let root = scratch.path("server");
    put(&root, "twin/Cargo.toml", 0o644);
    put(&root, "twin/src/lib.rs", 0o644);

    for expected in ["twin/Cargo.toml", "twin/src", "missing/src"] {
        let error = walk(&root, &[expected]).unwrap_err();

        assert!(error.contains(expected), "{expected}: {error}");
        assert!(error.contains("link"), "{expected}: {error}");
    }
}

#[test]
fn a_file_git_does_not_track_or_that_lies_outside_the_repository_is_named() {
    let scratch = Scratch::new();
    let repository = scratch.path("repository");
    put(&repository, "server/flake.nix", 0o644);
    put(&repository, "crates/c/tracked.rs", 0o644);
    put(&repository, "crates/c/scratch.rs", 0o644);
    put(&scratch.path("outside"), "other.rs", 0o644);
    link(
        &repository,
        "server/c/tracked.rs",
        "../../crates/c/tracked.rs",
    );
    link(
        &repository,
        "server/c/scratch.rs",
        "../../crates/c/scratch.rs",
    );
    link(
        &repository,
        "server/c/other.rs",
        "../../../outside/other.rs",
    );
    let repository = fs::canonicalize(repository).unwrap();
    let entries = walk(&repository.join("server"), &[]).unwrap();

    let named = not_tracked(
        &entries,
        &repository,
        "server/flake.nix\0crates/c/tracked.rs\0",
    );

    assert_eq!(named, ["c/other.rs", "c/scratch.rs"]);
}
