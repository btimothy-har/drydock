//! A scratch server for `drydock-server plan` and `apply`: stand-ins for `runuser`, `systemctl`
//! and the tool. The `runuser` stand-in runs its command as the current user and marks it as
//! run by `drydock`; every other stand-in refuses to run without that mark.

use std::collections::BTreeMap;
use std::fs::{self, Permissions};
use std::io::Cursor;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use drydock_core::error::Result;
use drydock_core::paths::Paths;
use drydock_core::process::Runner;
use drydock_core::request::Outcome;
use drydock_server::{Phase, run_phases};

pub const SHA: &str = "0123456789abcdef0123456789abcdef01234567";
pub const OTHER_SHA: &str = "89abcdef0123456789abcdef0123456789abcdef";
pub const TOKEN: &str = "ops_tok-1.A_b=+/z";
pub const ANSWER: &str = "1Password answered: 87 requests left today";

pub const RUNUSER: &str = r#"#!/bin/sh
echo "runuser $*" >>__LOG__/calls
export -p >>__LOG__/env
[ "$1 $2 $3" = "-u drydock --" ] || exit 99
[ ! -e __LOG__/runuser-fails ] || exit 125
shift 3
FAKE_AS=drydock exec "$@"
"#;

// Root for the phase that asks, unless `not-root` is there; the real `id` for what runs as
// `drydock`.
pub const ID: &str = "#!/bin/sh\n[ ! -e __LOG__/not-root ] || { echo 1000; exit 0; }\n[ \"$FAKE_AS\" = drydock ] && exec __ID__ \"$@\"\necho 0\n";

// A reload writes down, in `reload-sees`, the commit of the bundle it finds. A start notes in
// `start-after-phase` whether a test phase had run, and fails when `start-fails` is there; a
// show answers what `main-status` holds.
pub const SYSTEMCTL: &str = r#"#!/bin/sh
[ "$FAKE_AS" = drydock ] || exit 99
echo "systemctl $* HOME=$HOME XDG_RUNTIME_DIR=$XDG_RUNTIME_DIR" >>__LOG__/calls
export -p >>__LOG__/env
[ "$2" != daemon-reload ] || echo "$(cat __ROOT__/usr/local/lib/drydock/COMMIT)" >>__LOG__/reload-sees
if [ "$2" = start ]; then
    if [ -e __ROOT__/phase-ran ]; then echo yes >>__LOG__/start-after-phase; else echo no >>__LOG__/start-after-phase; fi
    [ ! -e __LOG__/start-fails ] || exit 1
fi
if [ "$2" = show ]; then cat __LOG__/main-status; fi
if [ "$2" = enable ]; then
    u=$HOME/.config/systemd/user
    mkdir -p "$u/default.target.wants"
    ln -sfn "$3" "$u/${3##*/}"
    ln -sfn "$3" "$u/default.target.wants/${3##*/}"
fi
"#;

// `drydock-server secrets check` as the real one behaves: it prints one line. With nothing
// said it prints the answer, writes the marker and exits 0; `fail-check` makes it refuse
// (exit 1), `error-check` makes it die with an error on stderr and nothing on stdout, and
// `throttle-check` makes it say 1Password is limiting requests (exit 75).
const TOOL: &str = r#"#!/bin/sh
[ "$FAKE_AS" = drydock ] || exit 99
echo "drydock-server $* DRYDOCK_ROOT=$DRYDOCK_ROOT" >>__LOG__/calls
export -p >>__LOG__/env
[ "$*" = "secrets check" ] || exit 98
if [ -e __LOG__/fail-check ]; then
    echo "1Password did not answer: it refused the token, the network is down or op failed; if it refused the token, replace it: run sudo rm /home/drydock/.config/drydock/op.env on the server, then apply again"
    exit 1
fi
if [ -e __LOG__/error-check ]; then
    echo "drydock-server: cannot read op.env" >&2
    exit 1
