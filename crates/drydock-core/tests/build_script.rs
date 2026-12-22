//! The server build script run for real with `sh`, against stand-ins for memory, disk and nix.

use std::fs;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};
use std::time::Duration;

use drydock_core::paths::{BUILD_SCRIPT, EXIT_LOCK_BUSY, LOCK_FILE, NIX_BIN, STAGE_DIR};
use drydock_core::process::{
    apply_cmd, build_cmd, plan_cmd, probe_cmd, purge_cmd, set_hash_cmd, stage_cmd, state_cmd,
    stop_tunnel_cmd,
};
use drydock_core::types::{AppName, CloudflareHash, CommitSha};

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

    // The server's `/var/lib/drydock`, and the file its lock is taken on.
    fn scratch(&self) -> PathBuf {
        self.dir.join("lib")
    }

    fn lock(&self) -> PathBuf {
        self.dir.join("lock")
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
fn a_stage_that_already_holds_its_build_is_not_built_again() {
    let server = Server::healthy();
    hold_build(&server.dir.join("stage"));

    let out = server.run();

    assert_eq!(out.code, Some(0));
    assert_eq!(server.argv(), None);
}

#[test]
fn the_build_script_has_no_single_quote_and_names_the_nix_and_stage_paths_the_tests_replace() {
    assert!(!BUILD_SCRIPT.contains('\''));
    assert!(BUILD_SCRIPT.contains(NIX_BIN));
    assert!(BUILD_SCRIPT.contains(STAGE_DIR));
}

fn hold_build(stage: &Path) -> PathBuf {
    let bin = stage.join("result/bin");
    fs::create_dir_all(&bin).unwrap();
    let program = bin.join("drydock-server");
    fs::write(&program, "#!/bin/sh\n").unwrap();
    fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
    program
}

const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
const OTHER_SHA: &str = "89abcdef0123456789abcdef0123456789abcdef";

// A remote text started over the server's scratch folder as its `/var/lib/drydock` and a lock
// file of its own, with `sudo` standing in, and a `flock` that only runs the command where there
// is none (the tests that need the real one are ignored there); `input` is its standard input.
fn start(server: &Server, text: &str, input: &[u8]) -> Child {
    server.write("bin/sudo", "#!/bin/sh\numask 022\nexec \"$@\"\n");
    if Command::new("flock").arg("--version").output().is_err() {
        server.write("bin/flock", "#!/bin/sh\nshift 5\nexec \"$@\"\n");
    }
    let text = text
        .replace("/var/lib/drydock", &server.scratch().display().to_string())
        .replace(" -o root -g root", "")
        .replace(LOCK_FILE, &server.lock().display().to_string())
        .replace(
            "/proc/meminfo",
            &server.dir.join("meminfo").display().to_string(),
        )
        .replace(NIX_BIN, &server.dir.join("nix").display().to_string());
    let mut child = Command::new("sh")
        .args(["-c", &text])
        .env("PATH", server.path())
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    // A command that never reads its input has ended by now, or ends without it.
    let _ = child.stdin.take().unwrap().write_all(input);
    child
}

// An archive of a folder of two files.
fn archive(server: &Server) -> Vec<u8> {
    let src = server.dir.join("src");
    fs::create_dir_all(src.join("a")).unwrap();
    fs::write(src.join("top.txt"), "top\n").unwrap();
    fs::write(src.join("a/inner.txt"), "inner\n").unwrap();
    let mut tar = Command::new("tar");
    tar.args(["-c", "-C"]).arg(&src).arg(".");
    tar.output().unwrap().stdout
}

fn stage_text(sha: &str) -> String {
    stage_cmd(&CommitSha::try_from(sha.to_owned()).unwrap())
        .as_str()
        .to_owned()
}

fn run_stage(server: &Server, sha: &str) -> bool {
    start(server, &stage_text(sha), &archive(server))
        .wait()
        .unwrap()
        .success()
}

#[test]
fn the_stage_command_replaces_the_stage_with_the_archive_and_records_the_commit() {
    let server = Server::healthy();
    let scratch = server.scratch();
    fs::create_dir_all(scratch.join("stage/tree")).unwrap();
    fs::write(scratch.join("stage/tree/left-behind"), "old").unwrap();
    fs::write(scratch.join("stage/old-file"), "old").unwrap();

    assert!(run_stage(&server, SHA));

    let read = |name: &str| fs::read_to_string(scratch.join(name)).unwrap();
    assert_eq!(read("stage/tree/top.txt"), "top\n");
    assert_eq!(read("stage/tree/a/inner.txt"), "inner\n");
    assert!(!scratch.join("stage/old-file").exists());
    assert!(!scratch.join("stage/tree/left-behind").exists());
    assert_eq!(read("stage/COMMIT"), format!("{SHA}\n"));
}

// A stage that finds a build of its own commit leaves it alone; one that finds the build of
// another commit, or none, replaces the stage, so a build is never taken for a tree it was not
// made from.
#[test]
fn a_stage_leaves_a_build_of_its_own_commit_alone_and_replaces_anything_else() {
    for (held, builds, kept) in [
        (SHA, true, true),
        (OTHER_SHA, true, false),
        (SHA, false, false),
    ] {
        let server = Server::healthy();
        let scratch = server.scratch();
        fs::create_dir_all(scratch.join("stage/tree")).unwrap();
        fs::write(scratch.join("stage/COMMIT"), format!("{held}\n")).unwrap();
        let program = scratch.join("stage/result/bin/drydock-server");
        if builds {
            hold_build(&scratch.join("stage"));
        }

        assert!(run_stage(&server, SHA), "{held} {builds}");

        assert_eq!(program.exists(), kept, "{held} {builds}");
        assert_eq!(
            scratch.join("stage/tree/top.txt").exists(),
            !kept,
            "{held} {builds}"
        );
        let commit = fs::read_to_string(scratch.join("stage/COMMIT")).unwrap();
        assert_eq!(commit, format!("{}\n", if kept { held } else { SHA }));
    }
}

// A nix that leaves the program where it was told to once the test creates the file `go` (or
// after ten seconds, so a test that fails does not leave it hanging).
fn slow_nix(server: &Server) {
    server.write(
        "nix",
        "#!/bin/sh\nd=${0%/*}\necho ran >>\"$d/runs\"\nwhile [ $# -gt 0 ]; do [ \"$1\" = --out-link ] && link=$2; shift; done\ni=0; while [ ! -e \"$d/go\" ] && [ $i -lt 100 ]; do sleep 0.1; i=$((i+1)); done\nmkdir -p \"$link/bin\"\nprintf '#!/bin/sh\\n' >\"$link/bin/drydock-server\"\nchmod +x \"$link/bin/drydock-server\"\n",
    );
}

// Starts a build and returns once its nix is running, which is once it holds the lock.
fn start_slow_build(server: &Server) -> Child {
    slow_nix(server);
    let build = start(server, build_cmd().as_str(), b"");
    let started = (0..200).any(|_| {
        let up = server.dir.join("runs").exists();
        if !up {
            std::thread::sleep(Duration::from_millis(50));
        }
        up
    });
    assert!(started, "the build did not start");
    build
}

// A build of one tree is running when another build and a stage of another tree arrive: both
// are refused at once and leave the stage as it is, so the new commit is never next to the
// other tree's build.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn while_a_build_runs_a_second_build_and_a_stage_are_refused_at_once_and_leave_the_stage_alone() {
    let server = Server::healthy();
    let scratch = server.scratch();
    fs::create_dir_all(scratch.join("stage/tree")).unwrap();
    fs::write(scratch.join("stage/COMMIT"), format!("{OTHER_SHA}\n")).unwrap();
    let mut build = start_slow_build(&server);

    let second = start(&server, build_cmd().as_str(), b"").wait().unwrap();
    let stage = start(&server, &stage_text(SHA), &archive(&server))
        .wait()
        .unwrap();

    assert_eq!(
        (second.code(), stage.code()),
        (Some(EXIT_LOCK_BUSY), Some(EXIT_LOCK_BUSY))
    );
    assert_eq!(
        fs::read_to_string(scratch.join("stage/COMMIT")).unwrap(),
        format!("{OTHER_SHA}\n")
    );
    fs::write(server.dir.join("go"), "").unwrap();
    assert!(build.wait().unwrap().success());
    assert_eq!(
        fs::read_to_string(server.dir.join("runs")).unwrap(),
        "ran\n"
    );
}

