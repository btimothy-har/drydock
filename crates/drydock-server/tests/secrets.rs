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
// Every app's token starts so and ends in the app's name.
const TOKEN: &str = "ops_fake-token.value=";
const SECRET: &str = "hunter2-s3cr3t-value";
const STATE: &str = include_str!("../../drydock-core/tests/fixtures/state.json");

// What the stand-in answer becomes: sorted, raw, one `KEY=value` per line.
const WRITTEN: &str =
    "API_URL=https://api.example.test\nDB_PASSWORD=hunter2-s3cr3t-value\nEMPTY=\nlower_case=x y\n";

// The fixture's apps, each with an Environment `env<app>`.
fn base_state() -> Value {
    let mut state: Value = serde_json::from_str(STATE).unwrap();
    for app in ["alpha", "old", "zulu"] {
        state["apps"][app]["environment"] = json!(format!("env{app}"));
    }
    state
}

// Records each call's arguments and the token it was given, then answers from the files
// `<ratelimit|list>.out`, `.err` and `.rc` beside it; the token in the file `refused` is refused
// whatever is asked. Shell built-ins only: a server child's
// PATH is this folder alone.
const OP: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$*" >>"$d/op.args"
printf '%s\n' "${OP_SERVICE_ACCOUNT_TOKEN-unset}" >>"$d/op.token"
case "$1" in service-account) k=ratelimit ;; *) k=list ;; esac
if [ -f "$d/refused" ]; then
  read -r refused <"$d/refused"
  if [ "$refused" = "$OP_SERVICE_ACCOUNT_TOKEN" ]; then echo "[ERROR] unauthorized" >&2; exit 1; fi
fi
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

fn answer_of_op() -> String {
    json!([
        {"name": "DB_PASSWORD", "value": SECRET, "concealed": true},
        {"name": "API_URL", "value": "https://api.example.test", "concealed": false},
        {"name": "TLS_KEY", "value": "line1\nline2", "concealed": true},
        {"name": "bad label", "value": "x1", "concealed": false},
        {"name": "lower_case", "value": "x y", "concealed": false},
        {"name": "EMPTY", "value": "", "concealed": true},
        {"name": "TWICE", "value": "first", "concealed": true},
        {"name": "TWICE", "value": "second", "concealed": true}])
    .to_string()
}

