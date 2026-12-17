//! The stand-in `op` the module's tests run against, built on drydock-core's stand-in programs.
#![allow(dead_code)]

use std::cell::Cell;
use std::ffi::OsString;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use drydock::op::{OpClient, OpMode, Wait};
use drydock::screen::FirstStart;
use drydock_core::process::{Runner, Secret};

#[path = "../../../drydock-core/tests/common/mod.rs"]
mod standins;

use standins::Standins;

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
// `vpcs`, `os`, `regions`, `plans`, `token`, `devices` or `remove`.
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
*/v2/regions*) k=regions ;;
*/v2/plans*) k=plans ;;
*/oauth/token) k=token ;;
*/devices) k=devices ;;
*/v2/device/*) k=remove ;;
*/zones?name=*) z=${url#*name=}; k=zone-${z%%&*} ;;
esac
cat "$d/curl-out.$k"
exit $(cat "$d/curl-status.$k")
"#;

// Writes its process id to `pid` beside itself and waits: a program a quit must kill.
pub const HANGS: &str = "#!/bin/sh\necho $$ >\"${0%/*}/pid\"\nexec sleep 30\n";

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

/// Whether the process `pid` no longer exists.
pub fn gone(pid: &str) -> bool {
    standins::gone(pid)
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

    pub fn client(&self, mode: OpMode, wait: Wait, env: &[(&str, &str)]) -> OpClient {
        let env: Vec<(String, String)> = env
            .iter()
            .map(|(k, v)| ((*k).to_owned(), (*v).to_owned()))
            .collect();
        OpClient::new(
            standins::mac_running("DRYDOCK_OP", self.standins.dir.join("op")),
            mode,
            wait,
            move |name| env.iter().find(|(k, _)| k == name).map(|(_, v)| v.into()),
        )
    }

    pub fn child(&self) -> OpClient {
        self.client(OpMode::Child, NO_WAIT, &[])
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

// The stand-in `age-keygen`: writes its argument count and what TMPDIR holds beside itself,
// then prints an identity file.
pub const AGE_KEYGEN: &str = "#!/bin/sh\nd=${0%/*}\nprintf '%s\\n' \"$#\" >\"$d/age.argc\"\nls -A \"${TMPDIR:-/tmp}\" >\"$d/age.tmp\"\nprintf '# created: 2026-01-01T00:00:00Z\\n# public key: age1qqq\\nAGE-SECRET-KEY-1TESTKEY\\n'\n";

// Writes its arguments, the folder's mode, what the folder and TMPDIR hold beside itself, then
// the key where `-f` says.
pub const SSH_KEYGEN: &str = r#"#!/bin/sh
d=${0%/*}
for a in "$@"; do printf '%s\n' "$a"; done >"$d/ssh.argv"
while [ $# -gt 0 ]; do [ "$1" = -f ] && f=$2; shift; done
dir=${f%/*}
ls -ld "$dir" >"$d/ssh.mode"
ls -A "${TMPDIR:-/tmp}" >"$d/ssh.tmp"
printf -- '-----BEGIN OPENSSH PRIVATE KEY-----\nabc\n-----END OPENSSH PRIVATE KEY-----\n' >"$f"
printf 'ssh-ed25519 AAAA drydock-admin\n' >"$f.pub"
ls -A "$dir" >"$d/ssh.entries"
"#;

pub fn first() -> FirstStart {
    let secret = |text: &str| Secret::text(text.to_owned()).unwrap();
    FirstStart {
        vultr_api_key: secret("vk1"),
        vultr_network: "orchard-net".to_owned(),
        tailscale_client_id: "tsid".to_owned(),
        tailscale_client_secret: secret("tss"),
    }
}

/// A Mac runner that starts the programs named by `DRYDOCK_<NAME>` variables from these paths.
pub fn runner_of(programs: &[(&'static str, &Path)]) -> Runner {
    let programs: Vec<_> = programs
        .iter()
        .map(|(var, path)| (*var, OsString::from(path)))
        .collect();
    Runner::mac_with(move |name| {
        programs
            .iter()
            .find(|(var, _)| *var == name)
            .map(|(_, path)| path.clone())
    })
}

pub fn runner(age: &Path, ssh: &Path) -> Runner {
    let (age, ssh) = (OsString::from(age), OsString::from(ssh));
    Runner::mac_with(move |name| match name {
        "DRYDOCK_AGE_KEYGEN" => Some(age.clone()),
        "DRYDOCK_SSH_KEYGEN" => Some(ssh.clone()),
        _ => None,
    })
}
