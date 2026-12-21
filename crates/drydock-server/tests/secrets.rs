//! `drydock-server secrets` against a scratch root, a stand-in `op` and a fixed clock.

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, MutexGuard};

use drydock_core::paths::Paths;
use drydock_core::process::Runner;
use drydock_server::secrets::run_at;
use serde_json::{Value, json};

const NOW: u64 = 1_800_000_000;
const TOKEN: &str = "ops_fake-token.value=1";
const SECRET: &str = "hunter2-s3cr3t-value";
const STATE: &str = include_str!("../../drydock-core/tests/fixtures/state.json");

// What the stand-in item becomes: sorted, raw, one `KEY=value` per line.
const WRITTEN: &str = "API_URL=https://api.example.test\nDB_PASSWORD=hunter2-s3cr3t-value\n";

const NOT_ANSWERED: &str = "1Password did not answer: it refused the token, the network is down or op failed; if it refused the token, replace it: run sudo rm /home/drydock/.config/drydock/op.env on the server, then apply again\n";
const THROTTLED: &str = "1Password is limiting requests; try again later\n";
const NO_ROW: &str = "1Password answered, but its rate-limit table has no readable account row\n";

// The fixture's apps with the vault and the item titles this file's server holds.
fn base_state() -> Value {
    let mut state: Value = serde_json::from_str(STATE).unwrap();
    state["vault"] = json!("srv-orchard");
    for app in ["alpha", "old", "zulu"] {
        state["apps"][app]["secrets_item"] = json!(format!("app-{app}"));
    }
    state
}

// Records each call's arguments and the token it was given, then answers from the files
// `<ratelimit|get>.out`, `.err` and `.rc` beside it. Shell built-ins only: a server child's
// PATH is this folder alone.
const OP: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$*" >>"$d/op.args"
printf '%s\n' "${OP_SERVICE_ACCOUNT_TOKEN-unset}" >>"$d/op.token"
case "$1" in service-account) k=ratelimit ;; *) k=get ;; esac
show() { if [ -f "$1" ]; then while IFS= read -r line || [ -n "$line" ]; do printf '%s\n' "$line"; done <"$1"; fi; }
show "$d/$k.out"
show "$d/$k.err" >&2
rc=0
if [ -f "$d/$k.rc" ]; then read -r rc <"$d/$k.rc"; fi
exit "$rc"
"#;

// A script is never written while another test is starting a child: a child forked in that
// window holds the script open for writing and the kernel refuses to run it (ETXTBSY).
static SERIAL: Mutex<()> = Mutex::new(());
static COUNTER: AtomicUsize = AtomicUsize::new(0);

struct Server {
    dir: PathBuf,
    _serial: MutexGuard<'static, ()>,
}

struct Outcome {
    code: i32,
    out: String,
}

// What `op service-account ratelimit` prints in the documentation, `left` requests left.
fn ratelimit_table(left: u64) -> String {
    format!(
        "TYPE       ACTION        LIMIT    USED    REMAINING    RESET\n\
         token      write         100      0       100          N/A\n\
         token      read          1000     0       1000         N/A\n\
         account    read_write    1000     {}       {left}          23 hours from now\n",
        1000 - left
    )
}

fn item() -> String {
    json!({"id": "x", "fields": [
        {"label": "DB_PASSWORD", "type": "CONCEALED", "value": SECRET},
        {"label": "API_URL", "type": "STRING", "value": "https://api.example.test"},
        {"label": "notesPlain", "purpose": "NOTES", "type": "STRING", "value": "a note"},
        {"label": "TLS_KEY", "type": "CONCEALED", "value": "line1\nline2"},
        {"label": "bad label", "type": "STRING", "value": "x1"},
        {"label": "TOTP", "type": "OTP", "value": "otpauth://x"},
        {"label": "EMPTY", "type": "STRING"},
        {"label": "DB_PASSWORD", "type": "STRING", "value": "duplicate"}]})
    .to_string()
}

impl Server {
    // Alpha and zulu are live, old is retired; 1000 requests are left and every item is `item()`.
    fn new() -> Server {
        let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
        let n = COUNTER.fetch_add(1, Ordering::SeqCst);
        let dir = std::env::temp_dir().join(format!("drydock-secrets-{}-{n}", std::process::id()));
        fs::create_dir_all(dir.join("bin")).unwrap();
        let server = Server {
            dir,
            _serial: serial,
        };
        let op = server.dir.join("bin/op");
        fs::write(&op, OP).unwrap();
        fs::set_permissions(&op, fs::Permissions::from_mode(0o755)).unwrap();
        server.put(server.paths().state_file(), &base_state().to_string());
        let token = format!("OP_SERVICE_ACCOUNT_TOKEN={TOKEN}\n");
        server.put(server.paths().op_env(), &token);
        for app in ["alpha", "old", "zulu"] {
            fs::create_dir_all(server.app_dir(app)).unwrap();
        }
        server.left(1000);
        server.answer("get", &item(), "", 0);
        server
    }