#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn the_lock_file_is_made_by_the_first_command_and_only_its_owner_can_open_it() {
    let server = Server::healthy();
    assert!(!server.lock().exists());

    assert!(run_stage(&server, SHA));

    let mode = fs::metadata(server.lock()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

// A program a locked command started and left running does not hold the lock after the command.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn a_program_left_running_by_a_locked_command_does_not_keep_the_lock() {
    let server = Server::healthy();
    let program = hold_build(&server.scratch().join("stage"));
    fs::write(&program, "#!/bin/sh\nsleep 3 &\n").unwrap();

    let first = start(&server, apply_cmd().as_str(), b"").wait().unwrap();
    let second = start(&server, apply_cmd().as_str(), b"").wait().unwrap();

    assert_eq!((first.code(), second.code()), (Some(0), Some(0)));
}

// The private umask is for making the lock file only; the command runs under the umask sudo gave.
#[test]
fn a_locked_command_runs_under_the_umask_it_was_started_with() {
    let server = Server::healthy();
    let program = hold_build(&server.scratch().join("stage"));
    let record = server.dir.join("umask");
    let body = format!("#!/bin/sh\numask >{}\n", record.display());
    fs::write(&program, body).unwrap();

    let status = start(&server, apply_cmd().as_str(), b"").wait().unwrap();

    assert!(status.success());
    assert_eq!(fs::read_to_string(record).unwrap(), "0022\n");
}

