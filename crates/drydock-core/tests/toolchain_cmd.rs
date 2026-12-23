//! The remote texts of the toolchain, run by `sh` in a home of the test's own: the marker names
//! only a switch that ended well, a switch takes the tree it is sent alone, a second switch while
//! one runs is refused at once and goes ahead once only what the first started runs on, the
//! marker reads empty where no switch ended well, the lists file is read and put in place, and
//! `~/.gitconfig` is read and put in place.

mod common;

use std::fs;
use std::io::Write;
use std::path::Path;
use std::process::{Command, Output, Stdio};

use common::{Standins, wait_until};
use drydock_core::paths::EXIT_LOCK_BUSY;
use drydock_core::process::{
    gitconfig_cmd, put_gitconfig_cmd, put_toolchain_lists_cmd, toolchain_cmd, toolchain_marker,
    toolchain_marker_cmd, toolchain_read_cmd,
};
use drydock_core::types::{CommitSha, Sha256};

fn tree() -> CommitSha {
    CommitSha::try_from("0123456789abcdef0123456789abcdef01234567".to_owned()).unwrap()
}

fn values() -> Sha256 {
    Sha256::try_from("89abcdef0123456789abcdef0123456789abcdef0123456789abcdef01234567".to_owned())
        .unwrap()
}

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
    let text = toolchain_cmd(&tree(), &values());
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
        (
            "ends well",
            "exit 0\n",
            Some(toolchain_marker(&tree(), &values())),
        ),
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
fn the_marker_reads_after_the_lists_as_its_text_and_its_trees_lock_or_as_nothing_where_none_was_written()
 {
    for (case, lists, marker, lock, read) in [
        (
            "written",
            None,
            Some("tree\nvalues\n"),
            "{}\n",
            "none 0\ntree\nvalues\n{}\n",
        ),
        (
            "written, no lock",
            None,
            Some("tree\nvalues\n"),
            "",
            "none 0\ntree\nvalues\n",
        ),
        (
            "written, with a lists file",
            Some("{}\n"),
            Some("tree\nvalues\n"),
            "{}\n",
            "file 3\n{}\ntree\nvalues\n{}\n",
        ),
        ("never written", None, None, "{}\n", "none 0\n"),
        ("written empty", None, Some(""), "{}\n", "none 0\n"),
    ] {
        let standins = Standins::new();
        let state = standins.dir.join(".local/state/drydock");
        fs::create_dir_all(state.join("toolchain")).unwrap();
        if let Some(lists) = lists {
            fs::create_dir_all(standins.dir.join(".config/drydock")).unwrap();
            fs::write(standins.dir.join(".config/drydock/toolchain.json"), lists).unwrap();
        }
        if let Some(marker) = marker {
            fs::write(state.join("toolchain.applied"), marker).unwrap();
        }
        if !lock.is_empty() {
            fs::write(state.join("toolchain/flake.lock"), lock).unwrap();
        }

        let out = Command::new("sh")
            .args(["-c", toolchain_marker_cmd().as_str()])
            .env("HOME", &standins.dir)
            .output()
            .unwrap();

        assert!(out.status.success(), "{case}: {out:?}");
        assert_eq!(String::from_utf8_lossy(&out.stdout), read, "{case}");
    }
}

// The read as the server's login shell runs it, in the stand-ins' home. A server has GNU stat;
// macOS's takes other flags.
fn read(standins: &Standins) -> Output {
    let bin = standins.dir.join("bin");
    fs::create_dir_all(&bin).unwrap();
    if cfg!(not(target_os = "linux")) {
        standins.script("bin/stat", "#!/bin/sh\necho 1797000000\n");
    }
    let path = format!("{}:{}", bin.display(), std::env::var("PATH").unwrap());
    Command::new("sh")
        .args(["-c", toolchain_read_cmd().as_str()])
        .env("HOME", &standins.dir)
        .env("PATH", path)
        .output()
        .unwrap()
}

