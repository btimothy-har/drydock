//! The fixtures of the model's tests and the builders that read and edit them, and the scratch
//! folder and runner the tests of programs that start other programs use.

#![allow(dead_code)]

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

use drydock::model::{ServerFile, Settings, VolumeFile};
use drydock::store::StateFile;
use drydock_core::process::Runner;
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

/// A volume held by the server `orchard`.
pub fn volume() -> VolumeFile {
    serde_json::from_str(
        r#"{"region": "sgp", "size_gb": 40, "kind": "performance", "mount_id": "sgp-0123456789abcd",
            "instance": "i-9f2", "server": "orchard"}"#,
    )
    .unwrap()
}

/// The same volume with no server.
pub fn free_volume() -> VolumeFile {
    VolumeFile {
        instance: None,
        server: None,
        ..volume()
    }
}

/// The state of a volume as OpenTofu writes one: spread over lines, with blank lines at the end.
pub fn volume_state(serial: u64, lineage: &str) -> StateFile {
    let text = format!(
        "{{\n  \"serial\": {serial},\n  \"lineage\": \"{lineage}\",\n  \"resources\": [\n    {{\"mode\": \"managed\", \"type\": \"vultr_block_storage\", \"instances\": [{{}}]}}\n  ]\n}}\n\n"
    );
    StateFile::parse(text.into_bytes()).unwrap()
}

/// The `op` call an owner makes to fill in an item titled `personal`, which drydock ignores.
pub fn personal_by_hand<'a>(fields: &[&'a str]) -> Vec<&'a str> {
    by_hand("personal", fields)
}

/// The `op` call an owner makes to make the Mac's item titled `title` with `fields`.
pub fn mac_by_hand<'a>(title: &'a str, fields: &[&'a str]) -> Vec<&'a str> {
    by_hand(title, fields)
}

fn by_hand<'a>(title: &'a str, fields: &[&'a str]) -> Vec<&'a str> {
    let create = [
        "item",
        "create",
        "--category",
        "Secure Note",
        "--title",
        title,
        "--vault",
        "drydock",
        "--tags",
        "drydock",
    ];
    [&create[..], fields].concat()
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

pub fn mac_with(overrides: Vec<(&'static str, PathBuf)>) -> Runner {
    Runner::mac_with(move |name| {
        overrides
            .iter()
            .find(|(var, _)| *var == name)
            .map(|(_, path)| path.clone().into())
            .or_else(|| std::env::var_os(name))
    })
}