fi
if [ -e __LOG__/throttle-check ]; then
    echo "1Password is limiting requests; try again later"
    exit 75
fi
echo "1Password answered: 87 requests left today"
: >"$DRYDOCK_ROOT/home/drydock/.config/drydock/op-checked"
"#;

// Switches nothing but puts `op` in the profile, unless `no-op` is there, and exits with
// the code in `setup-exit`, after saying what is in `setup-stderr` on standard error. What
// it was given on standard input is written to `setup-stdin`.
pub const SETUP: &str = r#"#!/bin/sh
[ "$FAKE_AS" = drydock ] || exit 99
echo "setup.sh HOME=$HOME USER=$USER LOGNAME=$LOGNAME PATH=$PATH" >>__LOG__/calls
export -p >>__LOG__/env
PATH="$PATH:__TOOLS__"
cat >__LOG__/setup-stdin
[ ! -e __LOG__/setup-stderr ] || cat __LOG__/setup-stderr >&2
[ ! -e __LOG__/setup-exit ] || exit "$(cat __LOG__/setup-exit)"
[ ! -e __LOG__/no-op ] || exit 0
mkdir -p "$HOME/.nix-profile/bin"
printf '#!/bin/sh\n' >"$HOME/.nix-profile/bin/op"
chmod +x "$HOME/.nix-profile/bin/op"
"#;

// A script is never written while another test is starting a child: a child forked in that
// window holds the script open for writing and the kernel refuses to run it (ETXTBSY).
static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

// What a table row does to a server before it is planned or applied.
pub type Change = fn(&World);

pub struct Run {
    pub result: Result<i32>,
    pub out: String,
}

impl Run {
    // The one line a plan or apply printed, once it is held to be the compact JSON of an
    // `Outcome` and the exit status 0.
    pub fn document(&self) -> String {
        assert_eq!(self.result, Ok(0));
        let line = self
            .out
            .strip_suffix('\n')
            .expect("the output ends in a newline");
        assert!(!line.contains('\n'), "more than one line: {:?}", self.out);
        let outcome = Outcome::parse(line).unwrap();
        assert_eq!(serde_json::to_string(&outcome).unwrap(), line);
        line.to_owned()
    }

    // The step and message of the failure in the document.
    pub fn failed(&self) -> (String, String) {
        let outcome = Outcome::parse(&self.document()).unwrap();
        let failed = outcome.failed.expect("the document holds a failure");
        (failed.step.as_str().to_owned(), failed.message)
    }

    // The run printed a document that holds no failure.
    pub fn ok(&self) {
        let outcome = Outcome::parse(&self.document()).unwrap();
        assert_eq!(outcome.failed, None);
    }
}

pub const BUNDLE: &str = r#"{"step":"bundle","did":"changed"}"#;
pub const TOOL_STEP: &str = r#"{"step":"tool","did":"changed"}"#;
pub const OP_TOKEN: &str = r#"{"step":"op-token","did":"created"}"#;
pub const PROFILE: &str = r#"{"step":"profile","did":"changed"}"#;
pub const UNITS: &str = r#"{"step":"units","did":"changed"}"#;
pub const OP_CHECK: &str = r#"{"step":"op-check","did":"changed"}"#;
// Every step of a first apply, in order.
pub const ALL_STEPS: [&str; 6] = [BUNDLE, TOOL_STEP, OP_TOKEN, PROFILE, UNITS, OP_CHECK];
pub const NOT_FAILED: &str = "null";

