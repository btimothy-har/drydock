//! The plan an action shows, of a server, a volume or this Mac, and the run that follows the
//! person's yes.

use std::fmt::Display;
use std::time::Duration;

use crossterm::event::KeyCode;
use drydock_core::error::Result;

use crate::commands::server::{Order, Yes};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::{Plan, Step};
use crate::engine::{Action, Mac, VolumeAction};

use super::draw_plan_run::{review_body, run_body};
use super::new_app::NewApp;
use super::new_server::NewServer;
use super::scroll::Scroll;
use super::volume_form::VolumeForm;
use super::{Home, Page, VolumeRow};

// What a server's name can be at most, so a name typed past its own length is still the text
// that was typed and is refused, never cut to the name. A volume's name can be longer, so the
// name asked for raises it.
const LONGEST_NAME: usize = 31;

/// What a plan and its run are for: an action of a server or of a volume, from Cloud, or this
/// Mac's toolchain, from Local. Each is the `Order` its `drydock` command drives.
#[derive(Debug, Clone)]
pub enum Asked {
    Server(Action),
    Volume(VolumeAction),
    Mac(Mac),
}

impl Asked {
    /// What the rows on the machine itself name in their left column.
    pub fn name(&self) -> &dyn Display {
        match self {
            Asked::Server(action) => action.name(),
            Asked::Volume(action) => action.subject(),
            Asked::Mac(_) => &"this Mac",
        }
    }

    /// The tab the plan was asked from, which its pages go back to.
    pub fn tab(&self) -> &'static str {
        match self {
            Asked::Server(_) | Asked::Volume(_) => "Cloud",
            Asked::Mac(_) => "Local",
        }
    }

    /// What the caller does to have it planned.
    pub fn plan_step(&self) -> super::Step {
        match self {
            Asked::Server(action) => super::Step::PlanServer(action.clone()),
            Asked::Volume(action) => super::Step::PlanVolume(action.clone()),
            Asked::Mac(mac) => super::Step::PlanMac(mac.clone()),
        }
    }

    /// What the caller does to run `plan`, the one shown.
    pub fn run_step(&self, plan: Plan) -> super::Step {
        match self {
            Asked::Server(action) => super::Step::Run(action.clone(), plan),
            Asked::Volume(action) => super::Step::RunVolume(action.clone(), plan),
            Asked::Mac(mac) => super::Step::RunMac(mac.clone(), plan),
        }
    }

    /// The command's own order, whose yes the review asks for as `drydock` does.
    fn order(&self) -> &dyn Order {
        match self {
            Asked::Server(action) => action,
            Asked::Volume(action) => action,
            Asked::Mac(mac) => mac,
        }
    }
}

/// What the page that asked for an action keeps, to go back to when the plan cannot be made and
/// to plan again from.
pub enum Kept {
    New(NewServer),
    App(NewApp),
    Volume(VolumeForm),
    /// Destroy, remove and a toolchain are asked for by a key on Home or Local: there is nothing
    /// to keep.
    Home,
}

// Only so a page can be taken apart where it stands.
impl Default for Kept {
    fn default() -> Kept {
        Kept::New(NewServer::default())
    }
}

/// What the header's left side calls the action. The names go on its right side, in `subject`.
pub fn action(asked: &Asked) -> &'static str {
    match asked {
        Asked::Server(Action::New { .. }) => "new server",
        Asked::Server(Action::AddApp { .. }) => "add app",
        Asked::Server(Action::RemoveApp { .. }) => "remove app",
        Asked::Server(Action::Destroy { .. }) => "destroy server",
        Asked::Server(Action::Toolchain { .. }) | Asked::Mac(_) => "update toolchain",
        Asked::Volume(VolumeAction::New { .. }) => "new volume",
        Asked::Volume(VolumeAction::Attach { .. }) => "attach volume",
        Asked::Volume(VolumeAction::Grow { .. }) => "grow volume",
        Asked::Volume(VolumeAction::Destroy { .. }) => "destroy volume",
        Asked::Volume(VolumeAction::Free { .. }) => "free volume",
    }
}

