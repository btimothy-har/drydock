//! `drydock update` against a fake release folder: the script the program carries runs with
//! stand-ins for curl and uname, on a program in a scratch folder. No network.

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::{PermissionsExt, symlink};
use std::path::PathBuf;
use std::process::Command;

use common::Standins;
use drydock::commands::update;
use drydock_core::error::{Error, Result};
use drydock_core::process::Runner;

const OLD: &str = "the old program\n";
const NEW: &str = "the new program\n";

// The real `sh`, with the stand-ins first on its PATH and what it says kept in `said`.
const SH: &str = r#"#!/bin/sh
d=${0%/*}
PATH="$d:$PATH" exec /bin/sh "$@" >"$d/said" 2>&1
"#;

// curl as `curl -f` is: the list is printed, a file is copied to where -o says, and one that is
// not there ends 22. `cut` names a file of which only the start arrives before the connection
// is lost, and `stop` one during which the script is told to end.
const CURL: &str = r#"#!/bin/sh
d=${0%/*}
prev=
for a in "$@"; do [ "$prev" = -o ] && out=$a; prev=$a; done
echo "$a" >>"$d/urls"
name=${a##*/}
case $a in
  *releases\?per_page=1) cat "$d/list.json" || exit 22 ;;
  *)
    [ -f "$d/release.$name" ] || exit 22
    if [ "$(cat "$d/cut" 2>/dev/null)" = "$name" ]; then printf 'the ne' >"$out"; exit 18; fi
    if [ "$(cat "$d/stop" 2>/dev/null)" = "$name" ]; then printf 'the ne' >"$out"; kill -s TERM "$PPID"; exit 0; fi
    cat "$d/release.$name" >"$out" ;;
esac
"#;

const UNAME: &str = r#"#!/bin/sh
case $1 in -s) echo Darwin ;; -m) echo arm64 ;; esac
"#;

struct Rig {
    standins: Standins,
}