#[test]
fn the_read_gives_the_markers_time_and_the_lock_after_the_lists_nothing_where_none_was_written_and_fails_where_it_cannot_be_read()
 {
    // (case, the marker (`None`: a folder in its place), the lock, what is read after the lists
    // and the time line: `None` when the read fails, empty when it prints nothing)
    for (case, marker, lock, read_after) in [
        ("written", Some("tree\nvalues\n"), "{}\n", Some("{}\n")),
        ("written, no lock", Some("tree\nvalues\n"), "", Some("")),
        ("never written", Some(""), "{}\n", Some("")),
        ("unreadable", None, "{}\n", None),
    ] {
        let standins = Standins::new();
        let state = standins.dir.join(".local/state/drydock");
        fs::create_dir_all(state.join("toolchain")).unwrap();
        match marker {
            Some("") => {}
            Some(text) => fs::write(state.join("toolchain.applied"), text).unwrap(),
            None => fs::create_dir_all(state.join("toolchain.applied/folder")).unwrap(),
        }
        if !lock.is_empty() {
            fs::write(state.join("toolchain/flake.lock"), lock).unwrap();
        }

        let out = read(&standins);

        let printed = String::from_utf8_lossy(&out.stdout);
        let got = out.status.success().then(|| {
            let rest = printed.strip_prefix("none 0\n").expect(&printed);
            match rest.split_once('\n') {
                Some((time, rest)) => {
                    assert!(time.parse::<u64>().is_ok(), "{case}: {printed}");
                    rest.to_owned()
                }
                None => rest.to_owned(),
            }
        });
        assert_eq!(got.as_deref(), read_after, "{case}");
    }
}

