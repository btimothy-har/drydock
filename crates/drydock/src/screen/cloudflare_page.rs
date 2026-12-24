//! The Cloudflare page, opened by Enter on the Cloudflare row: what Cloudflare says of the token
//! when the item is kept, and when it is not, the token typed here, which one worker checks
//! against Cloudflare and keeps in 1Password. The token is never drawn.

use crossterm::event::KeyCode;
use drydock_core::error::Result;
use drydock_core::process::Secret;
use drydock_core::types::Zone;

use crate::cloudflare::{ITEM, NOT_SET_UP, Outcome};
use crate::vendor::Check;

use super::Cloudflare;
use super::draw::{VALUE_WIDTH, chars, check_rows, rule};
use super::draw_plan_run::indented;

const LABEL: &str = "Cloudflare API token";

enum State {
    /// The worker is reading the item and asking Cloudflare what the token sees.
    Reading,
    /// The item is kept and Cloudflare named these domains.
    Listing(Vec<Zone>),
    /// The item is kept and Cloudflare gave no domains; why.
    Refused(String),
    /// The item is kept and cannot be used; why.
    Unreadable(String),
    Asking,
    Checking,
    Keeping,
    Kept,
    Existing,
}

/// What the page asks of the screen after a key.
pub enum Heard {
    Nothing,
    Home,
    Submit(Secret),
}

pub struct CloudflarePage {
    state: State,
    token: String,
    /// The check's line, once the worker has told it.
    line: Option<Check>,
    /// Why the token was refused or the item was not kept, until the next key.
    error: Option<String>,
}

impl CloudflarePage {
    pub fn reading() -> CloudflarePage {
        CloudflarePage {
            state: State::Reading,
            token: String::new(),
            line: None,
            error: None,
        }
    }

    pub fn is_reading(&self) -> bool {
        matches!(self.state, State::Reading)
    }

    /// The page for what Cloudflare says of the token: the list when it answered, else the field
    /// when there is no item.
    pub fn opened(cloudflare: Cloudflare) -> CloudflarePage {
        let state = match cloudflare {
            Cloudflare::NotSet => State::Asking,
            Cloudflare::Domains(domains) => State::Listing(domains),
            Cloudflare::Refused(why) => State::Refused(why),
            Cloudflare::Unreadable(why) => State::Unreadable(why),
        };
        CloudflarePage {
            state,
            token: String::new(),
            line: None,
            error: None,
        }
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
            State::Reading if code == KeyCode::Esc => Heard::Home,
            State::Asking => self.asking_key(code, letter),
            State::Listing(_)
            | State::Refused(_)
            | State::Unreadable(_)
            | State::Kept
            | State::Existing
                if matches!(code, KeyCode::Esc | KeyCode::Enter) =>
            {
                Heard::Home
            }
            _ => Heard::Nothing,
        }
    }

    fn asking_key(&mut self, code: KeyCode, letter: Option<char>) -> Heard {
        self.line = None;
        self.error = None;
        match (code, letter) {
            (KeyCode::Esc, _) => return Heard::Home,
            (KeyCode::Backspace, _) => {
                self.token.pop();
            }
            (KeyCode::Enter, _) => return self.submit(),
            (_, Some(c)) if !c.is_control() => self.token.push(c),
            _ => {}
        }
        Heard::Nothing
    }

    fn submit(&mut self) -> Heard {
        match Secret::token(self.token.clone()) {
            Ok(token) => {
                self.state = State::Checking;
                Heard::Submit(token)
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
        // A message when no worker is at work is not the end of a submission: nothing changes.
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
    }

    pub fn header(&self) -> String {
        " drydock ─ Cloudflare".to_owned()
    }

    pub fn bar(&self) -> &'static str {
        match self.state {
            State::Reading => "Esc back",
            State::Asking => "Enter continue   Esc back",
            State::Checking | State::Keeping => "Ctrl-c quit",
            State::Listing(_)
            | State::Refused(_)
            | State::Unreadable(_)
            | State::Kept
            | State::Existing => "Enter or Esc back to Cloud",
        }
    }

    pub fn rows(&self, vault: &str) -> Vec<String> {
        let mut rows = vec![rule()];
        let checked = self
            .line
            .as_ref()
            .map(|line| check_rows(std::slice::from_ref(line)))
            .unwrap_or_default();
        match &self.state {
            State::Reading => rows.extend(indented("Reading the item from 1Password and the domains from Cloudflare …")),
            State::Listing(domains) => {
                let mut head = indented("Domains the token sees in Cloudflare:");
                head.extend(domains.iter().map(|domain| format!("    {domain}")));
                rows.extend(with_stored_line(head));
            }
            State::Refused(why) => {
                let mut head = indented("Cloudflare gave no domains:");
                head.extend(indented(why));
                rows.extend(with_stored_line(head));
            }
            State::Unreadable(why) => rows.extend(indented(&format!(
                "The item \"{ITEM}\" in vault \"{vault}\" cannot be used: {why}"
            ))),
            State::Asking => rows.extend(self.asking_rows(vault, checked)),
            State::Checking => rows.extend([
                "  Reading the domains the token can see in Cloudflare, read-only …".to_owned(),
                String::new(),
                "  Nothing is written until that is ok.".to_owned(),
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
                "The item \"{ITEM}\" is already in vault \"{vault}\": drydock uses it, and the token you typed is not kept."
            ))),
        }
        rows
    }

    fn asking_rows(&self, vault: &str, checked: Vec<String>) -> Vec<String> {
        let mut rows = indented(&format!(
            "{NOT_SET_UP}, and the public address of an app needs it."
        ));
        rows.push(String::new());
        rows.extend(indented(&format!(
            "drydock reads the domains the token can see in Cloudflare, read-only, then keeps the token in 1Password as item \"{ITEM}\" in vault \"{vault}\"."
        )));
        rows.push(String::new());
        let dots = "•".repeat(chars(&self.token));
        let skip = chars(&dots).saturating_sub(VALUE_WIDTH);
        let shown: String = dots.chars().skip(skip).collect();
        rows.push(format!("  {LABEL:<26}{shown}_"));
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

// What the page says of the item last, after what Cloudflare said of the token.
fn with_stored_line(mut rows: Vec<String>) -> Vec<String> {
    rows.push(String::new());
    rows.extend(indented("Cloudflare API token is stored in 1Password."));
    rows
}
