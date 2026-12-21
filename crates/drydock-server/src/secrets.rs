//! `drydock-server secrets run|check|refresh`: the guard on 1Password's budget and the readers
//! of an app's secrets. It runs as `drydock`, so it reads and writes `/home/drydock` directly.
//!
//! The guard's state sits beside the ledger: `ledger` (a line `<time> <app>` per read),
//! `budget` (`<time of the answer> <requests left>`) and `pause` (the time until which
//! nothing is read). Nothing here prints a value or the token.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use drydock_core::error::{Error, Result};
use drydock_core::paths::{APP_USER_PREFIX, EXIT_SECRETS_FAILED, EXIT_WAITING, OP_ENV, Paths};
use drydock_core::process::{Cmd, Output, Program, Runner, Secret};
use drydock_core::state::State;
use drydock_core::types::{AppName, ItemTitle, VaultName};

pub(crate) const TOKEN_LINE: &str = "OP_SERVICE_ACCOUNT_TOKEN=";
const ENV_FILE: &str = "secrets.env";

// The guard's numbers, all in one place.
const BUDGET_FLOOR: u64 = 100; // read nothing when fewer requests are left in the day
const BUDGET_CHECK_SECONDS: u64 = 3600; // ask `ratelimit` at most this often
const MAX_READS_PER_DAY: usize = 12; // per app, in a rolling day
const DAY_SECONDS: u64 = 86_400;
const DEFAULT_PAUSE_SECONDS: u64 = 3600; // a 429 that names no reset

/// `args` are what follows `secrets` on the command line.
pub fn run(args: &[String], paths: &Paths, runner: &Runner, out: &mut impl Write) -> Result<i32> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    run_at(args, paths, runner, out, now)
}

/// `run` with the current time in seconds given, so a test fixes the clock.
pub fn run_at(
    args: &[String],
    paths: &Paths,
    runner: &Runner,
    out: &mut impl Write,
    now: u64,
) -> Result<i32> {
    match args.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["run"] => read_apps(paths, runner, out, now, None),
        ["refresh", app] => read_apps(paths, runner, out, now, Some(app)),
        ["check"] => check(paths, runner, out, now),
        _ => Err(Error::usage(
            "usage: drydock-server secrets run|check|refresh <app>",
        )),
    }
}

fn no_live_app(app: &str) -> Error {
    Error::usage(format!("no live app '{app}' in the state file"))
}

fn app_dir(paths: &Paths, app: &AppName) -> PathBuf {
    paths.secrets_dir().join(format!("{APP_USER_PREFIX}{app}"))
}

fn parent(path: &Path) -> &Path {
    path.parent().expect("every drydock path has a folder")
}

/// Whether a live app has no secrets yet: the unit that fetches them has work to do. An app
/// with no secrets item, or a state with no vault, has none to fetch.
pub fn missing(paths: &Paths) -> Result<bool> {
    let Some(state) = State::load(&paths.state_file())? else {
        return Ok(false);
    };
    if state.vault.is_none() {
        return Ok(false);
    }
    let mut live = state
        .apps
        .iter()
        .filter(|(_, app)| !app.retired && app.secrets_item.is_some());
    Ok(live.any(|(app, _)| !app_dir(paths, app).join(ENV_FILE).exists()))
}

/// Reads and writes the secrets of the live apps: those with no file yet, or only `only`.
fn read_apps(
    paths: &Paths,
    runner: &Runner,
    out: &mut impl Write,
    now: u64,
    only: Option<&str>,
) -> Result<i32> {
    let Some(state) = State::load(&paths.state_file())? else {
        return only.map_or(Ok(0), |app| Err(no_live_app(app)));
    };
    let Some(vault) = &state.vault else {
        return only.map_or(Ok(0), |_| {
            Err(Error::failure(
                "no vault in the state file: nothing to fetch the secrets from",
            ))
        });
    };
    let live = state.apps.iter().filter(|(_, app)| !app.retired);
    let todo: Vec<_> = match only {
        None => live
            .filter(|(app, _)| !app_dir(paths, app).join(ENV_FILE).exists())
            .collect(),
        Some(only) => live.filter(|(app, _)| app.as_str() == only).collect(),
    };
    if todo.is_empty() {
        return only.map_or(Ok(0), |app| Err(no_live_app(app)));
    }
    let todo: Vec<_> = todo
        .into_iter()
        .filter_map(|(app, entry)| entry.secrets_item.as_ref().map(|item| (app, item)))
        .collect();
    if todo.is_empty() {
        return only.map_or(Ok(0), |app| {
            Err(Error::failure(format!("app {app} has no secrets item")))
        });
    }
    let mut guard = Guard::new(paths, runner, out, now)?;
    let (mut waiting, mut failed) = (false, false);
    for (app, item) in todo {
        let dir = app_dir(paths, app);
        match guard.fetch(vault, app, item, &dir)? {
            Fetch::Written => {}
            Fetch::Fault => failed = true,
            Fetch::Waits => waiting = true,
            Fetch::Stop => {
                waiting = true;
                break;
            }
        }
    }
    Ok(if waiting {
        EXIT_WAITING
    } else if failed {
        EXIT_SECRETS_FAILED
    } else {
        0
    })
}

