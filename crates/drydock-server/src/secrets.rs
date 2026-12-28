//! `drydock-server secrets run|refresh`: reads each app's secrets from its 1Password Environment,
//! with the app's own token, into the app's file. It runs as `drydock`, so it reads and writes
//! `/home/drydock` directly.
//!
//! What it remembers sits in one folder: `tries-<app>` (the time of each try of the last day),
//! `budget` (`<time of the answer> <requests left>`) and `pause` (the time until which nothing is
//! read). The last two are shared by all apps, as 1Password's daily limit is. Nothing here prints
//! a value or a token.

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;

use drydock_core::error::{Error, Result};
use drydock_core::paths::{APP_USER_PREFIX, EXIT_SECRETS_FAILED, EXIT_WAITING, Paths};
use drydock_core::process::{Cmd, Output, Program, Runner, Secret};
use drydock_core::state::State;
use drydock_core::types::{AppName, EnvironmentId};

const ENV_FILE: &str = "secrets.env";

// The guard's numbers, all in one place.
const BUDGET_FLOOR: u64 = 100; // read nothing when fewer requests are left in the day
// ASSUMPTION: nothing says what reading an Environment costs, so this is a guess on the safe side.
const READ_REQUESTS: u64 = 4; // what one read takes off the requests left
const BUDGET_CHECK_SECONDS: u64 = 3600; // ask `ratelimit` at most this often
const MAX_TRIES_PER_DAY: usize = 12; // per app, in a rolling day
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
        _ => Err(Error::usage(
            "usage: drydock-server secrets run|refresh <app>",
        )),
    }
}

fn no_live_app(app: &str) -> Error {
    Error::usage(format!("no live app '{app}' in the state file"))
}

fn app_dir(paths: &Paths, app: &AppName) -> PathBuf {
    paths.secrets_dir().join(format!("{APP_USER_PREFIX}{app}"))
}

