//! The page that asks for the Cloudflare credential, opened over the add form when an add with a
//! public name is refused because Cloudflare is not set up. The token and the domains are typed
//! here, checked read-only and kept in 1Password by one worker; the token is never drawn.

use crossterm::event::KeyCode;
use drydock_core::error::{Error, Result};

use crate::cloudflare::{Answers, ITEM, NOT_SET_UP, Outcome};
use crate::engine::Action;
use crate::vendor::Check;

use super::draw::{VALUE_WIDTH, chars, check_rows, rule};
use super::draw_plan_run::indented;
use super::plan_run::{Kept, Review};

const LABELS: [&str; 2] = ["Cloudflare API token", "Domains"];
const HINT: &str = "(like example.test, apart by spaces or commas)";

/// What a page that was declined gives the form back with.
pub fn declined() -> String {
    format!("{NOT_SET_UP}: clear the public name to add the app private only")
}

enum State {
    Asking,
    Checking,
    Keeping,
    Kept,
    Existing,
}

/// What the page asks of the screen after a key.
pub enum Heard {
    Nothing,
    Declined,
    Submit(Answers),
    Continue,
}

pub struct CloudflarePage {
    pub kept: Kept,
    pub action: Action,
    app: String,
    host: String,
    state: State,
    values: [String; 2],
    focus: usize,
    /// The check's line, once the worker has told it.
    line: Option<Check>,
    /// Why the answers were refused or the item was not kept, until the next key.
    error: Option<String>,
}

impl CloudflarePage {
    /// The page for a plan that was refused, taking what the plan page kept: only an add with a
    /// public name whose refusal begins `Cloudflare is not set up` is answered by it.
    pub fn opened(review: &mut Review, error: &Error) -> Option<CloudflarePage> {
        let Action::AddApp {
            app,
            public: Some(host),
            ..
        } = &review.action
        else {
            return None;
        };
        if !error.message.starts_with(NOT_SET_UP) {
            return None;
        }
        Some(CloudflarePage {
            app: app.to_string(),
            host: host.to_string(),
            action: review.action.clone(),
            kept: std::mem::take(&mut review.kept),
            state: State::Asking,
            values: [String::new(), String::new()],
            focus: 0,
            line: None,
            error: None,
        })
    }