impl Server {
    // Alpha and zulu are live, old is retired; 1000 requests are left and every Environment is `answer_of_op()`.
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
        for app in ["alpha", "old", "zulu"] {
            server.put(server.token_file(app), &format!("{TOKEN}{app}\n"));
            fs::create_dir_all(server.app_dir(app)).unwrap();
        }
        server.left(1000);
        server.answer("list", &answer_of_op(), "", 0);
        server
    }

    fn paths(&self) -> Paths {
        Paths::new(self.dir.join("root"))
    }

    fn put(&self, path: PathBuf, text: &str) {
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    // `kind` is `ratelimit` or `list`.
    fn answer(&self, kind: &str, out: &str, err: &str, rc: u8) {
        for (ext, text) in [("out", out), ("err", err), ("rc", &rc.to_string())] {
            fs::write(self.dir.join("bin").join(format!("{kind}.{ext}")), text).unwrap();
        }
    }

    fn left(&self, n: u64) {
        self.answer("ratelimit", &ratelimit_table(n), "", 0);
    }

    fn guard_file(&self, name: &str) -> PathBuf {
        self.paths().secrets_guard_dir().join(name)
    }

    fn token_file(&self, app: &str) -> PathBuf {
        let app = app.to_owned().try_into().unwrap();
        self.paths().app_token(&app)
    }

    fn refuse(&self, app: &str) {
        fs::write(self.dir.join("bin/refused"), format!("{TOKEN}{app}\n")).unwrap();
    }

    fn budget(&self, age: u64, left: u64) {
        let text = format!("{} {left}\n", NOW - age);
        self.put(self.guard_file("budget"), &text);
    }

    fn pause(&self, until: u64) {
        self.put(self.guard_file("pause"), &format!("{until}\n"));
    }

    fn tries(&self, age: u64, app: &str, times: usize) {
        let text = format!("{}\n", NOW - age).repeat(times);
        self.put(self.guard_file(&format!("tries-{app}")), &text);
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

    // Alpha's Environment has 429 in its id and every read fails naming that id.
    fn environment_with_429(&self) {
        self.state(|v| v["apps"]["alpha"]["environment"] = json!("env429"));
        let err = "[ERROR] \"env429\" isn't an Environment";
        self.answer("list", "", err, 1);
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
        calls
            .iter()
            .filter(|c| c.starts_with("environment secret list "))
            .count()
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
    // name, setup, arguments, exit code, Environment reads, ratelimit asks
    let rows: &[Row] = &[
        ("an app without a file is read after one ask", |_| {}, &["run"], 0, 2, 1),
        ("an app with a file is not read again", |s| s.file("alpha", "old\n"), &["run"], 0, 1, 1),
        ("every app having a file asks nothing", |s| { s.file("alpha", "old\n"); s.file("zulu", "old\n") }, &["run"], 0, 0, 0),
        ("103 requests left allows one read of 4 and the next waits", |s| s.left(103), &["run"], 75, 1, 1),
        ("104 requests left allows both reads", |s| s.left(104), &["run"], 0, 2, 1),
        ("99 requests left reads nothing", |s| s.left(99), &["run"], 75, 0, 1),
        ("a failed ratelimit answer is asked by each app and reads anyway", |s| s.answer("ratelimit", "", "[ERROR] not allowed", 1), &["run"], 0, 2, 2),
        ("a ratelimit answer with no account row reads anyway", |s| s.answer("ratelimit", "TYPE\n", "", 0), &["run"], 0, 2, 2),
        ("a ratelimit row whose numbers do not add up reads anyway", |s| s.answer("ratelimit", "account read_write 1000 50 3 N/A\n", "", 0), &["run"], 0, 2, 2),
        ("an answer 30 minutes old is kept and not asked again", |s| s.budget(1800, 500), &["run"], 0, 2, 0),
        ("an answer of 50 left, just given, reads and asks nothing", |s| s.budget(0, 50), &["run"], 75, 0, 0),
        ("an answer exactly an hour old is asked again", |s| s.budget(3600, 50), &["run"], 0, 2, 1),
        ("11 tries of an app in the day leave its 12th", |s| s.tries(600, "alpha", 11), &["run"], 0, 2, 1),
        ("12 tries of an app in the day make it wait, the other is read", |s| s.tries(600, "alpha", 12), &["run"], 75, 1, 1),
        ("12 tries just under a day ago still count", |s| s.tries(86_399, "alpha", 12), &["run"], 75, 1, 1),
        ("12 tries exactly a day ago no longer count", |s| s.tries(86_400, "alpha", 12), &["run"], 0, 2, 1),
        ("a running pause reads and asks nothing", |s| s.pause(NOW + 3000), &["run"], 75, 0, 0),
        ("a pause that ends now no longer holds", |s| s.pause(NOW), &["run"], 0, 2, 1),
        ("a 429 from a read stops the run", |s| s.answer("list", "", "[ERROR] 429 Too Many Requests", 1), &["run"], 75, 1, 1),
        ("a failed read naming an id with 429 in it is no pause", |s| s.environment_with_429(), &["run"], 75, 2, 1),
        ("a missing secrets folder fails that app, the other is read", |s| fs::remove_dir(s.app_dir("alpha")).unwrap(), &["run"], 74, 1, 1),
        ("a file that cannot be written fails that app, the other is read", |s| s.dangling("alpha"), &["run"], 74, 2, 1),
        ("a missing token fails that app, the other is read", |s| fs::remove_file(s.token_file("alpha")).unwrap(), &["run"], 74, 1, 1),
        ("a token file with a quote in it fails that app and is not echoed", |s| s.put(s.token_file("alpha"), &format!("\"{TOKEN}\"\n")), &["run"], 74, 1, 1),
        ("two apps with one token are both read", |s| s.put(s.token_file("alpha"), &format!("{TOKEN}zulu\n")), &["run"], 0, 2, 1),
        ("a state with every app retired asks nothing", |s| s.retire_all(), &["run"], 0, 0, 0),
        ("no state file means no apps and op is never started", |s| fs::remove_file(s.paths().state_file()).unwrap(), &["run"], 0, 0, 0),
        ("live apps without an Environment read nothing", |s| s.state(|v| for app in ["alpha", "zulu"] { v["apps"][app]["environment"] = Value::Null }), &["run"], 0, 0, 0),
        ("a state file that is not valid fails and reads nothing", |s| s.put(s.paths().state_file(), "{"), &["run"], 1, 0, 0),
        ("refreshing an app is held to the budget", |s| s.left(99), &["refresh", "alpha"], 75, 0, 1),
        ("refreshing a retired app is a usage error", |_| {}, &["refresh", "old"], 2, 0, 0),
        ("refresh without an app is a usage error", |_| {}, &["refresh"], 2, 0, 0),
        ("no arguments is a usage error", |_| {}, &[], 2, 0, 0),
        ("an unknown command is a usage error", |_| {}, &["check"], 2, 0, 0),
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
fn an_environment_becomes_a_sorted_env_file_of_raw_values_in_mode_0644_and_what_is_left_out_is_named()
 {
    let server = Server::new();
    let got = server.run(&["run"]);
    assert_eq!(got.code, 0);
    let file = server.env_file("alpha");
    assert_eq!(fs::read_to_string(&file).unwrap(), WRITTEN);
    assert_eq!(fs::metadata(&file).unwrap().mode() & 0o777, 0o644);
    assert!(
        got.out
            .contains("or a value of several lines: TLS_KEY, TWICE, bad label\n"),
        "{}",
        got.out
    );
    for value in ["line1", "second", SECRET] {
        assert!(!got.out.contains(value), "{}", got.out);
    }
}

#[test]
fn a_value_that_a_systemd_unit_would_change_is_written_raw_and_named() {
    let server = Server::new();
    let values = [
        ("BACKSLASH", r"a\b"),
        ("JSON", r#"{"a": "b c"}"#),
        ("PLAIN", "a$b#c'd="),
        ("QUOTED", "'ab"),
        ("SPACE", "ab "),
        ("TAIL", r"ab\"),
    ];
    let answer: Vec<Value> = (values.iter())
        .map(|(name, value)| json!({"name": name, "value": value, "concealed": true}))
        .collect();
    server.answer("list", &json!(answer).to_string(), "", 0);

    let got = server.run(&["refresh", "alpha"]);

    let raw: String = values.iter().map(|(n, v)| format!("{n}={v}\n")).collect();
    assert_eq!(fs::read_to_string(server.env_file("alpha")).unwrap(), raw);
    let changed = "a space at an end: BACKSLASH, QUOTED, SPACE, TAIL\n";
    let swallows = "become part of it: QUOTED, TAIL\n";
    assert!(got.out.contains(changed), "{}", got.out);
    assert!(got.out.contains(swallows), "{}", got.out);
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
        ("no state file", |s| fs::remove_file(s.paths().state_file()).unwrap(), &["refresh", "alpha"], 2, "no live app 'alpha' in the state file"),
        ("an app the state does not hold", |_| {}, &["refresh", "nobody"], 2, "no live app 'nobody' in the state file"),
        ("a retired app", |_| {}, &["refresh", "old"], 2, "no live app 'old' in the state file"),
        ("an app without an Environment", |s| s.state(|v| v["apps"]["alpha"]["environment"] = Value::Null), &["refresh", "alpha"], 1, "app alpha has no 1Password Environment"),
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
fn each_environment_is_read_with_its_apps_own_token_which_is_in_no_argument_and_no_other_file() {
    let server = Server::new();
    let got = server.run(&["run"]);
    assert_eq!(
        server.calls(),
        [
            "service-account ratelimit",
            "environment secret list envalpha --reveal --format json",
            "environment secret list envzulu --reveal --format json",
        ]
    );
    let (alpha, zulu) = (format!("{TOKEN}alpha"), format!("{TOKEN}zulu"));
    assert_eq!(server.recorded("op.token"), [alpha.as_str(), &alpha, &zulu]);
    assert!(!got.out.contains(TOKEN), "{}", got.out);
    assert_eq!(server.files_with(&alpha), [server.token_file("alpha")]);
    assert_eq!(server.files_with(&zulu), [server.token_file("zulu")]);
}

#[test]
fn a_refused_token_leaves_its_app_waiting_and_the_other_app_is_read() {
    let server = Server::new();
    server.refuse("alpha");
    let got = server.run(&["run"]);
    assert_eq!(got.code, 75);
    assert!(
        got.out
            .contains("alpha: 1Password did not give the secrets"),
        "{}",
        got.out
    );
    assert!(!server.env_file("alpha").exists());
    assert_eq!(
        fs::read_to_string(server.env_file("zulu")).unwrap(),
        WRITTEN
    );
}

#[test]
fn a_refused_token_is_tried_12_times_a_day_and_then_1password_is_asked_nothing_more() {
    let server = Server::new();
    server.file("zulu", "old\n");
    server.refuse("alpha");
    for _ in 0..14 {
        assert_eq!(server.run(&["run"]).code, 75);
    }
    assert_eq!((server.asks(), server.reads()), (12, 12));
}

#[test]
fn a_budget_known_to_be_too_low_takes_none_of_the_apps_tries() {
    let server = Server::new();
    server.budget(0, 50);
    server.run(&["run"]);
    assert!(!server.guard_file("tries-alpha").exists());
}

#[test]
fn an_environment_with_no_secrets_empties_the_apps_file() {
    let server = Server::new();
    server.file("alpha", "GONE=1\n");
    server.answer("list", "[]\n", "", 0);
    assert_eq!(server.run(&["refresh", "alpha"]).code, 0);
    assert_eq!(fs::read_to_string(server.env_file("alpha")).unwrap(), "");
}

#[test]
#[rustfmt::skip]
fn an_answer_that_is_not_understood_leaves_the_file_as_it_was_and_repeats_none_of_it() {
    let rows = [
        ("nothing", String::new()),
        ("null", "null".to_owned()),
        ("text", format!("DB_PASSWORD={SECRET}")),
        ("an object", json!({"secrets": [{"name": "A", "value": SECRET}]}).to_string()),
        ("a list of texts", json!([SECRET]).to_string()),
        ("a secret without a value", json!([{"name": "A", "value": SECRET}, {"name": "B"}]).to_string()),
        ("a value that is no text", json!([{"name": "A", "value": 1}]).to_string()),
        ("a secret without a name", json!([{"label": "A", "value": SECRET}]).to_string()),
    ];
    for (case, answer) in rows {
        let server = Server::new();
        server.file("alpha", "KEPT=1\n");
        server.answer("list", &answer, "", 0);
        let got = server.run(&["refresh", "alpha"]);
        assert_eq!(got.code, 74, "{case}");
        assert!(got.out.contains("is not one drydock understands"), "{case}: {}", got.out);
        assert!(!got.out.contains(SECRET), "{case}: {}", got.out);
        assert_eq!(fs::read_to_string(server.env_file("alpha")).unwrap(), "KEPT=1\n", "{case}");
    }
}

#[test]
#[rustfmt::skip]
fn a_429_pauses_everything_until_the_reset_its_text_names_or_for_an_hour() {
    // which call said it, what it said, seconds paused
    let rows = [
        ("list", "429 Too Many Requests: retry in 23 hours and 59 minutes", 86_340),
        ("list", "429 Too Many Requests: retry in 1 hour and 30 minutes", 5_400),
        ("list", "429 Too Many Requests: retry in 2 hours", 7_200),
        ("list", "429 Too Many Requests: retry in 45 minutes", 2_700),
        ("list", "429 Too Many Requests", 3_600),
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