// While the lock is held a stage, a build and an apply are refused at once with the status that
// says so; the listed commands that only read or run alone are not.
#[test]
#[cfg_attr(not(target_os = "linux"), ignore = "needs util-linux flock")]
fn while_the_lock_is_held_a_stage_a_build_and_an_apply_are_refused_and_the_unlocked_ones_are_not() {
    let server = Server::healthy();
    let scratch = server.scratch();
    hold_build(&scratch.join("stage"));
    fs::write(scratch.join("stage/COMMIT"), format!("{SHA}\n")).unwrap();
    let app = AppName::try_from("alpha-1".to_owned()).unwrap();
    let hash = CloudflareHash::try_from(format!("sha256:{}", "ab".repeat(32))).unwrap();
    // The holder holds for ten seconds, so a command that waits for it ends well inside them.
    let mut holder = Command::new("flock")
        .arg(server.lock())
        .args(["sh", "-c", "touch held; exec sleep 10"])
        .current_dir(&server.dir)
        .spawn()
        .unwrap();
    let held = (0..200).any(|_| {
        let up = server.dir.join("held").exists();
        if !up {
            std::thread::sleep(Duration::from_millis(20));
        }
        up
    });
    assert!(held, "the lock was not taken");
    let rows = [
        (stage_text(SHA), Some(EXIT_LOCK_BUSY)),
        (build_cmd().as_str().to_owned(), Some(EXIT_LOCK_BUSY)),
        (apply_cmd().as_str().to_owned(), Some(EXIT_LOCK_BUSY)),
        (plan_cmd().as_str().to_owned(), Some(0)),
        (probe_cmd().as_str().to_owned(), Some(0)),
        (state_cmd().as_str().to_owned(), Some(0)),
        (stop_tunnel_cmd().as_str().to_owned(), Some(0)),
        (purge_cmd(&app, None).as_str().to_owned(), Some(0)),
        (set_hash_cmd(&hash).as_str().to_owned(), Some(0)),
    ];
    let input = archive(&server);

    for (text, code) in rows {
        let status = start(&server, &text, &input).wait().unwrap();
        assert_eq!(status.code(), code, "{text}");
    }

    holder.kill().unwrap();
    holder.wait().unwrap();
}