// The `failed` of a document.
pub fn fail(step: &str, message: &str) -> String {
    let message = serde_json::to_string(message).unwrap();
    format!(r#"{{"step":"{step}","message":{message}}}"#)
}

// The line a plan or apply prints, with no notes.
pub fn doc(steps: &[&str], failed: &str) -> String {
    let steps = steps.join(",");
    format!(r#"{{"version":1,"steps":[{steps}],"notes":[],"failed":{failed}}}"#)
}

// A fresh server: the platform user's empty home, a stage of `SHA` and the tool in the store.
pub struct World {
    pub dir: PathBuf,
    _serial: MutexGuard<'static, ()>,
}

impl World {
    pub fn new() -> World {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-platform-{}-{n}", std::process::id()));
        let world = World {
            dir,
            _serial: serial,
        };
        for sub in [
            "bin",
            "log",
            "root/usr/local/lib",
            "root/home/drydock",
            "root/nix/store/abc-drydock/bin",
            "root/nix/var/nix/gcroots",
            "root/var/lib/drydock/stage/tree/units",
        ] {
            fs::create_dir_all(world.dir.join(sub)).unwrap();
        }
        world.script("bin/runuser", RUNUSER);
        world.script("bin/systemctl", SYSTEMCTL);
        let id = std::env::split_paths(&std::env::var_os("PATH").unwrap())
            .map(|dir| dir.join("id"))
            .find(|candidate| candidate.is_file())
            .unwrap();
        world.script("bin/id", &ID.replace("__ID__", id.to_str().unwrap()));
        world.script("root/nix/store/abc-drydock/bin/drydock-server", TOOL);
        world.script("root/var/lib/drydock/stage/tree/setup.sh", SETUP);
        let unit = "root/var/lib/drydock/stage/tree/units/drydock-secrets.service";
        fs::write(world.dir.join(unit), "[Service]\n").unwrap();
        world.set_commit(SHA);
        world
    }

    // A server that has had its first apply.
    pub fn applied() -> World {
        let world = World::new();
        world.apply(TOKEN).ok();
        world
    }

    pub fn script(&self, relative: &str, body: &str) {
        let path = self.dir.join(relative);
        let log = self.dir.join("log").display().to_string();
        let root = self.root().display().to_string();
        let body = body.replace("__LOG__", &log).replace("__ROOT__", &root);
        let tools = std::env::var("PATH").unwrap();
        fs::write(&path, body.replace("__TOOLS__", &tools)).unwrap();
        fs::set_permissions(&path, Permissions::from_mode(0o755)).unwrap();
    }

    pub fn set_commit(&self, commit: &str) {
        fs::write(self.stage().join("COMMIT"), format!("{commit}\n")).unwrap();
    }

    pub fn root(&self) -> PathBuf {
        self.dir.join("root")
    }

    pub fn paths(&self) -> Paths {
        Paths::new(self.root())
    }

    pub fn stage(&self) -> PathBuf {
        self.root().join("var/lib/drydock/stage")
    }

    pub fn exe(&self) -> PathBuf {
        self.root().join("nix/store/abc-drydock/bin/drydock-server")
    }

    pub fn home(&self) -> PathBuf {
        self.paths().drydock_home()
    }

    pub fn unit_link(&self) -> PathBuf {
        self.home()
            .join(".config/systemd/user/drydock-secrets.service")
    }

    pub fn runner(&self) -> Runner {
        let path = format!(
            "{}:{}",
            self.dir.join("bin").display(),
            std::env::var("PATH").unwrap()
        );
        Runner::server_with(move |name| (name == "PATH").then(|| path.clone().into()))
    }

    pub fn run(&self, args: &[&str], stdin: &str) -> Run {
        self.run_from(&self.exe(), args, stdin)
    }

    pub fn run_from(&self, exe: &Path, args: &[&str], stdin: &str) -> Run {
        self.run_phases_from(&[], exe, args, stdin)
    }

    pub fn run_phases_from(&self, phases: &[Phase], exe: &Path, args: &[&str], stdin: &str) -> Run {
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        let mut out = Vec::new();
        // The platform alone unless a test gives phases: the rows of the phase table have
        // their own tests.
        let result = run_phases(
            phases,
            exe,
            &args,
            &self.paths(),
            &self.runner(),
            &mut Cursor::new(stdin.as_bytes()),
            &mut out,
        );
        Run {
            result,
            out: String::from_utf8(out).unwrap(),
        }
    }

    pub fn command(&self, command: &str, stdin: &str) -> Run {
        self.run(&[command, "--stage", self.stage().to_str().unwrap()], stdin)
    }

    // `command` with the rows of a phase table that a test gives.
    pub fn command_with(&self, phases: &[Phase], command: &str, stdin: &str) -> Run {
        let stage = self.stage();
        let args = [command, "--stage", stage.to_str().unwrap()];
        self.run_phases_from(phases, &self.exe(), &args, stdin)
    }

    // The line a plan of a request without apps prints.
    pub fn plan(&self) -> String {
        self.command("plan", &request(None)).document()
    }

    // An apply of a request without apps; an empty `token` supplies none.
    pub fn apply(&self, token: &str) -> Run {
        let token = (!token.is_empty()).then_some(token);
        self.command("apply", &request(token))
    }

    pub fn log(&self, file: &str) -> String {
        fs::read_to_string(self.dir.join("log").join(file)).unwrap_or_default()
    }

    // Tells a stand-in what to do: `setup-exit`, `setup-stderr`, `no-op`, `fail-check`,
    // `throttle-check` or `runuser-fails`.
    pub fn flag(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.dir.join("log").join(name), content).unwrap();
    }

    // The calls the stand-ins wrote down, in order, starting with `program`.
    pub fn calls(&self, program: &str) -> Vec<String> {
        let calls = self.log("calls");
        let prefix = format!("{program} ");
        let calls = calls.lines().filter(|call| call.starts_with(&prefix));
        calls.map(str::to_owned).collect()
    }

    // What the stand-ins besides `runuser` were run with, in order.
    pub fn steps(&self) -> Vec<String> {
        let calls = self.log("calls");
        let steps = calls.lines().filter(|call| !call.starts_with("runuser "));
        steps.map(str::to_owned).collect()
    }

    pub fn wants_link(&self) -> PathBuf {
        let wants = self
            .home()
            .join(".config/systemd/user/default.target.wants");
        wants.join("drydock-secrets.service")
    }

    // Every file, folder and link under the root: its kind, mode and content or target.
    pub fn snapshot(&self) -> BTreeMap<String, String> {
        fn walk(root: &Path, dir: &Path, into: &mut BTreeMap<String, String>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                let meta = fs::symlink_metadata(&path).unwrap();
                let mode = meta.permissions().mode() & 0o7777;
                let what = if meta.is_dir() {
                    walk(root, &path, into);
                    format!("dir {mode:o}")
                } else if meta.is_symlink() {
                    format!("link {}", fs::read_link(&path).unwrap().display())
                } else {
                    let content = String::from_utf8_lossy(&fs::read(&path).unwrap()).into_owned();
                    format!("file {mode:o} {content}")
                };
                let relative = path.strip_prefix(root).unwrap().display().to_string();
                into.insert(relative, what);
            }
        }
        let mut files = BTreeMap::new();
        walk(&self.root(), &self.root(), &mut files);
        files
    }
}

impl Drop for World {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

// A request without apps that names the vault `ops` and carries the 1Password token, when
// there is one.
pub fn request(vault_token: Option<&str>) -> String {
    request_naming(Some("ops"), vault_token)
}

// The same, naming the vault a test gives, or none.
pub fn request_naming(vault: Option<&str>, vault_token: Option<&str>) -> String {
    serde_json::json!({
        "version": 1,
        "vault": vault,
        "apps": {},
        "tunnel_token": null,
        "vault_token": vault_token,
        "storage": null,
    })
    .to_string()
}

pub fn lines(out: &str) -> Vec<String> {
    out.lines().map(str::to_owned).collect()
}

pub fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path).unwrap()
}

pub fn mode(path: impl AsRef<Path>) -> u32 {
    fs::symlink_metadata(path).unwrap().permissions().mode() & 0o7777
}
