//! The stand-in `op` the module's tests run against, built on drydock-core's stand-in programs.
#![allow(dead_code)]

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use drydock::op::{OpClient, Wait};
use drydock::operator::FirstStart;
use drydock_core::process::{Runner, Secret};

#[path = "../../../drydock-core/tests/common/mod.rs"]
mod standins;

pub use standins::Standins;

// Call number n writes its arguments (one per line) to `argv.n` and its standard input to
// `stdin.n`, then answers with `out.n`, `err.n` and `status.n`; a call beyond the last reply
// gets the last one (`*.last`).
const OP: &str = r#"#!/bin/sh
d=${0%/*}
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo $n >"$d/count"
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv.$n"
cat >"$d/stdin.$n"
[ -f "$d/out.$n" ] || n=last
cat "$d/out.$n"
cat "$d/err.$n" >&2
exit $(cat "$d/status.$n")
"#;

// Run number n writes its arguments (one per line) to `curl-argv.n` and its standard input to
// `curl-stdin.n`; it answers with the body and the status given for the call its URL names:
// `vpcs`, `os`, `regions`, `plans`, `token`, `devices`, `remove`, `zone-<domain>` for a
// Cloudflare zone lookup or `zones-<page>` for a page of the list of all zones.
const CURL: &str = r#"#!/bin/sh
d=${0%/*}
n=$(cat "$d/curl-count" 2>/dev/null || echo 0)
n=$((n+1))
echo $n >"$d/curl-count"
for a in "$@"; do printf '%s\n' "$a"; url=$a; done >"$d/curl-argv.$n"
cat >"$d/curl-stdin.$n"
case $url in
*/v2/vpcs*) k=vpcs ;;
*/v2/os*) k=os ;;
*/v2/blocks/*/detach) k=detach ;;
*/v2/blocks*) k=blocks ;;
*/v2/regions*) k=regions ;;
*/v2/plans*) k=plans ;;
*/oauth/token) k=token ;;
*/devices) k=devices ;;
*/v2/device/*) k=remove ;;
*/zones?page=*) p=${url#*page=}; k=zones-${p%%&*} ;;
*/zones?name=*) z=${url#*name=}; k=zone-${z%%&*} ;;
esac
cat "$d/curl-out.$k"
exit $(cat "$d/curl-status.$k")
"#;

pub const NO_WAIT: Wait = wait(60_000, 0);

pub const fn wait(window_ms: u64, pause_ms: u64) -> Wait {
    Wait {
        window: Duration::from_millis(window_ms),
        pause: Duration::from_millis(pause_ms),
    }
}

/// A clock that moves on `step_ms` each time it is read, so a wait runs out by counting
/// reads and never by how long the machine took.
pub fn stepping(step_ms: u64) -> impl Fn() -> Instant {
    let base = Instant::now();
    let reads = Cell::new(0);
    move || {
        reads.set(reads.get() + 1);
        base + Duration::from_millis(step_ms * reads.get())
    }
}

/// Waits for `ready`, failing the test when it does not come.
pub fn wait_until(what: &str, ready: impl FnMut() -> bool) {
    standins::wait_until(what, ready);
}

pub fn first() -> FirstStart {
    let secret = |text: &str| Secret::text(text.to_owned()).unwrap();
    FirstStart {
        vultr_api_key: secret("vk1"),
        region: "ewr".to_owned(),
        vultr_network: "orchard-net".to_owned(),
        tailscale_client_id: "tsid".to_owned(),
        tailscale_client_secret: secret("tss"),
        cloudflare: None,
    }
}

pub struct FakeOp {
    standins: Standins,
}

impl FakeOp {
    pub fn new(replies: &[(&str, &str, i32)]) -> FakeOp {
        let standins = Standins::new();
        standins.script("op", OP);
        for (i, (out, err, status)) in replies.iter().enumerate() {
            let n = if i + 1 == replies.len() {
                "last".to_owned()
            } else {
                (i + 1).to_string()
            };
            let files = [
                ("out", out.to_string()),
                ("err", err.to_string()),
                ("status", status.to_string()),
            ];
            for (name, text) in files {
                fs::write(standins.dir.join(format!("{name}.{n}")), text).unwrap();
            }
        }
        FakeOp { standins }
    }

    pub fn client(&self, wait: Wait, env: &[(&str, &str)]) -> OpClient {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        OpClient::new(
            standins::mac_running("DRYDOCK_OP", self.standins.dir.join("op")),
            wait,
            move |name| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.into()),
        )
    }

    pub fn child(&self) -> OpClient {
        self.client(NO_WAIT, &[])
    }

    /// The stand-in program, for `DRYDOCK_OP`.
    pub fn path(&self) -> std::path::PathBuf {
        self.standins.dir.join("op")
    }

    /// Another stand-in program in the same folder (one folder, so one holder of the lock on
    /// the scripts); `recorded` reads what it wrote beside itself.
    pub fn script(&self, name: &str, body: &str) -> std::path::PathBuf {
        self.standins.script(name, body)
    }

    pub fn recorded(&self, file: &str) -> Option<String> {
        self.standins.recorded(file)
    }

    /// A stand-in `curl` that answers each call as `answers` says: (call, body, exit status).
    pub fn curl(&self, answers: &[(&str, &str, i32)]) -> std::path::PathBuf {
        for (call, body, status) in answers {
            fs::write(self.standins.dir.join(format!("curl-out.{call}")), body).unwrap();
            fs::write(
                self.standins.dir.join(format!("curl-status.{call}")),
                status.to_string(),
            )
            .unwrap();
        }
        self.script("curl", CURL)
    }

    /// A stand-in `tofu` that only has to be there to start, for a run that never uses it.
    pub fn tofu(&self) -> std::path::PathBuf {
        self.script("tofu", "#!/bin/sh\nexit 0\n")
    }

    /// A stand-in `git`: the real one with the folder `git-home` beside the stand-ins as its
    /// home, so a test reads and writes the global settings of that folder, never the person's.
    /// It runs inside a repository of its own whose settings name someone else, as when drydock
    /// is started in a repository.
    pub fn git(&self) -> std::path::PathBuf {
        let home = self.git_home();
        let repo = home.join("repository");
        fs::create_dir_all(&repo).unwrap();
        let found = std::process::Command::new("sh")
            .args(["-c", "command -v git"])
            .output()
            .unwrap();
        let real = String::from_utf8(found.stdout).unwrap();
        let real = real.trim();
        for args in [
            &["init", "-q"][..],
            &["config", "user.name", "Test Repository"],
            &["config", "user.email", "repository@example.test"],
        ] {
            let mut git = std::process::Command::new(real);
            // As the Runner does, so a GIT_DIR of the test's own shell cannot take the set-up.
            for (name, _) in std::env::vars_os() {
                if name.as_encoded_bytes().starts_with(b"GIT_") {
                    git.env_remove(name);
                }
            }
            let done = git
                .args(args)
                .current_dir(&repo)
                .env("HOME", &home)
                .env("GIT_CONFIG_NOSYSTEM", "1")
                .status()
                .unwrap();
            assert!(done.success());
        }
        let (home, repo) = (home.display(), repo.display());
        self.script(
            "git",
            &format!(
                "#!/bin/sh\ncd '{repo}' || exit 2\nHOME='{home}' XDG_CONFIG_HOME='{home}/.config' GIT_CONFIG_NOSYSTEM=1 exec '{real}' \"$@\"\n"
            ),
        )
    }

    /// The home of the stand-in `git`.
    pub fn git_home(&self) -> std::path::PathBuf {
        self.standins.dir.join("git-home")
    }

    /// The arguments and the standard input of curl run `n` (from 1); `None` when there was no such run.
    pub fn curl_run(&self, n: u32) -> Option<(Vec<String>, String)> {
        let argv = self.standins.recorded(&format!("curl-argv.{n}"))?;
        let stdin = self.standins.recorded(&format!("curl-stdin.{n}")).unwrap();
        Some((argv.lines().map(str::to_owned).collect(), stdin))
    }

    /// The arguments of call `n` (from 1); `None` when there was no such call.
    pub fn argv(&self, n: u32) -> Option<Vec<String>> {
        self.standins
            .recorded(&format!("argv.{n}"))
            .map(|text| text.lines().map(str::to_owned).collect())
    }

    /// How many times the stand-in `op` was started.
    pub fn calls(&self) -> u32 {
        self.recorded("count")
            .map_or(0, |count| count.trim().parse().unwrap())
    }

    pub fn stdin(&self, n: u32) -> String {
        self.standins.recorded(&format!("stdin.{n}")).unwrap()
    }

    /// The text of a secret, through a private file: the only way out of a `Secret`.
    pub fn reveal(&self, secret: &Secret) -> String {
        let path = self.standins.dir.join("revealed");
        secret.write_private(&path).unwrap();
        fs::read_to_string(path).unwrap()
    }
}

/// A Mac runner that starts the programs named by `DRYDOCK_<NAME>` variables from these paths,
/// and never the real `op`.
pub fn runner_of(programs: &[(&'static str, &Path)]) -> Runner {
    let programs: Vec<_> = programs
        .iter()
        .map(|(var, path)| (*var, path.to_path_buf()))
        .collect();
    standins::mac_running_all(&programs)
}