#[test]
fn the_read_gives_the_lists_file_byte_for_byte_else_the_installed_trees_values_once_a_switch_ended_well_and_says_where_the_file_cannot_be_read()
 {
    const FILE: &str = "{\n  \"profiles\": [\"desk\"], \"note\": \"é\"\n}\n\n";
    const VALUES: &str = r#"{"version":1,"profiles":["base","private"],"packages":[]}"#;
    // (case, the lists file (`None`: a folder in its place; `Some("->")`: a link to nothing), the
    // tree's values, the marker, what the lists part reads: `None` when the read fails)
    for (case, file, values, marker, lists) in [
        (
            "a file, with line breaks and a byte that is no letter of ASCII",
            Some(FILE),
            VALUES,
            true,
            Some(format!("file 42\n{FILE}")),
        ),
        (
            "no file, a switch ended well",
            Some(""),
            VALUES,
            true,
            Some(format!("tree 57\n{VALUES}")),
        ),
        (
            "no file, the tree of a switch that did not end",
            Some(""),
            VALUES,
            false,
            Some("none 0\n".to_owned()),
        ),
        ("neither", Some(""), "", false, Some("none 0\n".to_owned())),
        (
            "a file that cannot be read",
            None,
            VALUES,
            true,
            Some("unreadable 0\n".to_owned()),
        ),
        (
            "a link to nothing",
            Some("->"),
            VALUES,
            true,
            Some("unreadable 0\n".to_owned()),
        ),
    ] {
        let standins = Standins::new();
        let state = standins.dir.join(".local/state/drydock");
        let config = standins.dir.join(".config/drydock");
        fs::create_dir_all(state.join("toolchain/machine")).unwrap();
        fs::create_dir_all(&config).unwrap();
        match file {
            Some("") => {}
            Some("->") => {
                std::os::unix::fs::symlink("gone", config.join("toolchain.json")).unwrap()
            }
            Some(text) => fs::write(config.join("toolchain.json"), text).unwrap(),
            None => fs::create_dir_all(config.join("toolchain.json/folder")).unwrap(),
        }
        if !values.is_empty() {
            fs::write(state.join("toolchain/machine/values.json"), values).unwrap();
        }
        if marker {
            fs::write(state.join("toolchain.applied"), "tree\nvalues\n").unwrap();
        }

        let out = read(&standins);

        let printed = String::from_utf8_lossy(&out.stdout);
        let got = out.status.success().then(|| match &lists {
            Some(lists) => printed[..lists.len().min(printed.len())].to_owned(),
            None => printed.into_owned(),
        });
        assert_eq!(got, lists, "{case}");
    }
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn a_second_switch_is_refused_while_the_first_runs_and_not_by_what_it_left_running() {
    for (case, first, busy) in [
        (
            "the first still running",
            "touch \"$HELD\"; exec sleep 10\n",
            true,
        ),
        (
            "the first ended, leaving a process",
            "sleep 10 >/dev/null 2>&1 & touch \"$HELD\"\n",
            false,
        ),
    ] {
        let standins = Standins::new();
        let home = standins.dir.join("home");
        let held = standins.dir.join("held");
        let first = tar_of(
            &standins.dir,
            &first.replace("$HELD", &held.display().to_string()),
        );
        let bin = standins.dir.join("bin");
        let (home_1, bin_1) = (home.clone(), bin.clone());
        let holder = std::thread::spawn(move || switch(&home_1, &bin_1, &first));
        wait_until("the first switch got going", || held.exists());
        if !busy {
            holder.join().unwrap();
        }

        let second = switch(&home, &bin, &tar_of(&standins.dir, "exit 0\n"));

        let expected = if busy { EXIT_LOCK_BUSY } else { 0 };
        assert_eq!(second.status.code(), Some(expected), "{case}: {second:?}");
    }
}

#[test]
fn gitconfig_reads_as_its_text_as_nothing_where_there_is_none_and_fails_where_it_cannot_be_read() {
    for (case, held, read) in [
        (
            "a file",
            Some("[user]\n\tname = Test One\n"),
            Some("[user]\n\tname = Test One\n"),
        ),
        ("none", None, Some("")),
        ("a folder", Some(""), None),
    ] {
        let standins = Standins::new();
        let path = standins.dir.join(".gitconfig");
        match held {
            Some("") => fs::create_dir(&path).unwrap(),
            Some(text) => fs::write(&path, text).unwrap(),
            None => {}
        }

        let out = Command::new("sh")
            .args(["-c", gitconfig_cmd().as_str()])
            .env("HOME", &standins.dir)
            .output()
            .unwrap();

        let got = out
            .status
            .success()
            .then(|| String::from_utf8_lossy(&out.stdout).into_owned());
        assert_eq!(got.as_deref(), read, "{case}");
    }
}

#[test]
fn put_gitconfig_leaves_a_plain_file_of_its_input_keeping_a_files_mode_and_a_links_target() {
    use std::os::unix::fs::PermissionsExt;
    // What ~/.gitconfig is before, and the mode it has after.
    for (case, before, mode) in [
        ("a private file", "file", 0o600),
        ("none", "none", 0o644),
        ("a link", "link", 0o644),
    ] {
        let standins = Standins::new();
        let path = standins.dir.join(".gitconfig");
        let target = standins.dir.join("target");
        fs::write(&target, "old\n").unwrap();
        match before {
            "file" => {
                fs::write(&path, "old\n").unwrap();
                fs::set_permissions(&path, fs::Permissions::from_mode(0o600)).unwrap();
            }
            "link" => std::os::unix::fs::symlink(&target, &path).unwrap(),
            _ => {}
        }
        fs::write(standins.dir.join(".gitconfig.new"), "left by a cut run").unwrap();

        let mut put = Command::new("sh")
            .args(["-c", put_gitconfig_cmd().as_str()])
            .env("HOME", &standins.dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        put.stdin.take().unwrap().write_all(b"new\n").unwrap();
        let done = put.wait().unwrap();

        assert!(done.success(), "{case}");
        let meta = fs::symlink_metadata(&path).unwrap();
        assert!(meta.is_file(), "{case}");
        assert_eq!(meta.permissions().mode() & 0o777, mode, "{case}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "new\n", "{case}");
        assert_eq!(fs::read_to_string(&target).unwrap(), "old\n", "{case}");
        assert!(!standins.dir.join(".gitconfig.new").exists(), "{case}");
    }
}

#[test]
fn put_toolchain_lists_leaves_a_private_file_of_its_input_in_place_of_the_old_one() {
    use std::os::unix::fs::PermissionsExt;
    // What ~/.config/drydock holds before: nothing, or an old file and what a cut run left.
    for (case, before) in [("no folder", false), ("an old file", true)] {
        let standins = Standins::new();
        let config = standins.dir.join(".config/drydock");
        let path = config.join("toolchain.json");
        if before {
            fs::create_dir_all(&config).unwrap();
            fs::write(&path, "old\n").unwrap();
            fs::write(config.join("toolchain.json.new"), "left by a cut run").unwrap();
            fs::set_permissions(
                config.join("toolchain.json.new"),
                fs::Permissions::from_mode(0o644),
            )
            .unwrap();
        }

        let mut put = Command::new("sh")
            .args(["-c", put_toolchain_lists_cmd().as_str()])
            .env("HOME", &standins.dir)
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        put.stdin.take().unwrap().write_all(b"{}\n").unwrap();
        let done = put.wait().unwrap();

        assert!(done.success(), "{case}");
        let meta = fs::symlink_metadata(&path).unwrap();
        assert_eq!(meta.permissions().mode() & 0o777, 0o600, "{case}");
        assert_eq!(fs::read_to_string(&path).unwrap(), "{}\n", "{case}");
        assert!(!config.join("toolchain.json.new").exists(), "{case}");
    }
}