/// What the header calls the action: `drydock ─ <this> ─ plan`.
pub fn heading(asked: &Asked) -> String {
    let words = match asked {
        Asked::Server(Action::New { name, .. }) => format!("new server \"{name}\""),
        Asked::Server(Action::AddApp { server, app, .. }) => {
            format!("add \"{app}\" to \"{server}\"")
        }
        Asked::Server(Action::RemoveApp { app, server, .. }) => {
            format!("remove \"{app}\" from \"{server}\"")
        }
        Asked::Server(Action::Destroy { name, .. }) => format!("destroy \"{name}\""),
        Asked::Server(Action::Toolchain { server, .. }) => format!("toolchain \"{server}\""),
        Asked::Volume(VolumeAction::New { name, .. }) => format!("new volume \"{name}\""),
        Asked::Volume(VolumeAction::Attach { name, server }) => {
            format!("attach \"{name}\" to \"{server}\"")
        }
        Asked::Volume(VolumeAction::Grow { name, size_gb }) => {
            format!("grow \"{name}\" to {size_gb} GB")
        }
        _ => asked.name().to_string(),
    }
}

impl Kept {
    /// The page the plan could not be made from, saying why: the form, or Home with a note.
    pub fn back(self, why: String, home: &mut Home) -> Page {
        match self {
            Kept::New(mut form) => {
                form.error = Some(why);
                Page::New(form)
            }
            Kept::App(mut form) => {
                form.error = Some(why);
                Page::NewApp(form)
            }
            Kept::Volume(mut form) => {
                form.error = Some(why);
                Page::Volume(form)
            }
            Kept::Home => {
                home.note = Some(why);
                Page::Home
            }
        }
    }
}

/// What the page after the form holds: what the form kept, the action, and, once the engine has
/// answered, the plan.
pub struct Review {
    pub kept: Kept,
    pub asked: Asked,
    pub shown: Option<Shown>,
    /// The name typed as the yes, for an action that asks for it.
    pub typed: Option<Typed>,
    /// The volume a destroy deletes or frees, which the notes name: a server's, or the one a
    /// volume's destroy is for.
    pub volume: Option<VolumeRow>,
    // How many of the names to type were typed right: the next one is asked.
    named: usize,
    scroll: Scroll,
}

/// The name a person has typed so far, and whether the last Enter found it wrong.
#[derive(Default)]
pub struct Typed {
    pub text: String,
    pub refused: bool,
}

impl Review {
    pub fn new(kept: Kept, asked: Asked) -> Review {
        let typed = (!matches!(asked.order().yes(), Yes::Asked)).then(Typed::default);
        Review {
            kept,
            asked,
            shown: None,
            typed,
            volume: None,
            named: 0,
            scroll: Scroll::default(),
        }
    }

    /// Moves the plan's rows when the key is one that does; false for any other.
    pub fn scrolled(&mut self, code: KeyCode, letter: Option<char>) -> bool {
        let total = review_body(self).len();
        self.scroll.key(code, letter, total)
    }

    /// Whether the shown plan is a remove that keeps the app's data, which `P` makes a full one.
    pub fn offers_full_removal(&self) -> bool {
        self.shown.is_some()
            && matches!(
                self.asked,
                Asked::Server(Action::RemoveApp { purge: false, .. })
            )
    }

    /// Whether the shown plan is a destroy of a server with a volume, which `P` plans again
    /// with the volume deleted, or kept.
    pub fn offers_purge(&self) -> bool {
        self.shown.is_some()
            && self.volume.is_some()
            && matches!(self.asked, Asked::Server(Action::Destroy { .. }))
    }

    /// The volume the shown plan deletes. The plan names it, so it is the one the run deletes; a
    /// plan that keeps the volume, or whose volume went free in an earlier run, has none.
    pub fn deleted_volume(&self) -> Option<&str> {
        let shown = self.shown.as_ref()?;
        shown.plan.steps.iter().find_map(Step::deletes_a_volume)
    }

    /// The names the shown plan's yes is typed as, in order, as `drydock` asks them: the order's
    /// own, then a volume its plan deletes besides. Each says whether it deletes a volume.
    pub fn names(&self) -> Vec<(&str, bool)> {
        let Some(shown) = &self.shown else {
            return Vec::new();
        };
        let order = self.asked.order();
        let own = match order.yes() {
            Yes::Asked => None,
            Yes::Name(name) => Some((name, false)),
            Yes::NameTyped(name) => Some((name, true)),
        };
        own.into_iter()
            .chain(order.also_typed(&shown.plan).map(|volume| (volume, true)))
            .collect()
    }

