//! The screen an owner works in: unlock, first start and Home.
//! `Screen` is the state of the pages and what a key or a message from a worker does to it.

mod draw;
mod form;
mod load;
mod select;

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::error::Result;
use drydock_core::types::Port;
use ratatui::Frame;

use crate::operator::FirstStart;
use crate::vendor::Check;
use form::Form;
pub use load::{HeldItem, read_home};
pub use select::Selected;

/// What Home shows: the servers the store holds.
#[derive(Debug, Default)]
pub struct Home {
    /// The vault the servers are read from, which the headers name.
    pub vault: String,
    pub servers: Vec<ServerRow>,
    /// A line shown under the table.
    pub note: Option<String>,
}

#[derive(Debug)]
pub struct ServerRow {
    pub name: String,
    pub address: String,
    pub state: String,
    pub apps: Vec<AppRow>,
}

#[derive(Debug)]
pub struct AppRow {
    pub name: String,
    pub address: String,
    pub port: Port,
    pub state: String,
}

/// What the workers (unlock and first start) tell the screen.
pub enum Msg {
    /// The time left before `op` is asked again.
    Waiting(Duration),
    /// How the read of the operator item and the store ended; `None` when there is no item.
    Unlocked(Result<Option<Home>>),
    /// How the first start ended after its checks: the Home read from the first settings, or why
    /// it stopped.
    Created(Result<Home>),
    /// The read-only checks of the first start, as lines.
    Checked(Vec<Check>),
    /// Home read again: it replaces what Home shows, and is ignored on any other page.
    Reloaded(Home),
}

/// What the caller does after a key.
#[derive(Debug)]
pub enum Step {
    Stay,
    Retry,
    Quit,
    Create(FirstStart),
}

enum Unlock {
    /// The whole seconds left, once the worker has said.
    Waiting(Option<u64>),
    Failed(String),
}

enum Page {
    Unlock(Unlock),
    First(Form),
    /// The form, kept for the failure that sends the owner back to it. Its check lines are empty
    /// while the checks run and all ok while the item is made.
    Creating(Form),
    Home,
}

pub struct Screen {
    home: Home,
    page: Page,
    mark: select::Mark,
}

impl Screen {
    /// Starts on the unlock page, waiting.
    pub fn new(home: Home) -> Screen {
        Screen {
            home,
            page: Page::Unlock(Unlock::Waiting(None)),
            mark: select::Mark::default(),
        }
    }

    /// Each page hears only its own worker: an answer to a read or a creation the page is
    /// not waiting for is ignored.
    pub fn on(&mut self, msg: Msg) {
        match (&mut self.page, msg) {
            (Page::Unlock(Unlock::Waiting(seconds)), Msg::Waiting(left)) => {
                *seconds = Some(left.as_secs_f64().ceil() as u64);
            }
            (Page::Unlock(_), Msg::Unlocked(Ok(Some(home)))) => {
                self.home = home;
                self.page = Page::Home;
            }
            (Page::Creating(_), Msg::Created(Ok(home))) => {
                self.home = home;
                self.page = Page::Home;
            }
            (Page::Unlock(_), Msg::Unlocked(Ok(None))) => {
                self.page = Page::First(Form::default());
            }
            (Page::Unlock(unlock), Msg::Unlocked(Err(error))) => {
                *unlock = Unlock::Failed(error.message);
            }
            (Page::Creating(form), Msg::Created(Err(error))) => {
                let mut form = std::mem::take(form);
                form.checks.clear();
                form.failure = Some(error.message);
                self.page = Page::First(form);
            }
            (Page::Creating(form), Msg::Checked(lines)) => {
                form.checks = lines;
                if form.checks.iter().any(|line| line.outcome.is_err()) {
                    self.page = Page::First(std::mem::take(form));
                }
            }
            (Page::Home, Msg::Reloaded(home)) => self.home = home,
            _ => {}
        }
    }

    /// Whether a first start is under way: a quit then stops it and waits for its worker to end.
    pub fn creating(&self) -> bool {
        matches!(self.page, Page::Creating(_))
    }

    pub fn key(&mut self, key: KeyEvent) -> Step {
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Step::Quit;
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let letter = match key.code {
            KeyCode::Char(c) if plain => Some(c),
            _ => None,
        };
        match (&mut self.page, letter) {
            (Page::First(form), _) => {
                let step = form.key(&key);
                if matches!(step, Step::Create(_)) {
                    self.page = Page::Creating(std::mem::take(form));
                }
                step
            }
            (Page::Unlock(_), Some('q')) | (Page::Home, Some('q')) => Step::Quit,
            (Page::Unlock(unlock @ Unlock::Failed(_)), Some('r')) => {
                *unlock = Unlock::Waiting(None);
                Step::Retry
            }
            (Page::Home, _)
                if (plain && matches!(key.code, KeyCode::Up | KeyCode::Down))
                    || matches!(letter, Some('j' | 'k')) =>
            {
                self.move_mark(matches!(key.code, KeyCode::Down) || letter == Some('j'));
                Step::Stay
            }
            _ => Step::Stay,
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        draw::screen(self, frame);
    }
}
