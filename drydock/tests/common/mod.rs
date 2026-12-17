//! The stand-in `op` the module's tests run against, built on drydock-core's stand-in programs.
#![allow(dead_code)]

use std::cell::Cell;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use drydock::op::{OpClient, Wait};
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

/// A Mac runner that starts the programs named by `DRYDOCK_<NAME>` variables from these paths,
/// and never the real `op`.
pub fn runner_of(programs: &[(&'static str, &Path)]) -> Runner {
    let programs: Vec<_> = programs
        .iter()
        .map(|(var, path)| (*var, path.to_path_buf()))
        .collect();
    standins::mac_running_all(&programs)
}