    /// What the typed name is for, in the words the bar asks it in, and in fewer words for a name
    /// too long for the first to leave room for what is typed.
    pub fn ask(&self) -> [String; 2] {
        let names = self.names();
        match names.get(self.named) {
            Some((volume, true)) => [
                format!("Type {volume} to delete the volume and all data on it:"),
                "Type the volume's name:".to_owned(),
            ],
            Some((server, false)) if names.len() > 1 => [
                format!("Type {server} to remove it:"),
                "Type the server's name:".to_owned(),
            ],
            _ => {
                let ask = "Type the name, then Enter:".to_owned();
                [ask.clone(), ask]
            }
        }
    }

    /// Whether the keys of the shown plan go to a name being typed.
    pub fn asks_name(&self) -> bool {
        self.shown.is_some() && self.typed.is_some()
    }

    /// What a key does on the shown plan: it types or edits the name when the plan asks for one,
    /// else `y` is the yes, else the scroll keys move the rows. The plan when this key was the
    /// yes; every yes goes through `confirm`.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> Option<Shown> {
        if !self.asks_name() {
            if letter == Some('y') {
                return self.confirm();
            }
            self.scrolled(code, letter);
            return None;
        }
        let (name, last) = {
            let names = self.names();
            let (name, _) = names.get(self.named)?;
            (name.to_string(), self.named + 1 == names.len())
        };
        let typed = self.typed.as_mut()?;
        typed.refused = false;
        match (code, letter) {
            (KeyCode::Backspace, _) => {
                typed.text.pop();
            }
            (KeyCode::Enter, _) if typed.text == name && !last => {
                typed.text.clear();
                self.named += 1;
            }
            (KeyCode::Enter, _) if typed.text == name => return self.confirm(),
            (KeyCode::Enter, _) => {
                typed.text.clear();
                typed.refused = true;
            }
            (_, Some(c))
                if (c.is_ascii_alphanumeric() || c == '-')
                    && typed.text.len() <= LONGEST_NAME.max(name.len()) =>
            {
                typed.text.push(c);
            }
            _ => {
                self.scrolled(code, None);
            }
        }
        None
    }

    /// The plan, taken, when the person has seen every row of it: every confirmation (a `y`, a
    /// typed name) goes through this, and a refusal is said on the page.
    pub fn confirm(&mut self) -> Option<Shown> {
        let total = review_body(self).len();
        if self.shown.is_some() && self.scroll.seen(total) {
            self.shown.take()
        } else {
            None
        }
    }

    /// The rows of the plan that show.
    pub fn window(&self, rows: Vec<String>) -> Vec<String> {
        self.scroll.window(rows, !self.asks_name())
    }
}

pub struct Shown {
    pub plan: Plan,
}

/// How far a step of the run has come.
#[derive(Clone)]
pub enum Mark {
    Waiting,
    Started,
    Done,
    /// A step drydock could not take: the person does it by hand.
    ByHand,
    Failed(String),
}

/// The mark of a step the person does by hand.
pub const HAND: &str = "☐";

impl Mark {
    pub fn symbol(&self) -> &'static str {
        match self {
            Mark::Waiting => "·",
            Mark::Started => "…",
            Mark::Done => "✓",
            Mark::ByHand => HAND,
            Mark::Failed(_) => "✗",
        }
    }
}

/// How a run that is over came to its end.
pub enum Over {
    /// The engine refused the run before any step started (at most the preparing event came
    /// first): nothing was done.
    Refused(String),
    /// The worker ended without the engine saying how the run ended.
    Silent,
    /// The engine ended it; `read_back` is why the store could not be read again.
    Ended {
        ending: Ending,
        read_back: Option<String>,
    },
}

/// What a key does on a run page.
pub enum Said {
    Nothing,
    /// Back to the tab's own page: Cloud's Home, or Local's rows.
    Back,
    Again,
    /// The person said yes to the question whether to stop after this step.
    Stop,
    Help,
}

/// What the body of a run page shows.
#[derive(Clone, Copy, PartialEq)]
pub enum View {
    Steps,
    /// Every step with its state and its time.
    Details,
    /// What each step's program said.
    Output,
}