    /// What the worker is at, when it is: a quit then waits for it.
    pub fn working(&self) -> Option<&'static str> {
        match self.state {
            State::Checking => Some("the Cloudflare check"),
            State::Keeping => Some("the writing of the Cloudflare item to 1Password"),
            _ => None,
        }
    }

    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> Heard {
        match self.state {
            State::Asking => self.asking_key(code, letter),
            State::Kept | State::Existing if code == KeyCode::Enter => Heard::Continue,
            _ => Heard::Nothing,
        }
    }

    fn asking_key(&mut self, code: KeyCode, letter: Option<char>) -> Heard {
        self.line = None;
        self.error = None;
        match (code, letter) {
            (KeyCode::Esc, _) => return Heard::Declined,
            (KeyCode::Tab | KeyCode::Down | KeyCode::BackTab | KeyCode::Up, _) => {
                self.focus = 1 - self.focus;
            }
            (KeyCode::Backspace, _) => {
                self.values[self.focus].pop();
            }
            (KeyCode::Enter, _) if self.focus == 0 => self.focus = 1,
            (KeyCode::Enter, _) => return self.submit(),
            (_, Some(c)) if !c.is_control() => self.values[self.focus].push(c),
            _ => {}
        }
        Heard::Nothing
    }

    fn submit(&mut self) -> Heard {
        match Answers::new(self.values[0].clone(), &self.values[1]) {
            Ok(answers) => {
                self.state = State::Checking;
                Heard::Submit(answers)
            }
            Err(error) => {
                self.error = Some(error.message);
                Heard::Nothing
            }
        }
    }

    /// The worker's line for the check; a passed one means the item is being made.
    pub fn checked(&mut self, check: Check) {
        if matches!(self.state, State::Checking) {
            if check.outcome.is_ok() {
                self.state = State::Keeping;
            }
            self.line = Some(check);
        }
    }

    /// How the worker ended, once per submission: only this ends the checking and keeping.
    pub fn ended(&mut self, outcome: Result<Outcome>) {
        if self.working().is_none() {
            return;
        }
        match outcome {
            Ok(Outcome::Made) => self.state = State::Kept,
            Ok(Outcome::AlreadyThere) => self.state = State::Existing,
            Ok(Outcome::CheckFailed) => self.state = State::Asking,
            Err(error) => {
                self.state = State::Asking;
                self.line = None;
                self.error = Some(format!(
                    "The Cloudflare credential was not kept: {}",
                    error.message
                ));
            }
        }
        if matches!(self.state, State::Asking) {
            self.focus = 1;
        }
    }

    pub fn header(&self) -> String {
        format!(" drydock ─ add \"{}\"", self.app)
    }

    pub fn bar(&self) -> &'static str {
        match self.state {
            State::Asking => "Enter continue   Esc cancel (the app can be added private only)",
            State::Checking | State::Keeping => "Ctrl-c quit",
            State::Kept | State::Existing => "Enter continue",
        }
    }

    pub fn rows(&self, vault: &str) -> Vec<String> {
        let mut rows = vec![rule()];
        let checked = self
            .line
            .as_ref()
            .map(|line| check_rows(std::slice::from_ref(line)))
            .unwrap_or_default();
        match self.state {
            State::Asking => rows.extend(self.asking_rows(vault, checked)),
            State::Checking => rows.extend([
                "  Checking the token against each domain, read-only …".to_owned(),
                String::new(),
                "  Nothing is written until the check is ok.".to_owned(),
            ]),
            State::Keeping => {
                rows.extend(checked);
                rows.extend([
                    String::new(),
                    format!("  Keeping it in 1Password: item \"{ITEM}\" in vault \"{vault}\" …"),
                    String::new(),
                    "  1Password may ask once more.".to_owned(),
                ]);
            }
            State::Kept => {
                rows.extend(checked);
                rows.push(String::new());
                rows.push(format!(
                    "  Kept in 1Password: item \"{ITEM}\" in vault \"{vault}\"."
                ));
            }
            State::Existing => rows.extend(indented(&format!(
                "The item \"{ITEM}\" is already in vault \"{vault}\": drydock uses it, and what you typed is not kept."
            ))),
        }
        rows
    }

    fn asking_rows(&self, vault: &str, checked: Vec<String>) -> Vec<String> {
        let mut rows = indented(&format!("{NOT_SET_UP}, and {} needs it.", self.host));
        rows.push(String::new());
        rows.extend(indented(&format!(
            "drydock checks the token against each domain, read-only, then keeps it in 1Password as item \"{ITEM}\" in vault \"{vault}\"."
        )));
        rows.push(String::new());
        for (i, label) in LABELS.iter().enumerate() {
            let value = &self.values[i];
            let typed: String = if i == 0 {
                "•".repeat(chars(value))
            } else {
                value.clone()
            };
            let skip = chars(&typed).saturating_sub(VALUE_WIDTH);
            let mut shown: String = typed.chars().skip(skip).collect();
            if i == self.focus {
                shown.push('_');
            } else if i == 1 && value.is_empty() {
                shown = HINT.to_owned();
            }
            rows.push(format!("  {label:<26}{shown}"));
        }
        if !checked.is_empty() {
            rows.push(String::new());
            rows.extend(checked);
            rows.push(String::new());
            rows.push(
                "  Nothing was written to 1Password. Fix what failed, then press Enter.".to_owned(),
            );
        }
        if let Some(error) = &self.error {
            rows.push(String::new());
            rows.extend(indented(error));
        }
        rows
    }
}