/// The live apps that have an Environment and no secrets file yet.
pub fn missing(paths: &Paths) -> Result<Vec<AppName>> {
    let Some(state) = State::load(&paths.state_file())? else {
        return Ok(Vec::new());
    };
    let live = state
        .apps
        .into_iter()
        .filter(|(_, app)| !app.retired && app.environment.is_some())
        .map(|(app, _)| app);
    Ok(live
        .filter(|app| !app_dir(paths, app).join(ENV_FILE).exists())
        .collect())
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
        .filter_map(|(app, entry)| entry.environment.as_ref().map(|id| (app, id)))
        .collect();
    if todo.is_empty() {
        return only.map_or(Ok(0), |app| {
            Err(Error::failure(format!(
                "app {app} has no 1Password Environment"
            )))
        });
    }
    let mut guard = Guard::new(paths, runner, out, now)?;
    let (mut waiting, mut failed) = (false, false);
    for (app, environment) in todo {
        match guard.fetch(app, environment)? {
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
    /// The requests left today.
    Left(u64),
    /// 1Password said 429; the guard is paused.
    Throttled,
    /// It failed in another way, or its table is not the expected one.
    Unknown,
}

struct Guard<'a, W: Write> {
    paths: &'a Paths,
    runner: &'a Runner,
    now: u64,
    out: &'a mut W,
    budget_file: PathBuf,
    pause_file: PathBuf,
}

impl<'a, W: Write> Guard<'a, W> {
    fn new(paths: &'a Paths, runner: &'a Runner, out: &'a mut W, now: u64) -> Result<Self> {
        let dir = paths.secrets_guard_dir();
        fs::create_dir_all(&dir)
            .map_err(|_| Error::failure(format!("cannot create {}", dir.display())))?;
        Ok(Guard {
            paths,
            runner,
            now,
            out,
            budget_file: dir.join("budget"),
            pause_file: dir.join("pause"),
        })
    }

    // A closed output must not change what the guard decides or leave a file half done.
    fn log(&mut self, text: impl Display) {
        let _ = writeln!(self.out, "drydock-secrets: {text}");
    }

    fn op(&self, token: &Secret, args: &[&str]) -> Result<Output> {
        let cmd = Cmd::new(Program::Op).args(args).op_token(token)?;
        self.runner.run(cmd)
    }

    /// The times of the app's tries in the last day.
    fn recent_tries(&self, app: &AppName) -> Vec<u64> {
        let since = self.now.saturating_sub(DAY_SECONDS);
        let text = fs::read_to_string(self.paths.secrets_tries(app)).unwrap_or_default();
        text.lines()
            .filter_map(|line| line.parse().ok())
            .filter(|time| *time > since)
            .collect()
    }

    fn pause_for(&self, text: &str) -> Result<()> {
        let until = self.now.saturating_add(retry_seconds(text));
        replace_file(&self.pause_file, &format!("{until}\n"))
    }

    /// The answer of `ratelimit` that is under an hour old: when it was given and what is left.
    fn known_budget(&self) -> Option<(u64, u64)> {
        let [checked, left] = read_numbers(&self.budget_file);
        let age = self.now.checked_sub(checked)?;
        (age < BUDGET_CHECK_SECONDS).then_some((checked, left))
    }

    fn ask(&self, token: &Secret) -> Result<Answer> {
        let got = self.op(token, &["service-account", "ratelimit"])?;
        if got.status == 0 {
            let left = account_remaining(&String::from_utf8_lossy(&got.stdout));
            return Ok(left.map_or(Answer::Unknown, Answer::Left));
        }
        let text = format!(
            "{}{}",
            String::from_utf8_lossy(&got.stdout),
            String::from_utf8_lossy(&got.stderr)
        );
        if !is_429(&text) {
            return Ok(Answer::Unknown);
        }
        self.pause_for(&text)?;
        Ok(Answer::Throttled)
    }

    /// Asks how many requests are left and keeps the answer; says whether to read on. An answer
    /// that says neither how many are left nor 429 is no reason to stop: the app's own number of
    /// tries is then the one limit, so that it always gets to its secrets.
    fn ask_budget(&mut self, app: &AppName, token: &Secret) -> Result<bool> {
        match self.ask(token)? {
            Answer::Left(left) => {
                self.save_budget(self.now, left)?;
                Ok(self.enough(left))
            }
            Answer::Throttled => {
                self.log(format_args!("{app}: 429 from 1Password; paused"));
                Ok(false)
            }
            Answer::Unknown => {
                self.log(format_args!(
                    "{app}: 1Password did not say how many requests are left; reading anyway"
                ));
                Ok(true)
            }
        }
    }

    fn save_budget(&self, checked: u64, left: u64) -> Result<()> {
        replace_file(&self.budget_file, &format!("{checked} {left}\n"))
    }

    fn enough(&mut self, left: u64) -> bool {
        if left < BUDGET_FLOOR {
            self.log(format_args!(
                "fewer than {BUDGET_FLOOR} requests left today; reading nothing"
            ));
        }
        left >= BUDGET_FLOOR
    }

    fn fetch(&mut self, app: &AppName, environment: &EnvironmentId) -> Result<Fetch> {
        let dir = app_dir(self.paths, app);
        if !dir.is_dir() {
            self.log(format_args!("{app}: its secrets folder does not exist yet"));
            return Ok(Fetch::Fault);
        }
        let token = match read_token(self.paths, app) {
            Ok(token) => token,
            Err(error) => {
                self.log(format_args!("{app}: {}", error.message));
                return Ok(Fetch::Fault);
            }
        };
        let [until] = read_numbers(&self.pause_file);
        if self.now < until {
            self.log("1Password is limiting requests; paused until it takes them again");
            return Ok(Fetch::Stop);
        }
        let known = self.known_budget();
        if known.is_some_and(|(_, left)| !self.enough(left)) {
            return Ok(Fetch::Stop);
        }
        let mut tries = self.recent_tries(app);
        if tries.len() >= MAX_TRIES_PER_DAY {
            self.log(format_args!(
                "{app}: already tried {MAX_TRIES_PER_DAY} times in the last day"
            ));
            return Ok(Fetch::Waits);
        }

        // Recorded before 1Password is asked for anything: a try that fails, or is cut off, may
        // have cost requests too.
        tries.push(self.now);
        let text: String = tries.iter().map(|time| format!("{time}\n")).collect();
        replace_file(&self.paths.secrets_tries(app), &text)?;
        if known.is_none() && !self.ask_budget(app, &token)? {
            return Ok(Fetch::Stop);
        }
        // Taken off before the read, which may be cut off.
        if let Some((checked, left)) = self.known_budget() {
            self.save_budget(checked, left.saturating_sub(READ_REQUESTS))?;
        }

        let got = self.op(
            &token,
            &[
                "environment",
                "secret",
                "list",
                environment.as_str(),
                "--reveal",
                "--format",
                "json",
            ],
        )?;
        if got.status != 0 {
            // Only its error text is looked at, and none of it is printed.
            let text = String::from_utf8_lossy(&got.stderr);
            if is_429(&text) {
                self.pause_for(&text)?;
                self.log(format_args!("{app}: 429 from 1Password; paused"));
                return Ok(Fetch::Stop);
            }
            self.log(format_args!(
                "{app}: 1Password did not give the secrets (op exit {}): the token was refused, it cannot read this Environment, or the network is down",
                got.status
            ));
            return Ok(Fetch::Waits);
        }
        let Some(EnvFile {
            text,
            left_out,
            systemd_changes,
            systemd_swallows,
        }) = env_file_text(&got.stdout)
        else {
            self.log(format_args!(
                "{app}: the answer of 1Password is not one drydock understands, so its secrets file is left as it was; the Environment may simply hold no secrets yet"
            ));
            return Ok(Fetch::Fault);
        };
        if !left_out.is_empty() {
            self.log(format_args!(
                "{app}: left out, for a name that is no variable name or occurs twice, or a value of several lines: {}",
                left_out.join(", ")
            ));
        }
        if !systemd_changes.is_empty() {
            self.log(format_args!(
                "{app}: right in its file, but systemd's EnvironmentFile= changes a value with a backslash, a quote at its start or a space at an end: {}",
                systemd_changes.join(", ")
            ));
        }
        if !systemd_swallows.is_empty() {
            self.log(format_args!(
                "{app}: worse, there the secrets after one with an open quote or a backslash at its end become part of it: {}",
                systemd_swallows.join(", ")
            ));
        }
        if write_in_place(&dir.join(ENV_FILE), &text).is_err() {
            self.log(format_args!("{app}: cannot write its file"));
            return Ok(Fetch::Fault);
        }
        self.log(format_args!("{app}: written"));
        Ok(Fetch::Written)
    }
}

/// The token of the app's service account. The error never repeats it.
fn read_token(paths: &Paths, app: &AppName) -> Result<Secret> {
    let text = fs::read_to_string(paths.app_token(app))
        .map_err(|_| Error::failure("the server has no token for its 1Password Environment"))?;
    Secret::token(text.trim_end().to_owned())
        .map_err(|_| Error::failure("the token the server holds for it is not a token"))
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
// the row "account read_write" is the account-wide daily figure. Its numbers must add up, so
// that a table of another form is unknown and not a low figure.
fn account_remaining(table: &str) -> Option<u64> {
    table.lines().find_map(|line| {
        let mut columns = line.split_whitespace();
        if columns.next() != Some("account") || columns.next() != Some("read_write") {
            return None;
        }
        let mut number = || columns.next()?.parse::<u64>().ok();
        let (limit, used, remaining) = (number()?, number()?, number()?);
        (used.checked_add(remaining) == Some(limit)).then_some(remaining)
    })
}

// ASSUMPTION, from documentation only (a real account must confirm), here and in `retry_seconds`:
// 1Password's 429 answer says "Too Many Requests", or the status as a word of its own (an item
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

/// What an Environment's secrets come to, by their names.
struct EnvFile {
    /// `KEY=value` lines sorted by name, each value raw, as a container's `--env-file` reads them.
    text: String,
    /// No variable name, one that occurs twice, or one whose value spans lines.
    left_out: Vec<String>,
    /// In the file, with a value that a systemd unit's `EnvironmentFile=` gives otherwise.
    systemd_changes: Vec<String>,
    /// Of those, the ones whose value takes the lines after it with it.
    systemd_swallows: Vec<String>,
}

// As systemd 259 was seen to do: it takes a backslash away, reads quotes only where the value starts
// with one and trims both ends.
fn systemd_changes(value: &str) -> bool {
    value.contains('\\') || value.starts_with(['"', '\'']) || value.trim() != value
}

// Whether systemd, as above, is still inside the value where its line ends.
fn systemd_swallows(value: &str) -> bool {
    let mut chars = value.chars();
    // The quote the value is in; and whether it is in plain text, where a quote is only itself.
    let (mut quote, mut plain) = (None, false);
    while let Some(c) = chars.next() {
        match (quote, c) {
            (None | Some('"'), '\\') => {
                if chars.next().is_none() {
                    return true;
                }
                plain = quote.is_none();
            }
            (Some(open), c) if c == open => quote = None,
            (None, '"' | '\'') if !plain => quote = Some(c),
            (None, c) if !c.is_whitespace() => plain = true,
            _ => {}
        }
    }
    quote.is_some()
}

/// The env file of an Environment. `None` for an answer of another form, so that what it says is never half taken.
///
/// With a person's sign-in, `op environment secret list --format json` (2.43.0) prints a list of
/// objects, each with the texts `name` and `value` and the boolean `concealed`. ASSUMPTION (a real
/// service account must confirm): it gets the same with `--reveal`, and `[]` for an Environment
/// with no secrets.
fn env_file_text(answer: &[u8]) -> Option<EnvFile> {
    let Value::Array(secrets) = serde_json::from_slice(answer).ok()? else {
        return None;
    };
    let mut values: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for secret in &secrets {
        let (name, value) = (secret["name"].as_str()?, secret["value"].as_str()?);
        values.entry(name).or_default().push(value);
    }
    let mut text = String::new();
    let (mut left_out, mut changed, mut swallows) = (Vec::new(), Vec::new(), Vec::new());
    for (name, values) in values {
        match values[..] {
            [value] if is_name(name) && !value.contains(['\r', '\n', '\0']) => {
                text.push_str(&format!("{name}={value}\n"));
                if systemd_changes(value) {
                    changed.push(name.to_owned());
                }
                if systemd_swallows(value) {
                    swallows.push(name.to_owned());
                }
            }
            _ => left_out.push(name.escape_debug().to_string()),
        }
    }
    Some(EnvFile {
        text,
        left_out,
        systemd_changes: changed,
        systemd_swallows: swallows,
    })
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
