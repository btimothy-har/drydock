//! Shared set-up of the tests that use the real `age` and `git` programs.
#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use drydock::model::files::{Bundle, Part};
use drydock::model::{ServerFile, Settings};
use drydock_core::process::{Cmd, Program, REPO_ENV, Runner, Secret};
use drydock_core::request::WireVersion;
use drydock_core::types::ServerName;
use serde_json::Value;

pub const SETTINGS: &str = include_str!("../fixtures/settings.json");
pub const SERVER: &str = include_str!("../fixtures/server.json");

pub type Edit = fn(&mut Value);

pub fn edited(fixture: &str, edit: Edit) -> String {
    let mut value: Value = serde_json::from_str(fixture).unwrap();
    edit(&mut value);
    value.to_string()
}

pub fn settings() -> Settings {
    Settings::parse(SETTINGS).unwrap()
}

pub fn server() -> ServerFile {
    ServerFile::parse(SERVER).unwrap()
}

/// A folder of the test's own, removed when it goes out of scope.
pub struct Scratch(pub PathBuf);

static COUNTER: AtomicUsize = AtomicUsize::new(0);

impl Scratch {
    pub fn new() -> Scratch {
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-test-{}-{n}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        Scratch(dir)
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.0.join(name)
    }

    /// A script that runs `body`; `name` is the program it stands in for.
    pub fn script(&self, name: &str, body: &str) -> PathBuf {
        let path = self.path(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
        path
    }

    pub fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

/// Whether the shell's own `kill` sent the signal. No test calls the `kill` program: which one the
/// PATH holds differs (procps's takes other arguments than macOS's), the shell's builtin does not.
pub fn kill(args: &[&str]) -> bool {
    Command::new("sh")
        .args(["-c", "kill \"$@\"", "sh"])
        .args(args)
        .stderr(Stdio::null())
        .status()
        .unwrap()
        .success()
}

/// The real `age`, `age-keygen` and `git`, found on the PATH as in production.
pub fn runner() -> Runner {
    let runner = Runner::mac();
    for program in [Program::Age, Program::AgeKeygen, Program::Git] {
        assert!(
            runner.can_start(program),
            "{} is not on the PATH",
            program.name()
        );
    }
    runner
}

/// A new identity, as `age-keygen` makes it.
pub fn identity() -> Secret {
    let output = runner().run(Cmd::new(Program::AgeKeygen)).unwrap();
    assert_eq!(output.status, 0);
    let stdout = String::from_utf8(output.stdout).unwrap();
    let line = stdout
        .lines()
        .find(|line| line.starts_with("AGE-SECRET-KEY-1"))
        .unwrap();
    Secret::token(line.to_owned()).unwrap()
}

pub fn name(text: &str) -> ServerName {
    ServerName::try_from(text.to_owned()).unwrap()
}

pub fn mac_with(overrides: Vec<(&'static str, PathBuf)>) -> Runner {
    Runner::mac_with(move |name| {
        overrides
            .iter()
            .find(|(var, _)| *var == name)
            .map(|(_, path)| path.clone().into())
            .or_else(|| std::env::var_os(name))
    })
}

pub fn is_age_file(path: &Path) -> bool {
    fs::read(path)
        .unwrap()
        .starts_with(b"age-encryption.org/v1\n")
}

pub fn bundle_of(servers: &[(&str, ServerFile)]) -> Bundle {
    Bundle {
        version: WireVersion::try_from(1).unwrap(),
        settings: settings(),
        servers: servers
            .iter()
            .map(|(server_name, record)| {
                let part = Part {
                    record: record.clone(),
                    state: None,
                };
                (name(server_name), part)
            })
            .collect(),
    }
}

/// What `git` prints for `args` in `root`, with the identity and config of a test.
pub fn git_in(root: &Path, scratch: &Scratch, args: &[&str]) -> String {
    let mut command = Command::new("git");
    for name in REPO_ENV {
        command.env_remove(name);
    }
    let output = command
        .args(["-c", "user.name=t", "-c", "user.email=t@example.test"])
        .args([
            "-c",
            "commit.gpgsign=false",
            "-c",
            "init.defaultBranch=main",
        ])
        .args(args)
        .current_dir(root)
        .env("HOME", &scratch.0)
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .output()
        .unwrap();
    assert!(output.status.success(), "git {args:?}: {output:?}");
    String::from_utf8(output.stdout).unwrap()
}

/// The text of a new identity, as a file key.
pub fn file_key() -> String {
    let scratch = Scratch::new();
    let path = scratch.path("identity");
    identity().write_private(&path).unwrap();
    fs::read_to_string(path).unwrap().trim_end().to_owned()
}