/// The proof that 1Password accepts the token: asks `ratelimit`, prints what is left and
/// writes the marker `op_checked`, on success only.
fn check(paths: &Paths, runner: &Runner, out: &mut impl Write, now: u64) -> Result<i32> {
    let mut guard = Guard::new(paths, runner, out, now)?;
    let answer = if guard.paused() {
        Answer::Throttled
    } else {
        guard.ask()?
    };
    match answer {
        Answer::Left(Some(left)) => {
            let marker = paths.op_checked();
            fs::create_dir_all(parent(&marker))
                .and_then(|()| write_marker(&marker))
                .map_err(|_| Error::failure(format!("cannot write {}", marker.display())))?;
            guard.say(format_args!(
                "1Password answered: {left} requests left today"
            ));
            Ok(0)
        }
        Answer::Left(None) => {
            guard.say("1Password answered, but its rate-limit table has no readable account row");
            Ok(1)
        }
        Answer::Throttled => {
            guard.say("1Password is limiting requests; try again later");
            Ok(EXIT_WAITING)
        }
        Answer::Failed => {
            guard.say(format_args!(
                "1Password did not answer: it refused the token, the network is down or op failed; if it refused the token, replace it: run sudo rm {OP_ENV} on the server, then apply again"
            ));
            Ok(1)
        }
    }
}

enum Fetch {
    Written,
    /// A fault that retrying cannot cure.
    Fault,
    /// This app waits; the others may go on.
    Waits,
    /// Nothing may be read now.
    Stop,
}

/// What `op service-account ratelimit` came to.
enum Answer {
    /// The requests left today, when the table could be read.
    Left(Option<u64>),
    /// 1Password said 429; the guard is paused.
    Throttled,
    /// Any other failure: the token, the network, the program.
    Failed,
}

impl Answer {
    /// An answer that failed, or cannot be read, counts as no requests left.
    fn remaining(&self) -> u64 {
        match self {
            Answer::Left(Some(left)) => *left,
            _ => 0,
        }
    }
}

/// What the account had left when `ratelimit` was last answered, and when.
struct Budget {
    checked: u64,
    remaining: u64,
    /// False when `ratelimit` failed: `remaining` is then 0 for want of an answer.
    answered: bool,
}

struct Guard<'a, W: Write> {
    runner: &'a Runner,
    token: Secret,
    now: u64,
    out: &'a mut W,
    ledger_file: PathBuf,
    budget_file: PathBuf,
    pause_file: PathBuf,
}

impl<'a, W: Write> Guard<'a, W> {
    fn new(paths: &Paths, runner: &'a Runner, out: &'a mut W, now: u64) -> Result<Self> {
        let ledger = paths.ledger();
        let dir = parent(&ledger);
        fs::create_dir_all(dir)
            .map_err(|_| Error::failure(format!("cannot create {}", dir.display())))?;
        Ok(Guard {
            runner,
            token: read_token(paths)?,
            now,
            out,
            budget_file: ledger.with_file_name("budget"),
            pause_file: ledger.with_file_name("pause"),
            ledger_file: ledger,
        })
    }

    // A closed output must not change what the guard decides or leave a file half done.
    fn say(&mut self, line: impl Display) {
        let _ = writeln!(self.out, "{line}");
    }

    fn log(&mut self, text: impl Display) {
        self.say(format_args!("drydock-secrets: {text}"));
    }

    fn op(&self, args: &[&str]) -> Result<Output> {
        let cmd = Cmd::new(Program::Op).args(args).op_token(&self.token)?;
        self.runner.run(cmd)
    }

    fn paused(&self) -> bool {
        let [until] = read_numbers(&self.pause_file);
        self.now < until
    }

    /// The reads of the last day as `(time, app)`.
    fn recent_reads(&self) -> Vec<(u64, String)> {
        let since = self.now.saturating_sub(DAY_SECONDS);
        let text = fs::read_to_string(&self.ledger_file).unwrap_or_default();
        text.lines()
            .filter_map(|line| {
                let (time, app) = line.split_once(' ')?;
                Some((time.parse().ok()?, app.to_owned()))
            })
            .filter(|(time, _)| *time > since)
            .collect()
    }

    fn pause_for(&self, text: &str) -> Result<()> {
        let until = self.now.saturating_add(retry_seconds(text));
        replace_file(&self.pause_file, &format!("{until}\n"))
    }