    fn paths(&self) -> Paths {
        Paths::new(self.dir.join("root"))
    }

    fn put(&self, path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    // `kind` is `ratelimit` or `get`.
    fn answer(&self, kind: &str, out: &str, err: &str, rc: u8) {
        for (ext, text) in [("out", out), ("err", err), ("rc", &rc.to_string())] {
            fs::write(self.dir.join("bin").join(format!("{kind}.{ext}")), text).unwrap();
        }
    }

    fn left(&self, n: u64) {
        self.answer("ratelimit", &ratelimit_table(n), "", 0);
    }

    // The guard's own files sit beside the ledger.
    fn guard_file(&self, name: &str) -> PathBuf {
        self.paths().ledger().with_file_name(name)
    }

    fn budget(&self, age: u64, left: u64) {
        let text = format!("{} {left}\n", NOW - age);
        self.put(self.guard_file("budget"), &text);
    }

    fn pause(&self, until: u64) {
        self.put(self.guard_file("pause"), &format!("{until}\n"));
    }

    fn ledger(&self, age: u64, app: &str, times: usize) {
        let text = format!("{} {app}\n", NOW - age).repeat(times);
        self.put(self.guard_file("ledger"), &text);
    }

    fn app_dir(&self, app: &str) -> PathBuf {
        self.paths().secrets_dir().join(format!("app-{app}"))
    }

    fn env_file(&self, app: &str) -> PathBuf {
        self.app_dir(app).join("secrets.env")
    }

    fn file(&self, app: &str, text: &str) {
        fs::write(self.env_file(app), text).unwrap();
    }

    fn dangling(&self, app: &str) {
        std::os::unix::fs::symlink("/nonexistent/dir/file", self.env_file(app)).unwrap();
    }

    fn state(&self, edit: impl FnOnce(&mut Value)) {
        let mut state = base_state();
        edit(&mut state);
        self.put(self.paths().state_file(), &state.to_string());
    }

    fn retire_all(&self) {
        self.state(|v| {
            for app in ["alpha", "zulu"] {
                v["apps"][app]["retired"] = json!(true);
            }
        });
    }

    // Alpha's item id has 429 in it and every read fails naming that id, as 1Password does.
    fn item_id_with_429(&self) {
        self.state(|v| v["apps"]["alpha"]["secrets_item"] = json!("app-alpha429"));
        let err = "[ERROR] \"app-alpha429\" isn't an item in vault \"srv-orchard\"";
        self.answer("get", "", err, 1);
    }

    // Fields the env writer keeps none of: one with no value and a one-time password.
    fn item_with_nothing_to_write(&self) {
        let item = json!({"fields": [
            {"label": "EMPTY", "type": "STRING"},
            {"label": "TOTP", "type": "OTP", "value": "otpauth://x"}]});
        self.answer("get", &item.to_string(), "", 0);
    }

    fn run(&self, args: &[&str]) -> Outcome {
        let args: Vec<String> = args.iter().map(|a| a.to_string()).collect();
        let path = self.dir.join("bin");
        let runner = Runner::server_with(move |name| (name == "PATH").then(|| path.clone().into()));
        let mut out = Vec::new();
        let code = match run_at(&args, &self.paths(), &runner, &mut out, NOW) {
            Ok(code) => code,
            Err(e) => {
                out.extend_from_slice(e.message.as_bytes());
                e.code
            }
        };
        Outcome {
            code,
            out: String::from_utf8(out).unwrap(),
        }
    }

    fn recorded(&self, file: &str) -> Vec<String> {
        let text = fs::read_to_string(self.dir.join("bin").join(file)).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }

    // The arguments of every call `op` received.
    fn calls(&self) -> Vec<String> {
        self.recorded("op.args")
    }

    fn reads(&self) -> usize {
        let calls = self.calls();
        calls.iter().filter(|c| c.starts_with("item get ")).count()
    }

    fn asks(&self) -> usize {
        let calls = self.calls();
        calls
            .iter()
            .filter(|c| c.starts_with("service-account "))
            .count()
    }

    // Every file under the root that holds `needle`.
    fn files_with(&self, needle: &str) -> Vec<PathBuf> {
        fn walk(dir: &Path, needle: &str, found: &mut Vec<PathBuf>) {
            for entry in fs::read_dir(dir).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    walk(&path, needle, found);
                } else if fs::read_to_string(&path).is_ok_and(|text| text.contains(needle)) {
                    found.push(path);
                }
            }
        }
        let mut found = Vec::new();
        walk(&self.dir.join("root"), needle, &mut found);
        found
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.dir);
    }
}