impl Rig {
    // A drydock in a folder of its own, and a release `tag` whose sums match its program.
    fn new(tag: &str) -> Rig {
        let standins = Standins::new();
        standins.script("sh", SH);
        standins.script("curl", CURL);
        standins.script("uname", UNAME);
        fs::create_dir(standins.dir.join("bin")).unwrap();
        standins.script("bin/drydock", OLD);
        let rig = Rig { standins };
        rig.set("list.json", &format!(r#"[{{"tag_name": "{tag}"}}]"#));
        rig.set("release.drydock-aarch64-macos", NEW);
        let sum = Command::new("shasum")
            .args(["-a", "256"])
            .arg(rig.path("release.drydock-aarch64-macos"))
            .output()
            .unwrap();
        let sum = String::from_utf8(sum.stdout).unwrap();
        let sum = sum.split_whitespace().next().unwrap();
        rig.set(
            "release.SHA256SUMS",
            &format!("{sum}  drydock-aarch64-macos\n"),
        );
        rig
    }

    fn path(&self, name: &str) -> PathBuf {
        self.standins.dir.join(name)
    }

    fn set(&self, name: &str, text: &str) {
        fs::write(self.path(name), text).unwrap();
    }

    fn update(&self, program: &str, version: &str) -> Result<()> {
        let dir = self.standins.dir.clone();
        let runner = Runner::mac_with(move |name| match name {
            "DRYDOCK_SH" => Some(OsString::from(dir.join("sh"))),
            "DRYDOCK_CURL" => Some(OsString::from(dir.join("curl"))),
            _ => None,
        });
        update::run(true, &self.path(program), version, &runner)
    }

    fn said(&self) -> String {
        self.standins.recorded("said").unwrap_or_default()
    }

    fn requests(&self) -> usize {
        self.standins
            .recorded("urls")
            .map_or(0, |u| u.lines().count())
    }

    fn program(&self) -> String {
        fs::read_to_string(self.path("bin/drydock")).unwrap()
    }

    fn folder(&self) -> Vec<String> {
        let mut names: Vec<String> = fs::read_dir(self.path("bin"))
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        names
    }

    fn assert_updated(&self) {
        assert_eq!(self.program(), NEW);
        let mode = fs::metadata(self.path("bin/drydock"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o755);
    }
}

fn unfinished() -> Result<()> {
    Err(Error::failure("the update did not finish"))
}

#[test]
fn a_newer_release_replaces_the_program_and_says_what_to_do_next() {
    // (the version there is, the newest tag): numbers are compared, not text.
    for (have, tag) in [("0.7.0", "v0.8.0"), ("0.9.0", "v0.10.0")] {
        let rig = Rig::new(tag);

        assert_eq!(rig.update("bin/drydock", have), Ok(()), "{}", rig.said());

        rig.assert_updated();
        assert_eq!(rig.folder(), ["drydock"]);
        let said = rig.said();
        let newest = &tag[1..];
        assert!(said.contains(&format!(
            "You have drydock {have}; the newest release is {newest}."
        )));
        assert!(said.contains(
            "Servers get what is new with `u` on the screen, or `drydock server update <name>`."
        ));
        let urls = rig.standins.recorded("urls").unwrap();
        assert!(urls.contains(&format!("/releases/download/{tag}/drydock-aarch64-macos")));
    }
}

#[test]
fn through_a_link_the_file_it_points_to_is_replaced_and_the_link_stays() {
    let rig = Rig::new("v0.8.0");
    fs::create_dir(rig.path("elsewhere")).unwrap();
    symlink(rig.path("bin/drydock"), rig.path("elsewhere/dd")).unwrap();

    assert_eq!(
        rig.update("elsewhere/dd", "0.7.0"),
        Ok(()),
        "{}",
        rig.said()
    );

    rig.assert_updated();
    let link = fs::symlink_metadata(rig.path("elsewhere/dd")).unwrap();
    assert!(link.file_type().is_symlink());
}

#[test]
fn the_same_release_or_an_older_one_changes_nothing_and_downloads_nothing() {
    for (have, tag) in [
        ("0.8.0", "v0.8.0"),
        ("0.8.1", "v0.8.0"),
        ("0.10.0", "v0.9.0"),
        ("1.0.0", "v0.9.9"),
    ] {
        let rig = Rig::new(tag);

        assert_eq!(rig.update("bin/drydock", have), Ok(()), "{}", rig.said());

        assert_eq!(rig.program(), OLD, "{have} {tag}");
        assert_eq!(rig.requests(), 1, "only the list is asked for");
        assert!(
            rig.said().to_lowercase().contains("nothing to change"),
            "{}",
            rig.said()
        );
    }
}

#[test]
fn a_bad_or_missing_download_leaves_the_old_program() {
    // (what goes wrong, the file of the rig, what it then holds, what is said)
    let rows = [
        (
            "a wrong checksum",
            "release.drydock-aarch64-macos",
            Some("not what the sums name\n"),
            "does not match its checksum",
        ),
        (
            "no program in the release",
            "release.drydock-aarch64-macos",
            None,
            "could not download",
        ),
        (
            "no sums in the release",
            "release.SHA256SUMS",
            None,
            "could not download",
        ),
        (
            "no line for the program",
            "release.SHA256SUMS",
            Some("\n"),
            "has no line for",
        ),
        (
            "a program cut off",
            "cut",
            Some("drydock-aarch64-macos"),
            "could not download",
        ),
        (
            "sums cut off",
            "cut",
            Some("SHA256SUMS"),
            "could not download",
        ),
        ("no answer", "list.json", None, "could not ask GitHub"),
    ];
    for (name, file, holds, want) in rows {
        let rig = Rig::new("v0.8.0");
        match holds {
            Some(text) => rig.set(file, text),
            None => fs::remove_file(rig.path(file)).unwrap(),
        }

        assert_eq!(rig.update("bin/drydock", "0.7.0"), unfinished(), "{name}");

        assert_eq!(rig.program(), OLD, "{name}");
        assert_eq!(rig.folder(), ["drydock"], "{name}");
        assert!(rig.said().contains(want), "{name}: {}", rig.said());
    }
}

#[test]
fn a_folder_that_cannot_be_written_to_is_named_with_what_to_do() {
    let rig = Rig::new("v0.8.0");
    let mode = |mode| fs::set_permissions(rig.path("bin"), fs::Permissions::from_mode(mode));
    mode(0o555).unwrap();

    let ran = rig.update("bin/drydock", "0.7.0");
    mode(0o755).unwrap();

    assert_eq!(ran, unfinished());
    assert_eq!(rig.program(), OLD);
    assert_eq!(rig.requests(), 1, "nothing is downloaded");
    let folder = fs::canonicalize(rig.path("bin")).unwrap();
    let said = rig.said();
    assert!(
        said.contains(&format!("cannot write to {}", folder.display())),
        "{said}"
    );
    assert!(said.contains("run install.sh"), "{said}");
}

#[test]
fn a_stop_during_the_download_leaves_the_old_program() {
    let rig = Rig::new("v0.8.0");
    rig.set("stop", "drydock-aarch64-macos");

    assert_eq!(rig.update("bin/drydock", "0.7.0"), unfinished());

    assert_eq!(rig.program(), OLD);
    assert_eq!(rig.folder(), ["drydock"]);
}

#[test]
fn a_kill_while_the_new_program_is_written_leaves_the_old_one_and_a_second_run_finishes() {
    let rig = Rig::new("v0.8.0");
    // `install -m 755 <download> <waiting name>`: half is written, then the script is killed.
    rig.standins.script(
        "install",
        "#!/bin/sh\nprintf 'the ne' >\"$4\"\nkill -s KILL \"$PPID\"\n",
    );

    assert_eq!(rig.update("bin/drydock", "0.7.0"), unfinished());
    assert_eq!(rig.program(), OLD);
    assert_eq!(rig.folder().len(), 2, "the half-written file is left");

    fs::remove_file(rig.path("install")).unwrap();
    assert_eq!(rig.update("bin/drydock", "0.7.0"), Ok(()), "{}", rig.said());
    rig.assert_updated();
    assert_eq!(rig.folder(), ["drydock"]);
}

// Shells differ in what `kill -0` says of a word that is no number, so this runs with `/bin/sh`
// and with the `sh` on the PATH.
#[test]
fn a_waiting_file_that_no_process_id_names_is_removed() {
    for shell in ["/bin/sh", "\"$(command -v sh)\""] {
        let rig = Rig::new("v0.8.0");
        rig.standins
            .script("sh", &SH.replace("exec /bin/sh", &format!("exec {shell}")));
        for left in [".drydock.new", ".drydock.new.A0f8g5"] {
            rig.set(&format!("bin/{left}"), "half a program");
        }

        assert_eq!(rig.update("bin/drydock", "0.7.0"), Ok(()), "{}", rig.said());

        assert_eq!(rig.folder(), ["drydock"], "{shell}");
    }
}

// The test's own process stands for the other run: it is one that has not ended.
#[test]
fn the_waiting_file_of_a_run_that_is_still_going_is_left_alone() {
    let rig = Rig::new("v0.8.0");
    let other = format!(".drydock.new.{}", std::process::id());
    rig.set(&format!("bin/{other}"), "half of another run's download");

    assert_eq!(rig.update("bin/drydock", "0.7.0"), Ok(()), "{}", rig.said());

    rig.assert_updated();
    assert_eq!(rig.folder(), [other.as_str(), "drydock"]);
}

#[test]
fn a_build_from_a_clone_is_left_alone_and_says_how_to_update_it() {
    let rig = Rig::new("v0.8.0");
    let runner = Runner::mac_with(|_| Some(OsString::from("/nonexistent/nothing-is-started")));

    let error = update::run(false, &rig.path("bin/drydock"), "0.7.0", &runner).unwrap_err();

    assert!(error.message.contains("built from a clone"), "{error}");
    assert!(error.message.contains("git pull"), "{error}");
    assert_eq!(rig.program(), OLD);
}

// The program built for the tests is a build from a clone; HOME is empty and there is no `op`.
#[test]
fn update_and_upgrade_need_no_setup_and_a_word_points_at_server_update() {
    let standins = Standins::new();
    let drydock = |args: &[&str]| {
        let out = Command::new(env!("CARGO_BIN_EXE_drydock"))
            .args(args)
            .env("HOME", &standins.dir)
            .env("DRYDOCK_OP", "/nonexistent/op")
            .output()
            .unwrap();
        (out.status.code(), String::from_utf8(out.stderr).unwrap())
    };

    for word in ["update", "upgrade"] {
        let (code, said) = drydock(&[word]);
        assert_eq!(code, Some(1), "{said}");
        assert!(said.contains("built from a clone"), "{said}");

        let (code, said) = drydock(&[word, "web1"]);
        assert_eq!(code, Some(2), "{said}");
        assert!(said.contains("drydock server update web1"), "{said}");
    }
}