/// When a step began and ended on the run's clock, which only the ticks move.
#[derive(Clone, Copy, Default)]
pub struct Span {
    pub from: Option<Duration>,
    pub to: Option<Duration>,
}

/// What Ctrl-c has said to a run that is not over.
#[derive(Clone, Copy, PartialEq)]
pub enum Stop {
    No,
    /// Ctrl-c asked whether to stop after the step the run is on.
    Asking,
    /// The person said yes: stop after that step.
    Asked,
    /// Asked again while that step runs: the page says the step is not cut.
    AskedAgain,
}

/// The run of the plan the person said yes to. `kept` and `asked` are kept for a run again.
pub struct Run {
    pub kept: Kept,
    pub asked: Asked,
    pub plan: Plan,
    pub marks: Vec<Mark>,
    /// The preparation before step 1: running from the yes until a step starts or the run
    /// ends, but for a plan that leads with a step done before it (the record of what a killed
    /// run left), which comes first: waiting until the engine says it prepares. None for a run
    /// with no preparation.
    pub prepare: Option<Mark>,
    pub notes: Vec<String>,
    /// What the engine said the run came to, before the store was read again.
    pub ending: Option<Ending>,
    /// Where Ctrl-c and its question to stop after the step stand.
    pub stop: Stop,
    pub over: Option<Over>,
    pub view: View,
    /// The time the run has been on screen, as the ticks add it up.
    pub clock: Duration,
    pub spans: Vec<Span>,
    /// The lines each step's program said, by step.
    pub output: Vec<Vec<String>>,
    scroll: Scroll,
}

fn leads_before_preparing(asked: &Asked, plan: &Plan) -> bool {
    matches!(asked, Asked::Server(_)) && plan.steps.first().is_some_and(Step::is_left_behind)
}

impl Run {
    pub fn new(kept: Kept, asked: Asked, plan: Plan) -> Run {
        let marks = vec![Mark::Waiting; plan.steps.len()];
        let spans = vec![Span::default(); plan.steps.len()];
        let output = vec![Vec::new(); plan.steps.len()];
        let first = if leads_before_preparing(&asked, &plan) {
            Mark::Waiting
        } else {
            Mark::Started
        };
        // A volume's run prepares before every step, what a killed run left included.
        let prepare = matches!(
            asked,
            Asked::Server(Action::New { .. } | Action::Destroy { .. }) | Asked::Volume(_)
        )
        .then_some(first);
        Run {
            kept,
            asked,
            plan,
            marks,
            prepare,
            notes: Vec::new(),
            ending: None,
            stop: Stop::No,
            over: None,
            view: View::Steps,
            clock: Duration::ZERO,
            spans,
            output,
            scroll: Scroll::default(),
        }
    }

    /// Whether the plan leads with the record of what a killed run left.
    pub fn records_what_was_left(&self) -> bool {
        self.plan.steps.first().is_some_and(Step::is_left_behind)
    }

    /// Whether the run leads with a step done before anything is prepared (what a killed
    /// server's run left): a stop asked until then, and during the preparation after it, ends the
    /// run after a step. A volume's run prepares first.
    pub fn leads_before_preparing(&self) -> bool {
        leads_before_preparing(&self.asked, &self.plan)
    }

    /// The rows of the run that show.
    pub fn window(&self, rows: Vec<String>) -> Vec<String> {
        self.scroll.window(rows, true)
    }

    /// Ctrl-c on a run that is not over: the first asks whether to stop after the step, and
    /// once that was said yes, further presses only change what the page says, since a step always
    /// finishes.
    pub fn ctrl_c(&mut self) {
        self.stop = match self.stop {
            Stop::No | Stop::Asking => Stop::Asking,
            Stop::Asked | Stop::AskedAgain => Stop::AskedAgain,
        };
    }

    /// Time passes on a run that is not over.
    pub fn tick(&mut self, elapsed: Duration) {
        self.clock += elapsed;
    }

