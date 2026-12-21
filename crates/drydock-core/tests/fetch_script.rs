//! The server's fetch script run for real with `sh`, against stand-ins for curl, nix, uname and
//! sha256sum, and the command and types the Mac sends it.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use drydock_core::paths::{FETCH_SCRIPT, LOCK_FILE, NIX_BIN, RELEASE_DOWNLOADS, STAGE_DIR};
use drydock_core::process::fetch_cmd;
use drydock_core::types::{ReleaseVersion, ServerRelease, Sha256};

// A script is never written while another test is starting a child: a child forked in that
// window holds the script open for writing and the kernel refuses to run it (ETXTBSY).
static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

// The bytes of the release's program, and their SHA-256.
const PROGRAM: &[u8] = b"a server program\n";
const PROGRAM_SHA: &str = "88f177366f6064e12e179592e44a0a69df224d22c25872d3b2d80a5418f23b17";
const NO_SHA: &str = "0000000000000000000000000000000000000000000000000000000000000000";

struct Server {
    dir: PathBuf,
    _serial: MutexGuard<'static, ()>,
}

struct Outcome {
    code: Option<i32>,
    stderr: String,
}

impl Server {
    // A server of the given CPU with nix, and the release's program for both CPUs in the folder
    // the downloads are taken from.
    fn of_cpu(cpu: &str) -> Server {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-fetch-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("bin")).unwrap();
        fs::create_dir_all(dir.join("assets/v1.2.3")).unwrap();
        fs::create_dir_all(dir.join("stage")).unwrap();
        let server = Server {
            dir,
            _serial: serial,
        };
        fs::write(server.dir.join("cpu"), cpu).unwrap();
        for asset in ["x86_64", "aarch64"] {
            fs::write(
                server
                    .dir
                    .join(format!("assets/v1.2.3/drydock-server-{asset}-linux")),
                PROGRAM,
            )
            .unwrap();
        }
        server.stand_in(
            "bin/uname",
            "#!/bin/sh\ntouch \"${0%/*}/../uname.called\"\ncat \"${0%/*}/../cpu\"\n",
        );
        // Records its arguments one a line, then copies the file it is told to download, or
        // exits with the status in `curl.status`.
        server.stand_in(
            "bin/curl",
            "#!/bin/sh\nd=${0%/*}/..\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/curl.argv\"\n\
             [ ! -f \"$d/curl.status\" ] || exit \"$(cat \"$d/curl.status\")\"\n\
             for a in \"$@\"; do [ \"$prev\" = --output ] && out=$a; prev=$a; done\n\
             cp \"$a\" \"$out\"\n",
        );
        // `sha256sum -c -` on a Mac, which has only shasum: reads `<hash>  <file>`.
        server.stand_in(
            "bin/sha256sum",
            "#!/bin/sh\nread -r want file\ngot=$(shasum -a 256 \"$file\" | cut -d' ' -f1)\n[ \"$want\" = \"$got\" ]\n",
        );
        // Logs each call; `store add` also keeps what the folder held at that moment and prints
        // the store folder, `build --out-link` makes the link; `store.status` and `build.status`
        // make the call fail with that status.
        server.stand_in(
            "nix",
            "#!/bin/sh\nd=${0%/*}\nprintf '%s\\n' \"$*\" >>\"$d/nix.calls\"\n\
             case \"$1 $2\" in\n\
             'store add') for a in \"$@\"; do folder=$a; done\n\
             cp \"$folder/bin/drydock-server\" \"$d/seen\"\n\
             ls -l \"$folder/bin/drydock-server\" | cut -c1-10 >\"$d/seen.mode\"\n\
             [ ! -f \"$d/store.status\" ] || exit \"$(cat \"$d/store.status\")\"\n\
             echo \"$d/store/h-drydock-server\" ;;\n\
             build*) [ ! -f \"$d/build.status\" ] || exit \"$(cat \"$d/build.status\")\"\n\
             ln -s \"$4\" \"$3\" ;;\n\
             esac\n",
        );
        server
    }

    fn stand_in(&self, name: &str, body: &str) {
        let path = self.dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn stage(&self) -> String {
        self.dir.join("stage").display().to_string()
    }

    fn downloads(&self) -> String {
        self.dir.join("assets").display().to_string()
    }

    // The script with the server's paths replaced by the scratch ones, run with the version
    // and the hashes the Mac sends.
    fn run(&self, x86_64: &str, aarch64: &str) -> Outcome {
        let script = FETCH_SCRIPT
            .replace(NIX_BIN, &self.dir.join("nix").display().to_string())
            .replace(STAGE_DIR, &self.stage())
            .replace(RELEASE_DOWNLOADS, &self.downloads());
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        let out = Command::new("sh")
            .args(["-c", &script, "sh", "1.2.3", x86_64, aarch64])
            .env("PATH", path)
            .output()
            .unwrap();
        Outcome {
            code: out.status.code(),
            stderr: String::from_utf8_lossy(&out.stderr).into_owned(),
        }
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.dir.join(name)).unwrap_or_default()
    }

    fn lines(&self, name: &str) -> Vec<String> {
        self.read(name).lines().map(str::to_owned).collect()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
fn a_matching_hash_puts_the_download_in_the_store_and_links_the_stage_to_it() {
    let server = Server::of_cpu("x86_64");

    let out = server.run(PROGRAM_SHA, NO_SHA);

    assert_eq!(out.stderr, "");
    assert_eq!(out.code, Some(0));
    let calls = server.lines("nix.calls");
    let folder = calls[0]
        .strip_prefix("store add --name drydock-server ")
        .expect("the first nix call adds the download to the store");
    assert_eq!(
        calls[1..],
        [format!(
            "build --out-link {}/result {}/store/h-drydock-server",
            server.stage(),
            server.dir.display()
        )]
    );
    assert_eq!(
        server.lines("curl.argv"),
        [
            "--fail",
            "--silent",
            "--show-error",
            "--location",
            "--proto",
            "=https",
            "--tlsv1.2",
            "--max-time",
            "120",
            "--output",
            &format!("{folder}/bin/drydock-server"),
            &format!("{}/v1.2.3/drydock-server-x86_64-linux", server.downloads()),
        ]
    );
    assert_eq!(fs::read(server.dir.join("seen")).unwrap(), PROGRAM);
    assert_eq!(server.read("seen.mode").trim(), "-rwxr-xr-x");
    assert!(!Path::new(folder).parent().unwrap().exists());
}

#[test]
fn each_cpu_is_checked_against_its_own_hash_only() {
    for (cpu, x86_64, aarch64) in [
        ("aarch64", NO_SHA, PROGRAM_SHA),
        ("x86_64", PROGRAM_SHA, NO_SHA),
    ] {
        let server = Server::of_cpu(cpu);

        let out = server.run(x86_64, aarch64);

        assert_eq!(out.stderr, "", "{cpu}");
        assert_eq!(out.code, Some(0), "{cpu}");
        let argv = server.lines("curl.argv");
        assert_eq!(
            argv.last().unwrap(),
            &format!("{}/v1.2.3/drydock-server-{cpu}-linux", server.downloads())
        );
    }
}

#[test]
fn a_stage_that_holds_the_build_is_left_alone_even_on_a_server_without_nix() {
    let server = Server::of_cpu("x86_64");
    fs::remove_file(server.dir.join("nix")).unwrap();
    let bin = server.dir.join("stage/result/bin");
    fs::create_dir_all(&bin).unwrap();
    fs::write(bin.join("drydock-server"), "#!/bin/sh\n").unwrap();
    fs::set_permissions(
        bin.join("drydock-server"),
        fs::Permissions::from_mode(0o755),
    )
    .unwrap();

    let out = server.run(PROGRAM_SHA, PROGRAM_SHA);

    assert_eq!(out.stderr, "");
    assert_eq!(out.code, Some(0));
    for untouched in ["curl.argv", "nix.calls", "uname.called"] {
        assert!(!server.dir.join(untouched).exists(), "{untouched}");
    }
}

type Setup = fn(&Server);
type Said = fn(&Server) -> String;

struct Failure {
    case: &'static str,
    cpu: &'static str,
    setup: Setup,
    said: Said,
    nix_calls: usize,
    downloaded: bool,
}

fn url(server: &Server) -> String {
    format!("{}/v1.2.3/drydock-server-x86_64-linux", server.downloads())
}

fn curl_exits_with(server: &Server, status: &str) {
    fs::write(server.dir.join("curl.status"), status).unwrap();
}

fn unreachable(server: &Server) -> String {
    format!(
        "the server program could not be downloaded from {}: GitHub may be unreachable\n",
        url(server)
    )
}

const NOT_IN_STORE: &str = "the server program could not be put in the Nix store\n";
const NO_SCRATCH: &str = "could not make a scratch folder for the download\n";

#[test]
fn every_failure_exits_1_with_one_sentence_installs_nothing_and_leaves_no_scratch_folder() {
    let failures = [
        Failure {
            case: "bytes that do not match the hash",
            cpu: "x86_64",
            setup: |s| {
                fs::write(
                    s.dir.join("assets/v1.2.3/drydock-server-x86_64-linux"),
                    b"other",
                )
                .unwrap()
            },
            said: |_| {
                "the server program downloaded for x86_64 does not match the hash this drydock was released with; the server holds no program yet: run the same command again, or build drydock from a clone\n".to_owned()
            },
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "an HTTP error, a missing asset or a server error alike",
            cpu: "x86_64",
            setup: |s| curl_exits_with(s, "22"),
            said: |s| format!("GitHub answered with an error for {}\n", url(s)),
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "a host that cannot be resolved",
            cpu: "x86_64",
            setup: |s| curl_exits_with(s, "6"),
            said: unreachable,
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "a timeout",
            cpu: "x86_64",
            setup: |s| curl_exits_with(s, "28"),
            said: unreachable,
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "a curl that ends with the status of the lock",
            cpu: "x86_64",
            setup: |s| curl_exits_with(s, "99"),
            said: unreachable,
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "a curl that ends with the status 76",
            cpu: "x86_64",
            setup: |s| curl_exits_with(s, "76"),
            said: unreachable,
            nix_calls: 0,
            downloaded: true,
        },
        Failure {
            case: "a CPU the release has no program for",
            cpu: "riscv64",
            setup: |_| {},
            said: |_| {
                "no server program for riscv64: the release has programs for x86_64 and aarch64 only\n".to_owned()
            },
            nix_calls: 0,
            downloaded: false,
        },
        Failure {
            case: "a server without nix",
            cpu: "x86_64",
            setup: |s| fs::remove_file(s.dir.join("nix")).unwrap(),
            said: |_| {
                "nix is not installed on this server yet: cloud-init may still be running\n"
                    .to_owned()
            },
            nix_calls: 0,
            downloaded: false,
        },
        Failure {
            case: "a store that refuses the program, with the status of the lock",
            cpu: "x86_64",
            setup: |s| fs::write(s.dir.join("store.status"), "99").unwrap(),
            said: |_| NOT_IN_STORE.to_owned(),
            nix_calls: 1,
            downloaded: true,
        },
        Failure {
            case: "a link that cannot be made, with the status 76",
            cpu: "x86_64",
            setup: |s| fs::write(s.dir.join("build.status"), "76").unwrap(),
            said: |_| NOT_IN_STORE.to_owned(),
            nix_calls: 2,
            downloaded: true,
        },
        Failure {
            case: "a scratch folder that cannot be made, with the status of the lock",
            cpu: "x86_64",
            setup: |s| s.stand_in("bin/mktemp", "#!/bin/sh\nexit 99\n"),
            said: |_| NO_SCRATCH.to_owned(),
            nix_calls: 0,
            downloaded: false,
        },
    ];
    for failure in failures {
        let server = Server::of_cpu(failure.cpu);
        (failure.setup)(&server);

        let out = server.run(PROGRAM_SHA, PROGRAM_SHA);

        assert_eq!(out.stderr, (failure.said)(&server), "{}", failure.case);
        assert_eq!(out.code, Some(1), "{}", failure.case);
        assert_eq!(
            server.lines("nix.calls").len(),
            failure.nix_calls,
            "{}",
            failure.case
        );
        assert!(
            !server.dir.join("stage/result").exists(),
            "{}",
            failure.case
        );
        let argv = server.lines("curl.argv");
        assert_eq!(!argv.is_empty(), failure.downloaded, "{}", failure.case);
        if failure.downloaded {
            let scratch = Path::new(&argv[10]).ancestors().nth(3).unwrap();
            assert!(!scratch.exists(), "{}", failure.case);
        }
    }
}

#[test]
fn the_fetch_command_runs_the_quoted_script_under_the_lock_with_version_and_both_hashes() {
    let release = ServerRelease {
        version: ReleaseVersion::try_from("1.2.3".to_owned()).unwrap(),
        sha256_x86_64: Sha256::try_from("a".repeat(64)).unwrap(),
        sha256_aarch64: Sha256::try_from("b".repeat(64)).unwrap(),
    };

    let text = fetch_cmd(&release).as_str().to_owned();

    assert!(!FETCH_SCRIPT.contains('\''));
    assert!(text.contains(LOCK_FILE));
    assert!(text.ends_with(&format!(
        "sh -c '{FETCH_SCRIPT}' sh 1.2.3 {} {}",
        "a".repeat(64),
        "b".repeat(64)
    )));
}
