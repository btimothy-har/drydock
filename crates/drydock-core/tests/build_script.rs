//! The server build script run for real with `sh`, against stand-ins for memory, disk and nix.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use drydock_core::paths::{BUILD_SCRIPT, NIX_BIN, STAGE_DIR};
use drydock_core::process::stage_cmd;
use drydock_core::types::CommitSha;

// A script is never written while another test is starting a child: a child forked in that
// window holds the script open for writing and the kernel refuses to run it (ETXTBSY).
static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Server {
    dir: PathBuf,
    _serial: MutexGuard<'static, ()>,
}

struct Outcome {
    code: Option<i32>,
    stderr: String,
}

impl Server {
    // A server on the very threshold: 700,000 kB of memory and 4,000,000 kB free on /nix, with nix installed.
    fn healthy() -> Server {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-build-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("bin")).unwrap();
        let server = Server {
            dir,
            _serial: serial,
        };
        server.set_memory(700_000);
        server.set_free(4_000_000);
        server.write(
            "nix",
            "#!/bin/sh\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"${0%/*}/argv\"\n",
        );
        server
    }

    fn write(&self, name: &str, body: &str) {
        let path = self.dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn set_memory(&self, kb: u64) {
        let text = format!("MemTotal:       9999999 kB\nMemAvailable:   {kb} kB\n");
        fs::write(self.dir.join("meminfo"), text).unwrap();
    }

    fn set_free(&self, kb: u64) {
        self.write(
            "bin/df",
            &format!("#!/bin/sh\necho 'Filesystem 1024-blocks Used Available Capacity Mounted on'\necho 'x 9 9 {kb} 9% /nix'\n"),
        );
    }

    fn argv(&self) -> Option<String> {
        fs::read_to_string(self.dir.join("argv")).ok()
    }

    fn stage(&self) -> String {
        self.dir.join("stage").display().to_string()
    }

    fn path(&self) -> String {
        format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        )
    }

    fn run(&self) -> Outcome {
        let script = BUILD_SCRIPT
            .replace(
                "/proc/meminfo",
                &self.dir.join("meminfo").display().to_string(),
            )
            .replace(NIX_BIN, &self.dir.join("nix").display().to_string())
            .replace(STAGE_DIR, &self.stage());
        let path = self.path();
        let out = Command::new("sh")
            .args(["-c", &script])
            .env("PATH", path)
            .output()
            .unwrap();
        Outcome {
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn too_little_free_memory_refuses_naming_both_numbers_and_starts_no_build() {
    let server = Server::healthy();
    server.set_memory(699_999);
    let out = server.run();
    assert_eq!(out.code, Some(1));
    assert_eq!(
        out.stderr,
        "not enough free memory to build: 699999 kB available, 700000 kB needed\n"
    );
    assert_eq!(server.argv(), None);
}

#[test]
fn too_little_free_space_on_nix_refuses_naming_both_numbers_and_starts_no_build() {
    let server = Server::healthy();
    server.set_free(3_999_999);
    let out = server.run();
    assert_eq!(out.code, Some(1));
    assert_eq!(
        out.stderr,
        "not enough free space on /nix to build: 3999999 kB free, 4000000 kB needed\n"
    );
    assert_eq!(server.argv(), None);
}

#[test]
fn a_server_without_nix_refuses_saying_cloud_init_may_still_be_running() {
    let server = Server::healthy();
    fs::remove_file(server.dir.join("nix")).unwrap();
    let out = server.run();
    assert_eq!(out.code, Some(1));
    assert_eq!(
        out.stderr,
        "nix is not installed on this server yet: cloud-init may still be running\n"
    );
}

#[test]
fn a_server_with_enough_memory_and_space_builds_the_staged_tree_on_one_core() {
    let server = Server::healthy();
    let out = server.run();
    assert_eq!(out.code, Some(0));
    let stage = server.stage();
    assert_eq!(
        server.argv().unwrap(),
        format!(
            "build\n--cores\n1\n--max-jobs\n1\n--no-update-lock-file\n--out-link\n{stage}/result\npath:{stage}/tree#drydock-server\n"
        )
    );
}

#[test]
fn the_build_script_has_no_single_quote_and_names_the_nix_and_stage_paths_the_tests_replace() {
    assert!(!BUILD_SCRIPT.contains('\''));
    assert!(BUILD_SCRIPT.contains(NIX_BIN));
    assert!(BUILD_SCRIPT.contains(STAGE_DIR));
}

#[test]
fn the_stage_command_replaces_the_stage_with_the_archive_and_records_the_commit() {
    let server = Server::healthy();
    let scratch = server.dir.join("lib");
    fs::create_dir_all(scratch.join("stage/tree")).unwrap();
    fs::write(scratch.join("stage/tree/left-behind"), "old").unwrap();
    fs::write(scratch.join("stage/old-file"), "old").unwrap();
    server.write("bin/sudo", "#!/bin/sh\nexec \"$@\"\n");
    let src = server.dir.join("src");
    fs::create_dir_all(src.join("a")).unwrap();
    fs::write(src.join("top.txt"), "top\n").unwrap();
    fs::write(src.join("a/inner.txt"), "inner\n").unwrap();
    let archive = Command::new("tar")
        .args(["-c", "-C"])
        .arg(&src)
        .arg(".")
        .output()
        .unwrap()
        .stdout;
    let sha = CommitSha::try_from("0123456789abcdef0123456789abcdef01234567".to_owned()).unwrap();
    let text = stage_cmd(&sha)
        .as_str()
        .replace("/var/lib/drydock", &scratch.display().to_string())
        .replace(" -o root -g root", "");

    let mut child = Command::new("sh")
        .args(["-c", &text])
        .env("PATH", server.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(&archive).unwrap();
    assert!(child.wait().unwrap().success());

    let read = |name: &str| fs::read_to_string(scratch.join(name)).unwrap();
    assert_eq!(read("stage/tree/top.txt"), "top\n");
    assert_eq!(read("stage/tree/a/inner.txt"), "inner\n");
    assert!(!scratch.join("stage/old-file").exists());
    assert!(!scratch.join("stage/tree/left-behind").exists());
    assert_eq!(
        read("stage/COMMIT"),
        "0123456789abcdef0123456789abcdef01234567\n"
    );
}