    /// An event for a step the plan has not is ignored.
    pub fn event(&mut self, event: Event) {
        if !matches!(
            event,
            Event::Preparing | Event::Note { .. } | Event::Output { .. }
        ) && matches!(self.prepare, Some(Mark::Started))
        {
            self.prepare = Some(Mark::Done);
        }
        match event {
            Event::Preparing => {
                if matches!(self.prepare, Some(Mark::Waiting)) {
                    self.prepare = Some(Mark::Started);
                }
            }
            Event::StepStarted { step } => self.mark(step, Mark::Started),
            Event::StepDone { step } => self.mark(step, Mark::Done),
            Event::StepFailed { step, message } => self.mark(step, Mark::Failed(message)),
            Event::StepByHand { step } => self.mark(step, Mark::ByHand),
            Event::Note { message } => self.notes.push(message),
            Event::Output { step, line } => {
                if let Some(lines) = self.output.get_mut(step) {
                    lines.push(line);
                }
            }
            Event::Finished { ending } => {
                self.ending.get_or_insert(ending);
            }
        }
    }

    fn mark(&mut self, step: usize, mark: Mark) {
        let now = self.clock;
        if let (Some(slot), Some(span)) = (self.marks.get_mut(step), self.spans.get_mut(step)) {
            match mark {
                Mark::Started => span.from = Some(now),
                Mark::Done | Mark::ByHand | Mark::Failed(_) => span.to = Some(now),
                Mark::Waiting => {}
            }
            *slot = mark;
        }
    }

    /// How the run ended, with what was read back after it (Cloud's Home, this Mac) when it could
    /// be.
    pub fn ran<T>(&mut self, result: Result<T>) -> Option<T> {
        if result.is_ok() && matches!(self.prepare, Some(Mark::Started)) {
            self.prepare = Some(Mark::Done);
        }
        match (self.ending, result) {
            (ending, Ok(read)) => {
                self.over = Some(match ending {
                    Some(ending) => Over::Ended {
                        ending,
                        read_back: None,
                    },
                    None => Over::Silent,
                });
                Some(read)
            }
            (Some(ending), Err(error)) => {
                self.over = Some(Over::Ended {
                    ending,
                    read_back: Some(error.message),
                });
                None
            }
            (None, Err(error)) => {
                if matches!(self.prepare, Some(Mark::Started)) {
                    self.prepare = Some(Mark::Failed(error.message.clone()));
                }
                self.over = Some(if self.marks.iter().all(|m| matches!(m, Mark::Waiting)) {
                    Over::Refused(error.message)
                } else {
                    Over::Ended {
                        ending: Ending::Failed,
                        read_back: None,
                    }
                });
                None
            }
        }
    }

    // The view asked for, or the steps when it is the one already shown.
    fn show(&mut self, view: View) -> Said {
        self.view = if self.view == view { View::Steps } else { view };
        self.scroll = Scroll::default();
        Said::Nothing
    }

    /// What a key does. While the question to stop is open only `y`, `n` and Esc are heard.
    /// Otherwise the scroll keys move the rows, `?` opens the help, `d` and `l` switch the view
    /// and Esc leaves it; on the steps of a run that is over, Enter leaves a run that is done and
    /// `q` any, `r` plans again.
    pub fn key(&mut self, code: KeyCode, letter: Option<char>) -> Said {
        if self.over.is_none() && self.stop == Stop::Asking {
            return match (code, letter) {
                (_, Some('y')) => {
                    self.stop = Stop::Asked;
                    Said::Stop
                }
                (KeyCode::Esc, _) | (_, Some('n')) => {
                    self.stop = Stop::No;
                    Said::Nothing
                }
                _ => Said::Nothing,
            };
        }
        let total = run_body(self).len();
        if self.scroll.key(code, letter, total) {
            return Said::Nothing;
        }
        match (code, letter) {
            (_, Some('?')) => return Said::Help,
            (_, Some('d')) => return self.show(View::Details),
            (_, Some('l')) => return self.show(View::Output),
            (KeyCode::Esc, _) if self.view != View::Steps => return self.show(View::Steps),
            // The bar of a view names only the way back.
            _ if self.view != View::Steps => return Said::Nothing,
            _ => {}
        }
        let Some(over) = &self.over else {
            return Said::Nothing;
        };
        let done = matches!(
            over,
            Over::Ended {
                ending: Ending::Done,
                ..
            }
        );
        match letter {
            Some('q') => Said::Back,
            Some('r') if !done => Said::Again,
            _ if done && code == KeyCode::Enter => Said::Back,
            _ => Said::Nothing,
        }
    }
}