#[test]
#[rustfmt::skip]
fn the_guard_reads_waits_or_fails_as_each_situation_requires() {
    type Row = (&'static str, fn(&Server), &'static [&'static str], i32, usize, usize);
    // name, setup, arguments, exit code, item reads, ratelimit asks
    let rows: &[Row] = &[
        ("an app without a file is read after one ask", |_| {}, &["run"], 0, 2, 1),
        ("an app with a file is not read again", |s| s.file("alpha", "old\n"), &["run"], 0, 1, 1),
        ("every app having a file asks nothing", |s| { s.file("alpha", "old\n"); s.file("zulu", "old\n") }, &["run"], 0, 0, 0),
        ("100 requests left allows one read and the next waits", |s| s.left(100), &["run"], 75, 1, 1),
        ("101 requests left allows both reads", |s| s.left(101), &["run"], 0, 2, 1),
        ("99 requests left reads nothing", |s| s.left(99), &["run"], 75, 0, 1),
        ("a failed ratelimit answer reads nothing", |s| s.answer("ratelimit", "", "[ERROR] no network", 1), &["run"], 75, 0, 1),
        ("a ratelimit answer with no account row reads nothing", |s| s.answer("ratelimit", "TYPE\n", "", 0), &["run"], 75, 0, 1),
        ("an answer 30 minutes old is kept and not asked again", |s| s.budget(1800, 500), &["run"], 0, 2, 0),
        ("an answer of 50 left, just given, reads and asks nothing", |s| s.budget(0, 50), &["run"], 75, 0, 0),
        ("an answer exactly an hour old is asked again", |s| s.budget(3600, 50), &["run"], 0, 2, 1),
        ("11 reads of an app in the day leave its 12th", |s| s.ledger(600, "alpha", 11), &["run"], 0, 2, 1),
        ("12 reads of an app in the day make it wait, the other is read", |s| s.ledger(600, "alpha", 12), &["run"], 75, 1, 1),
        ("12 reads just under a day ago still count", |s| s.ledger(86_399, "alpha", 12), &["run"], 75, 1, 1),
        ("12 reads exactly a day ago no longer count", |s| s.ledger(86_400, "alpha", 12), &["run"], 0, 2, 1),
        ("a running pause reads and asks nothing", |s| s.pause(NOW + 3000), &["run"], 75, 0, 0),
        ("a pause that ends now no longer holds", |s| s.pause(NOW), &["run"], 0, 2, 1),
        ("a 429 from a read stops the run", |s| s.answer("get", "", "[ERROR] 429 Too Many Requests", 1), &["run"], 75, 1, 1),
        ("a failed read naming an id with 429 in it is no pause", |s| s.item_id_with_429(), &["run"], 75, 2, 1),
        ("a missing secrets folder fails that app, the other is read", |s| fs::remove_dir(s.app_dir("alpha")).unwrap(), &["run"], 74, 1, 1),
        ("a file that cannot be written fails that app, the other is read", |s| s.dangling("alpha"), &["run"], 74, 2, 1),
        ("an item with nothing to write fails each app and reads on", |s| s.item_with_nothing_to_write(), &["run"], 74, 2, 1),
        ("a state with every app retired asks nothing", |s| s.retire_all(), &["run"], 0, 0, 0),
        ("no state file means no apps and op is never started", |s| fs::remove_file(s.paths().state_file()).unwrap(), &["run"], 0, 0, 0),
        ("live apps without a secrets item read nothing", |s| s.state(|v| for app in ["alpha", "zulu"] { v["apps"][app]["secrets_item"] = Value::Null }), &["run"], 0, 0, 0),
        ("a state without a vault reads nothing", |s| s.state(|v| v["vault"] = Value::Null), &["run"], 0, 0, 0),
        ("a state file that is not valid fails and reads nothing", |s| s.put(s.paths().state_file(), "{"), &["run"], 1, 0, 0),
        ("a missing token file fails and reads nothing", |s| fs::remove_file(s.paths().op_env()).unwrap(), &["run"], 1, 0, 0),
        ("a quoted token line is no token, fails and is not echoed", |s| s.put(s.paths().op_env(), &format!("OP_SERVICE_ACCOUNT_TOKEN=\"{TOKEN}\"\n")), &["run"], 1, 0, 0),
        ("refreshing an app is held to the budget", |s| s.left(99), &["refresh", "alpha"], 75, 0, 1),
        ("refreshing a retired app is a usage error", |_| {}, &["refresh", "old"], 2, 0, 0),
        ("refresh without an app is a usage error", |_| {}, &["refresh"], 2, 0, 0),
        ("no arguments is a usage error", |_| {}, &[], 2, 0, 0),
        ("an unknown command is a usage error", |_| {}, &["frobnicate"], 2, 0, 0),
    ];
    for (name, setup, args, exit, reads, asks) in rows {
        let server = Server::new();
        setup(&server);
        let got = server.run(args);
        assert_eq!((got.code, server.reads(), server.asks()), (*exit, *reads, *asks), "{name}");
        assert_eq!(server.calls().len(), reads + asks, "{name}: op was started for something else");
        assert!(!got.out.contains(SECRET) && !got.out.contains(TOKEN), "{name}: {}", got.out);
    }
}

#[test]
fn a_read_item_becomes_a_sorted_env_file_of_raw_values_in_mode_0644_and_skipped_labels_are_named() {
    let server = Server::new();
    let got = server.run(&["run"]);
    assert_eq!(got.code, 0);
    let file = server.env_file("alpha");
    assert_eq!(fs::read_to_string(&file).unwrap(), WRITTEN);
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o644);
    assert!(
        got.out
            .contains("alpha: skipped fields: TLS_KEY bad label\n"),
        "{}",
        got.out
    );
    assert!(!got.out.contains("line1"), "{}", got.out);
}

#[test]
fn refresh_rewrites_one_apps_file_in_place_and_reads_no_other_app() {
    let server = Server::new();
    server.file("alpha", "old\n");
    fs::set_permissions(server.env_file("alpha"), fs::Permissions::from_mode(0o600)).unwrap();
    let before = fs::metadata(server.env_file("alpha")).unwrap();
    let got = server.run(&["refresh", "alpha"]);
    assert_eq!((got.code, server.reads()), (0, 1));
    assert_eq!(
        fs::read_to_string(server.env_file("alpha")).unwrap(),
        WRITTEN
    );
    let after = fs::metadata(server.env_file("alpha")).unwrap();
    assert_eq!((after.ino(), after.mode() & 0o777), (before.ino(), 0o644));
    assert!(!server.env_file("zulu").exists());
}

#[test]
#[rustfmt::skip]
fn a_refresh_that_has_nothing_to_fetch_fails_saying_why_and_runs_no_op() {
    type Row = (&'static str, fn(&Server), &'static [&'static str], i32, &'static str);
    // name, setup, arguments, exit code, the words printed
    let rows: &[Row] = &[
        ("a state without a vault", |s| s.state(|v| v["vault"] = Value::Null), &["refresh", "alpha"], 1, "no vault in the state file: nothing to fetch the secrets from"),
        ("no state file", |s| fs::remove_file(s.paths().state_file()).unwrap(), &["refresh", "alpha"], 2, "no live app 'alpha' in the state file"),
        ("an app the state does not hold", |_| {}, &["refresh", "nobody"], 2, "no live app 'nobody' in the state file"),
        ("a retired app", |_| {}, &["refresh", "old"], 2, "no live app 'old' in the state file"),
        ("an app without a secrets item", |s| s.state(|v| v["apps"]["alpha"]["secrets_item"] = Value::Null), &["refresh", "alpha"], 1, "app alpha has no secrets item"),
    ];
    for (name, setup, args, exit, words) in rows {
        let server = Server::new();
        setup(&server);
        let got = server.run(args);
        assert_eq!((got.code, got.out.as_str()), (*exit, *words), "{name}");
        assert_eq!(server.calls().len(), 0, "{name}: op was started");
    }
}

#[test]
fn op_gets_the_token_in_its_environment_only_and_never_in_its_arguments() {
    let server = Server::new();
    let got = server.run(&["run"]);
    assert_eq!(
        server.calls(),
        [
            "service-account ratelimit",
            "item get --vault srv-orchard --format json -- app-alpha",
            "item get --vault srv-orchard --format json -- app-zulu",
        ]
    );
    assert_eq!(server.recorded("op.token"), [TOKEN; 3]);
    assert!(!got.out.contains(TOKEN), "{}", got.out);
    assert_eq!(server.files_with(TOKEN), [server.paths().op_env()]);
}

#[test]
#[rustfmt::skip]
fn a_429_pauses_everything_until_the_reset_its_text_names_or_for_an_hour() {
    // which call said it, what it said, seconds paused
    let rows = [
        ("get", "429 Too Many Requests: retry in 23 hours and 59 minutes", 86_340),
        ("get", "429 Too Many Requests: retry in 1 hour and 30 minutes", 5_400),
        ("get", "429 Too Many Requests: retry in 2 hours", 7_200),
        ("get", "429 Too Many Requests: retry in 45 minutes", 2_700),
        ("get", "429 Too Many Requests", 3_600),
        ("ratelimit", "429 Too Many Requests: retry in 3 hours", 10_800),
    ];
    for (call, text, seconds) in rows {
        let server = Server::new();
        server.answer(call, "", text, 1);
        let got = server.run(&["run"]);
        let until = fs::read_to_string(server.guard_file("pause")).unwrap();
        assert_eq!((got.code, until.trim()), (75, (NOW + seconds).to_string().as_str()), "{call}: {text}");
    }
}

#[test]
fn a_failed_ratelimit_answer_is_not_kept_so_the_next_run_asks_again_and_reads() {
    let server = Server::new();
    server.answer("ratelimit", "", "[ERROR] no network", 1);
    let got = server.run(&["run"]);
    assert_eq!(got.code, 75);
    assert!(got.out.contains("1Password did not answer"), "{}", got.out);
    assert!(!got.out.contains("requests left"), "{}", got.out);
    server.left(1000);
    assert_eq!(server.run(&["run"]).code, 0);
    assert_eq!((server.asks(), server.reads()), (2, 2));
}

#[test]
fn a_failed_read_still_counts_toward_the_apps_twelve_a_day() {
    let server = Server::new();
    server.ledger(600, "alpha", 11);
    server.answer("get", "", "[ERROR] 500 server error", 1);
    server.run(&["refresh", "alpha"]);
    let got = server.run(&["refresh", "alpha"]);
    assert_eq!((got.code, server.reads()), (75, 1));
    assert!(
        got.out
            .contains("alpha: already read 12 times in the last day"),
        "{}",
        got.out
    );
}

#[test]
fn an_item_with_nothing_to_write_writes_no_file_and_still_counts_as_a_read() {
    let server = Server::new();
    server.item_with_nothing_to_write();
    let got = server.run(&["run"]);
    let want = "drydock-secrets: alpha: the item has no field that can be written\n\
                drydock-secrets: zulu: the item has no field that can be written\n";
    assert_eq!(got.out, want);
    assert!(!server.env_file("alpha").exists() && !server.env_file("zulu").exists());
    let ledger = fs::read_to_string(server.guard_file("ledger")).unwrap();
    assert_eq!(ledger, format!("{NOW} alpha\n{NOW} zulu\n"));
}

#[test]
fn check_prints_how_many_requests_are_left_and_writes_the_marker() {
    let server = Server::new();
    server.left(777);
    let got = server.run(&["check"]);
    let want = "1Password answered: 777 requests left today\n";
    assert_eq!((got.code, got.out.as_str()), (0, want));
    let marker = fs::metadata(server.paths().op_checked()).unwrap();
    assert_eq!(marker.mode() & 0o777, 0o600);
    assert_eq!(server.calls(), ["service-account ratelimit"]);
}

#[test]
#[rustfmt::skip]
fn a_check_that_cannot_prove_the_token_exits_without_a_marker_and_without_the_token_anywhere() {
    type Row = (&'static str, fn(&Server), i32, &'static str);
    // name, setup, exit code, the line printed
    let rows: &[Row] = &[
        ("op rejects the token", |s| s.answer("ratelimit", "", &format!("[ERROR] invalid token {TOKEN}"), 1), 1, NOT_ANSWERED),
        ("op cannot reach 1Password", |s| s.answer("ratelimit", "", "[ERROR] no network", 1), 1, NOT_ANSWERED),
        ("1Password limits requests", |s| s.answer("ratelimit", "", "[ERROR] 429 Too Many Requests", 1), 75, THROTTLED),
        ("a pause is running", |s| s.pause(NOW + 60), 75, THROTTLED),
        ("the table has no account row", |s| s.answer("ratelimit", "TYPE\n", "", 0), 1, NO_ROW),
    ];
    for (name, setup, exit, line) in rows {
        let server = Server::new();
        setup(&server);
        let got = server.run(&["check"]);
        assert_eq!((got.code, got.out.as_str()), (*exit, *line), "{name}");
        assert!(!server.paths().op_checked().exists(), "{name}: a marker was written");
        assert!(!server.calls().concat().contains(TOKEN), "{name}: the token was in an argument");
        assert_eq!(server.files_with(TOKEN), [server.paths().op_env()], "{name}");
    }
}
