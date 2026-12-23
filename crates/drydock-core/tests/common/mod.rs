//! Stand-in programs for tests: scripts in a scratch folder that write down what they were
//! given. Each test binary uses a part of this file.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use drydock_core::process::{Program, Runner};

// Writes the arguments, one per line, the environment and the first line of standard input
// beside the script. `env` is linked into the stand-ins' folder, which is a server child's
// whole PATH.
pub const RECORD: &str = r#"#!/bin/sh
d=${0%/*}
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv"
env >"$d/environment"
IFS= read -r line
printf '%s' "$line" >"$d/stdin"
"#;

// A script is never written while another test is starting a child: a child forked in that
// window holds the script open for writing and the kernel refuses to run it (ETXTBSY). So every
// test that starts a child holds a `Standins`, a program that cannot be started included.
pub static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

thread_local! {
    // Whether this test already holds a `Standins`: a second one would wait for the first forever.
    static HOLDING: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

// The programs the stand-in scripts call by bare name. They are the machine's own (Nix's
// build sandbox has no /usr/bin or /bin to name them in).
const SYSTEM_TOOLS: [&str; 11] = [
    "env", "mkdir", "grep", "mv", "rm", "wc", "tr", "cat", "ln", "readlink", "head",
];

fn system_tool(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap();
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} is on the PATH of the tests"))
}

/// A test that holds `Standins` longer than this has a child that waits for ever.
const LIMIT: Duration = Duration::from_secs(120);

// Ends the test run, naming the test, when `done` is not set within LIMIT: a hung child
// would otherwise hold the run (and a CI job) until its own limit.
fn watchdog(test: String) -> Arc<AtomicBool> {
    let done = Arc::new(AtomicBool::new(false));
    let seen = done.clone();
    std::thread::spawn(move || {
        let start = Instant::now();
        while start.elapsed() < LIMIT {
            if seen.load(Ordering::SeqCst) {
                return;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        // Not `eprintln!`: the test harness would keep that and the exit would lose it.
        let _ = std::io::Write::write_all(
            &mut std::io::stderr(),
            format!("test {test} did not end in {LIMIT:?}: a child it started is waiting\n")
                .as_bytes(),
        );
        std::process::exit(101);
    });
    done
}

pub struct Standins {
    pub dir: PathBuf,
    done: Arc<AtomicBool>,
    _serial: MutexGuard<'static, ()>,
}

impl Standins {
    pub fn new() -> Standins {
        assert!(
            !HOLDING.replace(true),
            "a second Standins in one test would wait for the first: drop it, or run each case in a function of its own"
        );
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        // Two test modules may each include this file, and each counts from 0.
        let module = module_path!().replace("::", "-");
        let dir = std::env::temp_dir().join(format!(
            "drydock-standins-{}-{module}-{n}",
            std::process::id()
        ));
        fs::create_dir_all(&dir).unwrap();
        for tool in SYSTEM_TOOLS {
            std::os::unix::fs::symlink(system_tool(tool), dir.join(tool)).unwrap();
        }
        let test = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        Standins {
            dir,
            done: watchdog(test),
            _serial: serial,
        }
    }

    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    pub fn recorded(&self, file: &str) -> Option<String> {
        fs::read_to_string(self.dir.join(file)).ok()
    }

    // A server runner that finds programs in this folder and copies every other name it
    // is asked for from a fake environment.
    pub fn server(&self) -> Runner {
        let path = self.dir.clone();
        Runner::server_with(move |name| {
            Some(if name == "PATH" {
                path.clone().into()
            } else {
                format!("v-{name}").into()
            })
        })
    }
}

impl Drop for Standins {
    fn drop(&mut self) {
        HOLDING.set(false);
        self.done.store(true, Ordering::SeqCst);
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// Waits for `ready`, failing the test when it does not come: a hang would hide the failure.
pub fn wait_until(what: &str, mut ready: impl FnMut() -> bool) {
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
    while !ready() {
        assert!(std::time::Instant::now() < deadline, "never came: {what}");
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
}

// Whether the process `pid` no longer exists.
pub fn gone(pid: &str) -> bool {
    !std::process::Command::new("sh")
        .args(["-c", &format!("kill -0 {pid} 2>/dev/null")])
        .status()
        .unwrap()
        .success()
}

// Names no file has: the rig answers them for `op`, `git` and `curl` unless a test gives a
// stand-in, so a child the rig starts never resolves the real `op`, nor a `git` that reads the
// person's own settings, on the PATH, nor reaches the network.
const NO_OP: &str = "/nonexistent/the-rig-never-runs-the-real-op";
const NO_GIT: &str = "/nonexistent/the-rig-never-runs-the-real-git";
const NO_CURL: &str = "/nonexistent/the-rig-never-runs-the-real-curl";

pub fn mac_running(var: &'static str, script: PathBuf) -> Runner {
    mac_running_all(&[(var, script)])
}

pub fn mac_running_all(programs: &[(&'static str, PathBuf)]) -> Runner {
    let programs = programs.to_vec();
    Runner::mac_with(move |name| {
        programs
            .iter()
            .find(|(var, _)| *var == name)
            .map(|(_, script)| OsString::from(script))
            .or_else(|| (name == Program::Op.env_var()).then(|| OsString::from(NO_OP)))
            .or_else(|| (name == Program::Git.env_var()).then(|| OsString::from(NO_GIT)))
            .or_else(|| (name == Program::Curl.env_var()).then(|| OsString::from(NO_CURL)))
    })
}
