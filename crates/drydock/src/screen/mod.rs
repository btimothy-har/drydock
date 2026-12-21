//! The screen an owner works in: unlock, first start, Home, and a new server with its plan.
//! `Screen` is the state of the pages and what a key or a message from a worker does to it.

mod agent;
mod draw;
mod draw_plan_run;
mod draw_server;
mod form;
mod load;
mod new_server;
mod pick;
mod plan_run;
mod scroll;
mod select;

use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::error::Result;
use drydock_core::types::Port;
use ratatui::Frame;

use crate::agent_file::Change;
use crate::engine::Action;
use crate::engine::plan::Plan;
use crate::model::Defaults;
use crate::operator::FirstStart;
use crate::vendor::{Check, Listed};
use agent::Agent;
use form::Form;
pub use load::{HeldItem, read_home};
use new_server::NewServer;
use pick::Pick;
use plan_run::{Kept, Review, Shown};
pub use select::Selected;

/// What Home shows: the servers the store holds.
#[derive(Debug, Default)]
pub struct Home {
    /// The vault the servers are read from, which the headers name.
    pub vault: String,
    pub servers: Vec<ServerRow>,
    /// A line shown under the table.
    pub note: Option<String>,
    /// The region and size a new server gets when the form leaves them empty: the settings'.
    pub defaults: Option<Defaults>,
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

/// What the workers (unlock, first start, plan and pick list) tell the screen.
pub enum Msg {
    /// The time left before `op` is asked again.
    Waiting(Duration),
    /// How the read of the operator item and the store ended; `None` when there is no item.
    Unlocked(Result<Option<Home>>),
    /// What the worker found in 1Password's SSH agent file after an unlock or a first start: the
    /// change it needs, nothing, or why the file could not be read. Heard once, on Home.
    AgentFile(Result<Option<Change>>),
    /// How the first start ended after its checks: the Home read from the first settings, or why
    /// it stopped.
    Created(Result<Home>),
    /// The read-only checks of the first start, as lines.
    Checked(Vec<Check>),
    /// The engine's plan for the server asked for, or why no plan could be made.
    ServerPlanned(Result<Plan>),
    /// Home read again: it replaces what Home shows, and is ignored on any other page.
    Reloaded(Home),
    /// How the read of a pick list ended: the rows, or why they could not be read.
    Listed(Wanted, Result<Vec<Listed>>),
}

/// What a pick list of the new-server form is read from Vultr for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    Regions,
    /// The sizes sold in `region`, which is the Region field's text as it stood.
    Sizes {
        region: String,
    },
}

/// What the caller does after a key.
#[derive(Debug)]
pub enum Step {
    Stay,
    Retry,
    Quit,
    Create(FirstStart),
    /// The caller asks the engine to plan the server: the form was filled in.
    PlanServer(Action),
    /// The caller reads this list from Vultr and answers with exactly one `Msg::Listed`.
    List(Wanted),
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
    New(NewServer),
    /// Vultr's list for a field of the form, which is kept behind it.
    Pick(Box<Pick>),
    /// The plan of the form's action: being made, then shown.
    Review(Box<Review>),
    /// The offer to add the vault drydock to 1Password's SSH agent file, shown once.
    Agent(Agent),
}

impl Page {
    // The Home a person comes back to from the new-server pages.
    fn home() -> Page {
        Page::Home
    }
}

pub struct Screen {
    home: Home,
    page: Page,
    /// The page's keys are on screen over the page; any key closes them.
    help: bool,
    mark: select::Mark,
}

impl Screen {
    /// Starts on the unlock page, waiting.
    pub fn new(home: Home) -> Screen {
        Screen {
            home,
            page: Page::Unlock(Unlock::Waiting(None)),
            help: false,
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
            (Page::Home, Msg::AgentFile(result)) => match result {
                Ok(Some(change)) => self.page = Page::Agent(Agent { change }),
                Ok(None) => {}
                Err(error) => agent::unreadable(&mut self.home, error),
            },
            (Page::Home, Msg::Reloaded(home)) => self.home = home,
            (Page::Pick(pick), Msg::Listed(wanted, listed)) if pick.waits_for(&wanted) => {
                if let Err(message) = pick.show(listed) {
                    self.leave_pick(Some(message));
                }
            }
            (Page::Review(review), Msg::ServerPlanned(planned)) if review.shown.is_none() => {
                match planned {
                    Ok(plan) => review.shown = Some(Shown { plan }),
                    Err(error) => {
                        let kept = std::mem::take(&mut review.kept);
                        self.page =
                            kept.back(format!("The plan could not be made: {}", error.message));
                    }
                }
            }
            _ => {}
        }
    }

    /// Whether a first start is under way: a quit then stops it and waits for its worker to end.
    pub fn creating(&self) -> bool {
        matches!(self.page, Page::Creating(_))
    }

    // Back to the form behind the pick list, with `error` on it.
    fn leave_pick(&mut self, error: Option<String>) {
        if let Page::Pick(pick) = self.swap_page(Page::home()) {
            let mut form = pick.form;
            form.error = error;
            self.page = Page::New(form);
        }
    }

    fn swap_page(&mut self, page: Page) -> Page {
        std::mem::replace(&mut self.page, page)
    }

    pub fn key(&mut self, key: KeyEvent) -> Step {
        let helped = std::mem::take(&mut self.help);
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return Step::Quit;
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if helped {
            return Step::Stay;
        }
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
            (Page::Home, Some('n')) => {
                self.page = Page::New(NewServer::new(self.home.defaults.clone()));
                Step::Stay
            }
            (Page::Home, _)
                if (plain && matches!(key.code, KeyCode::Up | KeyCode::Down))
                    || matches!(letter, Some('j' | 'k')) =>
            {
                self.move_mark(matches!(key.code, KeyCode::Down) || letter == Some('j'));
                Step::Stay
            }
            (Page::Agent(agent), _) => {
                match (key.code, letter) {
                    (_, Some('y')) => {
                        agent.write(&mut self.home);
                        self.page = Page::home();
                    }
                    (KeyCode::Esc, _) | (_, Some('n')) => self.page = Page::home(),
                    (_, Some('?')) => self.help = true,
                    _ => {}
                }
                Step::Stay
            }
            (Page::New(_), _) if key.code == KeyCode::Esc => {
                self.page = Page::home();
                Step::Stay
            }
            (Page::New(form), _) => {
                let step = form.key(&key);
                match &step {
                    Step::PlanServer(action) => {
                        let kept = Kept::New(std::mem::take(form));
                        self.page = Page::Review(Box::new(Review::new(kept, action.clone())));
                    }
                    Step::List(wanted) => {
                        let pick = Pick::new(std::mem::take(form), wanted.clone());
                        self.page = Page::Pick(Box::new(pick));
                    }
                    _ => {}
                }
                step
            }
            (Page::Pick(pick), _) => {
                if pick.key(key.code) {
                    self.leave_pick(None);
                }
                Step::Stay
            }
            (Page::Review(review), _)
                if review.shown.is_some() && (key.code == KeyCode::Esc || letter == Some('n')) =>
            {
                self.page = Page::home();
                Step::Stay
            }
            (Page::Review(review), Some('?')) if review.shown.is_some() => {
                self.help = true;
                Step::Stay
            }
            (Page::Review(review), _) => {
                review.scrolled(key.code, letter);
                Step::Stay
            }
            _ => Step::Stay,
        }
    }

    pub fn draw(&self, frame: &mut Frame) {
        draw::screen(self, frame);
    }
}