    fn save_budget(&self, checked: u64, remaining: u64) -> Result<()> {
        replace_file(&self.budget_file, &format!("{checked} {remaining}\n"))
    }

    /// Asks `ratelimit` and keeps an answer that was read, or a 429. A question that
    /// failed for lack of network saved no request, so it is not kept and the next try asks
    /// again.
    fn ask(&mut self) -> Result<Answer> {
        let got = self.op(&["service-account", "ratelimit"])?;
        let answer = if got.status == 0 {
            Answer::Left(account_remaining(&String::from_utf8_lossy(&got.stdout)))
        } else {
            let text = format!(
                "{}{}",
                String::from_utf8_lossy(&got.stdout),
                String::from_utf8_lossy(&got.stderr)
            );
            if !is_429(&text) {
                return Ok(Answer::Failed);
            }
            self.pause_for(&text)?;
            Answer::Throttled
        };
        self.save_budget(self.now, answer.remaining())?;
        Ok(answer)
    }

    /// The budget from its file while the answer is under an hour old, else from `ratelimit`.
    /// An answer that failed, or cannot be read, counts as no budget.
    fn budget(&mut self) -> Result<Budget> {
        let [checked, remaining] = read_numbers(&self.budget_file);
        if self.now.saturating_sub(checked) < BUDGET_CHECK_SECONDS {
            return Ok(Budget {
                checked,
                remaining,
                answered: true,
            });
        }
        let answer = self.ask()?;
        Ok(Budget {
            checked: self.now,
            remaining: answer.remaining(),
            answered: !matches!(answer, Answer::Failed),
        })
    }

    /// The budget to read against, or `None` (and the reason logged) when nothing may be read.
    fn may_read(&mut self) -> Result<Option<Budget>> {
        if self.paused() {
            self.log("paused until the account's reset");
            return Ok(None);
        }
        let budget = self.budget()?;
        if !budget.answered {
            self.log("1Password did not answer; reading nothing");
            return Ok(None);
        }
        if budget.remaining < BUDGET_FLOOR {
            self.log(format_args!(
                "fewer than {BUDGET_FLOOR} requests left today; reading nothing"
            ));
            return Ok(None);
        }
        Ok(Some(budget))
    }

    fn fetch(
        &mut self,
        vault: &VaultName,
        app: &AppName,
        item: &ItemTitle,
        dir: &Path,
    ) -> Result<Fetch> {
        if !dir.is_dir() {
            self.log(format_args!("{app}: its secrets folder does not exist yet"));
            return Ok(Fetch::Fault);
        }
        let reads = self.recent_reads();
        if reads.iter().filter(|(_, a)| a == app.as_str()).count() >= MAX_READS_PER_DAY {
            self.log(format_args!(
                "{app}: already read {MAX_READS_PER_DAY} times in the last day"
            ));
            return Ok(Fetch::Waits);
        }
        let Some(budget) = self.may_read()? else {
            return Ok(Fetch::Stop);
        };

        // Recorded before the read: a failed read may still have cost a request.
        let mut ledger: String = reads.iter().map(|(t, a)| format!("{t} {a}\n")).collect();
        ledger.push_str(&format!("{} {app}\n", self.now));
        replace_file(&self.ledger_file, &ledger)?;
        self.save_budget(budget.checked, budget.remaining.saturating_sub(1))?;

        let got = self.op(&[
            "item",
            "get",
            "--vault",
            vault.as_str(),
            "--format",
            "json",
            "--",
            item.as_str(),
        ])?;
        if got.status != 0 {
            // Only its error text, which holds names and ids and never a value, is looked at.
            let text = String::from_utf8_lossy(&got.stderr);
            if is_429(&text) {
                self.pause_for(&text)?;
                self.log(format_args!("{app}: 429 from 1Password; paused"));
                return Ok(Fetch::Stop);
            }
            self.log(format_args!(
                "{app}: op item get failed (exit {})",
                got.status
            ));
            return Ok(Fetch::Waits);
        }
        let (text, skipped) = env_file_text(&got.stdout);
        if text.is_empty() {
            self.log(format_args!(
                "{app}: the item has no field that can be written"
            ));
            return Ok(Fetch::Fault);
        }
        if !skipped.is_empty() {
            self.log(format_args!("{app}: skipped fields: {skipped}"));
        }
        if write_in_place(&dir.join(ENV_FILE), &text).is_err() {
            self.log(format_args!("{app}: cannot write its file"));
            return Ok(Fetch::Fault);
        }
        self.log(format_args!("{app}: written"));
        Ok(Fetch::Written)
    }
}

