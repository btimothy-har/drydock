//! The remote texts of the toolchain, run by `sh` in a home of the test's own: the marker names
//! only a switch that ended well, a switch takes the tree it is sent alone, a second switch while
//! one runs is refused at once, and the marker reads empty where no switch ended well.

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use common::{Standins, wait_until};
use drydock_core::paths::EXIT_LOCK_BUSY;
use drydock_core::process::{toolchain_cmd, toolchain_marker_cmd};
use drydock_core::types::{CommitSha, Sha256};

const TREE: &str = "0123456789abcdef0123456789abcdef01234567";
const VALUES: &str = "89abcdef0123456789abcdef0123456789abcdef0123456789abcdef01234567";

// A tar holding `toolchain.sh` as `script`.
fn tar_of(dir: &Path, script: &str) -> Vec<u8> {
    let tree = dir.join("tree");
    fs::create_dir_all(&tree).unwrap();
    fs::write(tree.join("toolchain.sh"), script).unwrap();
    Command::new("tar")
        .args(["-c", "-C"])
        .arg(&tree)
        .arg("toolchain.sh")
        .output()
        .unwrap()
        .stdout
}

// The switch as the server's login shell runs it, in `home`, with `bin` first on the PATH.
fn switch(home: &Path, bin: &Path, tar: &[u8]) -> Output {
    let text = toolchain_cmd(
        &CommitSha::try_from(TREE.to_owned()).unwrap(),
        &Sha256::try_from(VALUES.to_owned()).unwrap(),
    );
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    let mut child = Command::new("sh")
        .args(["-c", text.as_str()])
        .env("HOME", home)
        .env("PATH", path)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(tar).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn the_marker_names_a_switch_only_once_it_ended_well() {
    for (case, script, marker) in [
        ("ends well", "exit 0\n", Some(format!("{TREE}\n{VALUES}\n"))),
        ("fails", "echo broken >&2; exit 3\n", None),
        ("stops halfway", "kill -TERM $$\n", None),
    ] {
        let standins = Standins::new();
        let home = standins.dir.join("home");
        let state = home.join(".local/state/drydock");
        fs::create_dir_all(state.join("toolchain")).unwrap();
        fs::write(state.join("toolchain.applied"), "an earlier switch\n").unwrap();
        fs::write(state.join("toolchain/stale.nix"), "an earlier tree\n").unwrap();
        // macOS has no `flock`; the lock is the busy test's, which runs on Linux.
        let bin = standins.dir.join("bin");
        fs::create_dir_all(&bin).unwrap();
        if cfg!(not(target_os = "linux")) {
            standins.script("bin/flock", "#!/bin/sh\nexit 0\n");
        }

        let out = switch(&home, &bin, &tar_of(&standins.dir, script));

        assert_eq!(out.status.success(), marker.is_some(), "{case}: {out:?}");
        assert_eq!(
            fs::read_to_string(state.join("toolchain.applied")).ok(),
            marker,
            "{case}"
        );
        assert!(!state.join("toolchain/stale.nix").exists(), "{case}");
    }
}

#[test]
fn the_marker_reads_as_its_text_or_as_nothing_where_none_was_written() {
    for (case, marker) in [("written", "tree\nvalues\n"), ("never written", "")] {
        let standins = Standins::new();
        let state = standins.dir.join(".local/state/drydock");
        fs::create_dir_all(&state).unwrap();
        if !marker.is_empty() {
            fs::write(state.join("toolchain.applied"), marker).unwrap();
        }

        let out = Command::new("sh")
            .args(["-c", toolchain_marker_cmd().as_str()])
            .env("HOME", &standins.dir)
            .output()
            .unwrap();

        assert!(out.status.success(), "{case}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), marker, "{case}");
    }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn a_switch_while_another_runs_is_refused_at_once_with_the_busy_status() {
    let standins = Standins::new();
    let home = standins.dir.join("home");
    let held = standins.dir.join("held");
    let first = tar_of(
        &standins.dir,
        &format!("touch {}; exec sleep 10\n", held.display()),
    );
    let bin = standins.dir.join("bin");
    let (home_1, bin_1) = (home.clone(), bin.clone());
    let holder = std::thread::spawn(move || switch(&home_1, &bin_1, &first));
    wait_until("the first switch holds the lock", || held.exists());

    let second = switch(&home, &bin, &tar_of(&standins.dir, "exit 0\n"));

    assert_eq!(second.status.code(), Some(EXIT_LOCK_BUSY));
    drop(holder);
}
