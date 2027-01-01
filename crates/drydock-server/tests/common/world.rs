//! A server in a scratch folder: a root with a password file, stand-in programs that change
//! it and write down how they were called, and the request the next run is given.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::fs;
use std::io::Cursor;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use drydock_core::error::Result;
use drydock_core::paths::Paths;
use drydock_core::request::Request;
use drydock_server::{Ctx, PHASES, Phase, Report, run_rows};

use super::Standins;

pub const VAULT: &str = "srv-orchard";
pub const KEY_A: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIalphaalphaalphaalphaalphaalphaalphaalpha alpha";
pub const KEY_H: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIhearthhearthhearthhearthhearthhearthhear hearth";
pub const COMMIT_1: &str = "1111111111111111111111111111111111111111";

// What each stand-in does besides writing down `program [arg] [arg]..` in `calls`. A file
// `fail-<program>` beside the script makes it exit 1. Only shell built-ins and the
// system tools linked beside the scripts: the child's PATH is the stand-ins' folder alone.
const PRELUDE: &str = r#"#!/bin/sh
d=@DIR@; root=@ROOT@
prog=${0##*/}
{ printf '%s' "$prog"; for a in "$@"; do printf ' [%s]' "$a"; done; echo; } >>"$d/calls"
[ -e "$d/fail-$prog" ] && exit 1
:
"#;

const USERADD: &str = r#"
uid=
while [ $# -gt 1 ]; do case "$1" in -u) uid=$2; shift 2;; -K|-s) shift 2;; *) shift;; esac; done
name=$1
echo "$name:x:$uid:$uid::/home/$name:/bin/bash" >>"$root/etc/passwd"
echo "$name:x:$uid:" >>"$root/etc/group"
mkdir -p "$root/home/$name"
"#;

const USERDEL: &str = r#"
name=$2
grep -v "^$name:" "$root/etc/passwd" >"$d/passwd.new"; mv "$d/passwd.new" "$root/etc/passwd"
for f in group subuid subgid; do
  [ -e "$root/etc/$f" ] || continue
  grep -v "^$name:" "$root/etc/$f" >"$d/$f.new"; mv "$d/$f.new" "$root/etc/$f"
done
rm -rf "$root/home/$name"
"#;

// Writes a sub-id range into, or deletes one exactly from, `/etc/subuid` or `/etc/subgid`, as
// `--add-subuids first-last` and the like do.
const USERMOD: &str = r#"
for name; do :; done
while [ $# -gt 1 ]; do
  case "$1" in
  --add-sub*|--del-sub*)
    kind=${1##*-sub}; file="$root/etc/sub${kind%s}"
    first=${2%-*}; last=${2#*-}; line="$name:$first:$((last - first + 1))"
    case "$1" in
    --add-*) echo "$line" >>"$file" ;;
    *) grep -vxF "$line" "$file" >"$d/sub.new"; mv "$d/sub.new" "$file" ;;
    esac
    shift 2 ;;
  *) shift ;;
  esac
done
"#;

// Like a host without systemd as init: asking for sessions to end fails, after writing down
// what the account's key file looked like; the other commands answer, unless a file
// `fail-loginctl-<command>` beside the script says that one fails.
const LOGINCTL: &str = r#"
[ -e "$d/fail-loginctl-$1" ] && exit 1
if [ "$1" = terminate-user ]; then
  echo "terminate $2 keybytes=$(wc -c <"$root/etc/ssh/drydock-keys/$2" | tr -d ' ')" >>"$d/calls"
  exit 1
fi
"#;

// `managers` beside the script holds what `list-units` prints: the user managers that run.
const SYSTEMCTL: &str = "[ -e \"$d/fail-systemctl-$1\" ] && exit 1
[ \"$1\" != list-units ] || [ ! -e \"$d/managers\" ] || cat \"$d/managers\"
exit 0\n";

// Whose the process is: root, unless a file `euid` beside the script says another id.
const ID: &str = "[ -e \"$d/euid\" ] && cat \"$d/euid\" || echo 0\n";

const NIX: &str = r#"
for a in "$@"; do last=$a; done
[ -e "$d/fail-nix-${last#*#}" ] && exit 1
case $last in
  *'#drydock-app') while [ $# -gt 0 ]; do [ "$1" = --profile ] && ln -sfn "$d/store/app" "$2"; shift; done ;;
  *'#drydock-containers') echo "$d/store/containers" ;;
esac
"#;

// A test cannot own a file as another user, so owners and modes live in a file `owners` beside
// the scripts, a line `<path> <uid> <gid> <mode>` per path. A path it does not name is root's,
// `0755`. `stat` answers from it; `chown -h` and `chmod` write it.
const OWNERS: &str = r#"
for p; do :; done
entry="0 0 755"
if [ -e "$d/owners" ]; then
  while read -r q u g m; do [ "$q" = "$p" ] && entry="$u $g $m"; done <"$d/owners"
fi
set_entry() {
  { [ -e "$d/owners" ] && grep -v "^$p " "$d/owners"; echo "$p $1"; } >"$d/owners.new"
  mv "$d/owners.new" "$d/owners"
}
"#;

const STAT: &str = r#"
[ -e "$p" ] || [ -L "$p" ] || { echo "stat: cannot stat '$p'" >&2; exit 1; }
printf '%s' "$entry"
"#;

const CHOWN: &str = r#"
owner=$2; set -- $entry
set_entry "${owner%:*} ${owner#*:} $3"
"#;

// As GNU chmod: a numeric mode of four digits or fewer keeps a directory's setuid and setgid.
const CHMOD: &str = r#"
m=$1; set -- $entry
low=${m#"${m%???}"}; high=${m%???}; high=${high#0}; high=${high#0}
[ ${#m} -le 4 ] && [ -d "$p" ] && high=${3%???}
set_entry "$1 $2 $high$low"
"#;

/// The row of the phase table with this name.
fn row(name: &str) -> Phase {
    let found = PHASES
        .iter()
        .find(|p| p.name == name)
        .expect("a row in the phase table");
    Phase {
        name: found.name,
        plan: found.plan,
        apply: found.apply,
    }
}

/// A report as the lines a test compares: each step as its JSON, then each note.
pub fn shown(report: &Report) -> Vec<String> {
    let steps = report
        .steps
        .iter()
        .map(|s| serde_json::to_string(s).unwrap());
    steps.chain(report.notes.iter().cloned()).collect()
}

pub fn tools_step() -> String {
    r#"{"step":"tools","did":"changed"}"#.to_owned()
}

pub fn sshd_step() -> String {
    r#"{"step":"sshd","did":"changed"}"#.to_owned()
}

/// The JSON of the step `word` of an app, as the document prints it.
fn app_step(word: &str, app: &str, did: &str) -> String {
    format!(r#"{{"step":"{word}","app":"{app}","did":"{did}"}}"#)
}

pub fn app_manager(app: &str) -> String {
    app_step("app-manager", app, "changed")
}

pub fn key(app: &str) -> String {
    app_step("key", app, "changed")
}

pub fn folder(app: &str) -> String {
    app_step("secrets-folder", app, "changed")
}

/// The id of the 1Password Environment `World::desired` gives the app.
pub fn environment(app: &str) -> String {
    format!("env{app}")
}

/// The uid the app's name gives it; the golden test of the users phase pins the numbers.
pub fn uid(app: &str) -> u32 {
    let name = drydock_core::types::AppName::try_from(app.to_owned()).unwrap();
    u32::from(drydock_server::app_uid(&name))
}

/// The JSON of a `user` step with the app's uid; `did` is `created`, `changed` or `removed`.
pub fn user_step(app: &str, did: &str) -> String {
    let uid = uid(app);
    format!(r#"{{"step":"user","app":"{app}","did":"{did}","uid":{uid}}}"#)
}

/// The one line a document with these parts prints.
pub fn outcome(steps: &[String], notes: &[&str], failed: Option<(&str, &str)>) -> String {
    let notes: Vec<String> = notes.iter().map(|n| format!("{n:?}")).collect();
    let failed = failed.map_or("null".to_owned(), |(step, message)| {
        format!(r#"{{"step":"{step}","message":{message:?}}}"#)
    });
    format!(
        r#"{{"version":1,"steps":[{}],"notes":[{}],"failed":{failed}}}"#,
        steps.join(","),
        notes.join(",")
    ) + "\n"
}

pub struct World {
    pub standins: Standins,
    pub root: PathBuf,
    pub stage: PathBuf,
    pub exe: PathBuf,
    pub paths: Paths,
    request: RefCell<serde_json::Value>,
}

impl World {
    pub fn new() -> World {
        let standins = Standins::new();
        let root = standins.dir.join("root");
        let stage = standins.dir.join("stage");
        let exe = standins.dir.join("drydock-server");
        let world = World {
            paths: Paths::new(&root),
            exe,
            standins,
            root,
            stage,
            request: RefCell::new(serde_json::Value::Null),
        };
        world.desired(&[]);
        world.seed();
        world.install_standins();
        world
    }

    /// A fresh server again, with the same stand-in programs: the first start of a new
    /// program file is slow, so a test that needs many servers reuses the programs.
    pub fn reset(&self) {
        for dir in [&self.root, &self.stage] {
            let _ = fs::remove_dir_all(dir);
        }
        for entry in fs::read_dir(&self.standins.dir).unwrap() {
            let path = entry.unwrap().path();
            let name = path.file_name().unwrap().to_str().unwrap();
            if name.starts_with("fail-") || name == "euid" || name == "owners" {
                fs::remove_file(path).unwrap();
            }
        }
        self.desired(&[]);
        self.seed();
    }

    fn seed(&self) {
        let (root, stage, standins) = (&self.root, &self.stage, &self.standins);
        for dir in [
            "etc/apparmor.d",
            "etc",
            "home",
            "nix/var/nix/profiles/default/bin",
            "var/lib",
        ] {
            fs::create_dir_all(root.join(dir)).unwrap();
        }
        fs::create_dir_all(stage.join("tree")).unwrap();
        fs::write(
            root.join("etc/passwd"),
            "root:x:0:0::/root:/bin/sh\ndrydock:x:995:995::/home/drydock:/usr/sbin/nologin\n",
        )
        .unwrap();
        fs::write(root.join("etc/group"), "root:x:0:\ndrydock:x:995:\n").unwrap();
        fs::write(root.join("nix/var/nix/profiles/default/bin/nix"), "").unwrap();
        // The daily security updates are on: a test of them takes this away.
        let settings = self.paths.apt_settings();
        fs::create_dir_all(settings.parent().unwrap()).unwrap();
        fs::write(settings, drydock_server::updates::SETTINGS).unwrap();
        let look = self.paths.tailnet_unit();
        fs::create_dir_all(look.parent().unwrap()).unwrap();
        fs::write(look, drydock_server::tailnet::daily_unit()).unwrap();
        fs::create_dir_all(standins.dir.join("store/app")).unwrap();
        fs::create_dir_all(standins.dir.join("store/containers")).unwrap();
        fs::write(
            standins.dir.join("store/containers/registries.conf"),
            "unqualified-search-registries = [\"standin.test\"]\n",
        )
        .unwrap();
        fs::write(
            standins.dir.join("store/containers/policy.json"),
            "{\"default\":[{\"type\":\"insecureAcceptAnything\"}]}\n",
        )
        .unwrap();
        self.commit(COMMIT_1);
    }

    fn install_standins(&self) {
        for (name, body) in [
            ("useradd", USERADD),
            ("usermod", USERMOD),
            ("userdel", USERDEL),
            ("loginctl", LOGINCTL),
            ("systemd-tmpfiles", ""),
            ("apparmor_parser", ""),
            ("systemctl", SYSTEMCTL),
            ("dpkg-query", "printf installed\n"),
            ("id", ID),
            ("nix", NIX),
            ("stat", &format!("{OWNERS}{STAT}")),
            ("chown", &format!("{OWNERS}{CHOWN}")),
            ("chmod", &format!("{OWNERS}{CHMOD}")),
        ] {
            self.standin(name, body);
        }
    }

    pub fn standin(&self, name: &str, body: &str) {
        let prelude = PRELUDE
            .replace("@DIR@", self.standins.dir.to_str().unwrap())
            .replace("@ROOT@", self.root.to_str().unwrap());
        self.standins.script(name, &format!("{prelude}{body}"));
    }

    pub fn commit(&self, sha: &str) {
        fs::write(self.stage.join("COMMIT"), format!("{sha}\n")).unwrap();
    }

    /// The request for the named apps: alpha has the alpha key, the others the hearth key.
    pub fn desired(&self, apps: &[&str]) {
        let mut entries = serde_json::Map::new();
        for (n, app) in apps.iter().enumerate() {
            let key = if *app == "alpha" { KEY_A } else { KEY_H };
            entries.insert(
                (*app).to_owned(),
                serde_json::json!({
                    "login_key": key,
                    "port": 18080 + n,
                    "private": null,
                    "environment": environment(app),
                    "environment_token": null,
                }),
            );
        }
        self.set_request(&serde_json::json!({
            "version": 1,
            "apps": entries,
            "tunnel_token": null,
            "storage": null,
        }));
    }

    pub fn request(&self) -> serde_json::Value {
        self.request.borrow().clone()
    }

    pub fn set_request(&self, request: &serde_json::Value) {
        *self.request.borrow_mut() = request.clone();
    }

    /// The request as the standard input of a run.
    pub fn request_text(&self) -> String {
        self.request.borrow().to_string()
    }

    /// Makes the stand-in `program` fail from now on.
    pub fn fail(&self, program: &str) {
        fs::write(self.standins.dir.join(format!("fail-{program}")), "").unwrap();
    }

    pub fn state_file(&self) -> PathBuf {
        self.paths.state_file()
    }

    pub fn state_json(&self) -> serde_json::Value {
        serde_json::from_str(&fs::read_to_string(self.state_file()).unwrap()).unwrap()
    }

    /// The state file as drydock-core's `State` shapes it: the fields it names, ids in the app
    /// range, mode 0644, and nothing else in its folder.
    pub fn assert_state_shape(&self) {
        assert!(
            fs::read_to_string(self.state_file())
                .unwrap()
                .ends_with("}\n")
        );
        let state = self.state_json();
        let text = |value: &serde_json::Value| value.as_str().unwrap().to_owned();
        let mut top: Vec<&String> = state.as_object().unwrap().keys().collect();
        top.sort();
        assert_eq!(
            top,
            [
                "apps",
                "cloudflare_hash",
                "drydock_commit",
                "tunnel_applied",
                "vault",
                "version"
            ]
        );
        assert_eq!(state["version"], 1);
        let vault = &state["vault"];
        assert!(vault.is_null() || !text(vault).is_empty());
        let commit = text(&state["drydock_commit"]);
        assert!(commit.len() == 40 && commit.chars().all(|c| c.is_ascii_hexdigit()));
        let hash = &state["cloudflare_hash"];
        assert!(
            hash.is_null()
                || text(hash).strip_prefix("sha256:").is_some_and(|hex| {
                    hex.len() == 64 && hex.chars().all(|c| matches!(c, '0'..='9' | 'a'..='f'))
                })
        );
        let memo = &state["tunnel_applied"];
        assert!(memo.is_null() || !text(memo).is_empty());
        for (name, app) in state["apps"].as_object().unwrap() {
            assert!(
                drydock_core::types::AppName::try_from(name.clone()).is_ok(),
                "{name}"
            );
            assert!(
                (20000..=59999).contains(&app["uid"].as_u64().unwrap()),
                "{name}"
            );
            let item = &app["secrets_item"];
            assert!(item.is_null() || !text(item).is_empty(), "{name}");
            let environment = app.get("environment");
            assert!(
                environment.is_none_or(serde_json::Value::is_string),
                "{name}"
            );
            assert!(
                app["private"].is_array() && app["retired"].is_boolean(),
                "{name}"
            );
            let mut keys: Vec<&String> = app.as_object().unwrap().keys().collect();
            keys.sort();
            keys.retain(|key| *key != "environment");
            assert_eq!(
                keys,
                ["private", "retired", "secrets_item", "uid"],
                "{name}"
            );
        }
        assert_eq!(
            fs::metadata(self.state_file()).unwrap().mode() & 0o777,
            0o644
        );
        // Nothing else lives beside the state: no temporary file left by a rename. The journal
        // is the run's own and is judged where a whole run is.
        let folder = self.state_file().parent().unwrap().to_path_buf();
        let names: Vec<_> = fs::read_dir(folder)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .filter(|name| name != "journal")
            .collect();
        assert_eq!(names, ["state.json"]);
    }

    /// Every call the stand-ins got, one per line, in order.
    pub fn calls(&self) -> Vec<String> {
        self.standins
            .recorded("calls")
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    pub fn clear_calls(&self) {
        let _ = fs::remove_file(self.standins.dir.join("calls"));
    }

    /// An account as the password file has it.
    pub fn add_account(&self, name: &str, uid: u32) {
        let line = format!("{name}:x:{uid}:{uid}::/home/{name}:/bin/bash\n");
        let passwd = self.paths.passwd();
        let mut text = fs::read_to_string(&passwd).unwrap();
        text.push_str(&line);
        fs::write(passwd, text).unwrap();
        fs::create_dir_all(self.root.join("home").join(name)).unwrap();
    }

    /// A line of the password file as given, for lines that are not accounts.
    pub fn add_passwd_line(&self, line: &str) {
        let passwd = self.paths.passwd();
        let mut text = fs::read_to_string(&passwd).unwrap();
        text.push_str(line);
        text.push('\n');
        fs::write(passwd, text).unwrap();
    }

    pub fn has_account(&self, name: &str) -> bool {
        fs::read_to_string(self.paths.passwd())
            .unwrap()
            .lines()
            .any(|l| l.starts_with(&format!("{name}:")))
    }

    /// Makes the stand-in `id -u` print `uid`, as for a user who ran the command without sudo.
    pub fn run_as(&self, uid: u32) {
        fs::write(self.standins.dir.join("euid"), format!("{uid}\n")).unwrap();
    }

    /// Makes the stand-in nix fail when it builds `attribute` (`drydock-app` or `drydock-containers`).
    pub fn fail_nix_building(&self, attribute: &str) {
        self.fail(&format!("nix-{attribute}"));
    }

    /// A whole run of the program for `command` on the stage, the phase table left out: the
    /// result and what it printed.
    pub fn run(&self, command: &str, input: &[u8]) -> (Result<i32>, String) {
        let stage = self.stage.to_str().unwrap().to_owned();
        let args = [command.to_owned(), "--stage".to_owned(), stage];
        let mut out = Vec::new();
        let result = drydock_server::run_phases(
            &[],
            &self.exe,
            &args,
            &self.paths,
            &self.standins.server(),
            &mut Cursor::new(input),
            &mut out,
        );
        (result, String::from_utf8(out).unwrap())
    }

    /// Runs `f` with a context holding the current request.
    fn with_ctx<T>(&self, f: impl FnOnce(&Ctx) -> T) -> T {
        let runner = self.standins.server();
        let request = Request::parse(&self.request_text()).unwrap();
        f(&Ctx {
            paths: &self.paths,
            runner: &runner,
            stage: &self.stage,
            request: &request,
            exe: &self.exe,
            held_back: Default::default(),
        })
    }

    /// The report of one run of the rows (the platform left out), planned or applied with one
    /// context, as one run of the server does; an error ends it as the failure of its row.
    pub fn report(&self, phases: &[&str], applying: bool) -> Report {
        let rows: Vec<Phase> = phases.iter().map(|name| row(name)).collect();
        let mut report = Report::default();
        self.with_ctx(|ctx| run_rows(ctx, &rows, applying, &mut report));
        report
    }

    /// `report` printed: the one line of the document.
    pub fn document(&self, phases: &[&str], applying: bool) -> String {
        let mut out = Vec::new();
        self.report(phases, applying).print(&mut out).unwrap();
        String::from_utf8(out).unwrap()
    }

    /// What one row's `plan` or `apply` reports, or the error it ends with.
    pub fn try_row(&self, phase: &str, applying: bool) -> Result<Report> {
        let row = row(phase);
        let mut report = Report::default();
        self.with_ctx(|ctx| {
            if applying {
                (row.apply)(ctx, &mut report)
            } else {
                (row.plan)(ctx, &mut report)
            }
        })?;
        Ok(report)
    }

    pub fn runner(&self) -> drydock_core::process::Runner {
        self.standins.server()
    }

    /// The steps the row plans, each as its JSON, then the notes.
    pub fn plan(&self, phase: &str) -> Result<Vec<String>> {
        self.try_row(phase, false).map(|report| shown(&report))
    }

    /// The steps the row applies, each as its JSON, then the notes.
    pub fn apply(&self, phase: &str) -> Result<Vec<String>> {
        self.try_row(phase, true).map(|report| shown(&report))
    }

    /// `plan` for the rows in this order, with one context.
    pub fn plan_in_one_run(&self, phases: &[&str]) -> Result<Vec<String>> {
        self.run_rows_ok(phases, false)
    }

    /// `apply` for the rows in this order, with one context.
    pub fn apply_in_one_run(&self, phases: &[&str]) -> Result<Vec<String>> {
        self.run_rows_ok(phases, true)
    }

    fn run_rows_ok(&self, phases: &[&str], applying: bool) -> Result<Vec<String>> {
        let report = self.report(phases, applying);
        match &report.failed {
            Some(failed) => Err(drydock_core::error::Error::failure(failed.message.clone())),
            None => Ok(shown(&report)),
        }
    }

    /// Everything under the root with its kind, mode, inode, link target or content, so a
    /// rewrite of a file with the same bytes shows too.
    pub fn snapshot(&self) -> String {
        let mut out = String::new();
        walk(&self.root, &self.root, &mut out);
        out
    }
}

fn walk(root: &Path, dir: &Path, out: &mut String) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().path())
        .collect();
    entries.sort();
    for path in entries {
        let meta = fs::symlink_metadata(&path).unwrap();
        let rel = path.strip_prefix(root).unwrap().display();
        if meta.is_dir() {
            writeln!(out, "{rel}/ {:o}", meta.mode()).unwrap();
            walk(root, &path, out);
        } else if meta.is_symlink() {
            writeln!(out, "{rel} -> {}", fs::read_link(&path).unwrap().display()).unwrap();
        } else {
            let content = fs::read_to_string(&path).unwrap_or_default();
            writeln!(out, "{rel} {:o} ino{} {content:?}", meta.mode(), meta.ino()).unwrap();
        }
    }
}