/// The token, from the one `OP_SERVICE_ACCOUNT_TOKEN=` line of `op.env`.
fn read_token(paths: &Paths) -> Result<Secret> {
    let file = paths.op_env();
    let text = fs::read_to_string(&file)
        .map_err(|_| Error::failure(format!("cannot read {}", file.display())))?;
    let value = text
        .lines()
        .find_map(|line| line.strip_prefix(TOKEN_LINE))
        .ok_or_else(|| Error::failure(format!("{} has no {TOKEN_LINE} line", file.display())))?;
    Secret::token(value.to_owned()).map_err(|e| Error::failure(format!("{}: {e}", file.display())))
}

/// The first `N` numbers of a guard file; a missing or unreadable one counts as zeros.
fn read_numbers<const N: usize>(path: &Path) -> [u64; N] {
    let text = fs::read_to_string(path).unwrap_or_default();
    let mut words = text.split_whitespace().map(|w| w.parse().unwrap_or(0));
    std::array::from_fn(|_| words.next().unwrap_or(0))
}

// Written beside the file and moved over it, so a reader never sees half of it.
fn replace_file(path: &Path, text: &str) -> Result<()> {
    let mut tmp = path.as_os_str().to_owned();
    tmp.push(".new");
    fs::write(&tmp, text)
        .and_then(|()| fs::rename(&tmp, path))
        .map_err(|_| Error::failure(format!("cannot write {}", path.display())))
}

// ASSUMPTION, from documentation only (a real account must confirm): the table of
// `op service-account ratelimit` has the columns TYPE ACTION LIMIT USED REMAINING RESET and
// the row "account read_write" is the account-wide daily figure.
fn account_remaining(table: &str) -> Option<u64> {
    table
        .lines()
        .find_map(|line| {
            let mut columns = line.split_whitespace();
            (columns.next() == Some("account") && columns.next() == Some("read_write"))
                .then(|| columns.nth(2)?.parse().ok())
        })
        .flatten()
}

// 1Password's 429 answer: "Too Many Requests", or the status as a word of its own (an item
// id that merely contains the digits is not one).
fn is_429(text: &str) -> bool {
    let text = text.to_ascii_lowercase();
    text.contains("too many requests")
        || text.match_indices("429").any(|(at, _)| {
            let before = text[..at].chars().next_back();
            let after = text[at + 3..].chars().next();
            !before.is_some_and(char::is_alphanumeric) && !after.is_some_and(char::is_alphanumeric)
        })
}

// The seconds named by "retry in 23 hours and 59 minutes", the documented 429 text; an hour
// when it names none.
fn retry_seconds(text: &str) -> u64 {
    let hours = number_before(text, " hour");
    let minutes = number_before(text, " minute");
    if hours.is_none() && minutes.is_none() {
        return DEFAULT_PAUSE_SECONDS;
    }
    let seconds = |count: Option<u64>, unit: u64| count.unwrap_or(0).saturating_mul(unit);
    seconds(hours, 3600).saturating_add(seconds(minutes, 60))
}

/// The first number written right before `unit`, as `23` in "23 hours".
fn number_before(text: &str, unit: &str) -> Option<u64> {
    text.match_indices(unit).find_map(|(at, _)| {
        let head = &text[..at];
        let digits = head.len() - head.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        head[head.len() - digits..].parse().ok()
    })
}

fn is_name(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_alphabetic() || c == '_')
        && chars.all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The env file of an item (`KEY=value` lines sorted by key, a field's label verbatim, its
/// value raw) and the labels of the fields skipped for a label that is not a variable name
/// or a value that spans lines, space separated. A field with no value, a one-time password,
/// the notes field and a later field with a label already taken are dropped silently.
fn env_file_text(item: &[u8]) -> (String, String) {
    let item: Value = serde_json::from_slice(item).unwrap_or_default();
    let mut keys = BTreeMap::new();
    let mut skipped = Vec::new();
    for field in item["fields"].as_array().into_iter().flatten() {
        let text = |key: &str| field[key].as_str().unwrap_or("");
        let value = text("value");
        if value.is_empty() || text("type") == "OTP" || text("purpose") == "NOTES" {
            continue;
        }
        let label = text("label");
        if is_name(label) && !value.contains(['\r', '\n']) {
            keys.entry(label).or_insert(value);
        } else {
            skipped.push(field["label"].as_str().unwrap_or("(no label)"));
        }
    }
    let text = keys.iter().map(|(k, v)| format!("{k}={v}\n")).collect();
    (text, skipped.join(" "))
}

// In place, so a bind-mounted file keeps its inode.
fn write_in_place(path: &Path, text: &str) -> std::io::Result<()> {
    let mut file = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o644)
        .open(path)?;
    file.set_permissions(fs::Permissions::from_mode(0o644))?;
    file.write_all(text.as_bytes())
}

fn write_marker(path: &Path) -> std::io::Result<()> {
    OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(path)
        .map(drop)
}
