//! The Local tab: this Mac's toolchain as the Mac holds it, the profiles picked from a list, and
//! what Local hears of its workers. Its plan and run are the pages Cloud's actions use.

use crossterm::event::KeyCode;
use drydock_core::types::Profile;

use crate::engine::{Mac, ThisMac};
use crate::toolchain_pin::date_of;

use super::draw::{TEXT_WIDTH, broken, rule, wrapped};
use super::draw_plan_run::indented;
use super::plan_run::{Asked, Kept, Review, Shown};
use super::{Msg, Page, Screen, Step, Tab};

/// The profiles of `Profile::ALL`, each on or off, and the one marked, for the Mac the list was
/// opened with: a read heard while it is open changes nothing of it.
pub struct Profiles {
    mac: Mac,
    on: Vec<bool>,
    at: usize,
}

/// What a key on the profile list comes to.
enum Picked {
    Nothing,
    Back,
    Plan(Mac),
}

impl Profiles {
    pub const BAR: &'static str = "Up/Down move   Space on/off   Enter plan   Esc back";

    // `base` is always on.
    fn new(this: &ThisMac) -> Profiles {
        let on = (Profile::ALL.iter())
            .map(|p| *p == Profile::Base || this.lists.profiles.contains(p))
            .collect();
        Profiles {
            mac: this.mac.clone(),
            on,
            at: 0,
        }
    }

    fn key(&mut self, code: KeyCode, letter: Option<char>) -> Picked {
        let last = Profile::ALL.len() - 1;
        match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => self.at = self.at.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.at = (self.at + 1).min(last),
            (_, Some(' ')) if Profile::ALL[self.at] != Profile::Base => {
                self.on[self.at] = !self.on[self.at];
            }
            (KeyCode::Esc, _) => return Picked::Back,
            (KeyCode::Enter, _) => {
                let marked = (Profile::ALL.iter().zip(&self.on))
                    .filter(|(p, on)| **on && **p != Profile::Base)
                    .map(|(p, _)| *p)
                    .collect();
                return Picked::Plan(Mac {
                    profiles: Some(marked),
                    ..self.mac.clone()
                });
            }
            _ => {}
        }
        Picked::Nothing
    }

    pub fn rows(&self) -> Vec<String> {
        let mut rows = vec![
            rule(),
            "  Space turns a profile on or off; Enter plans the toolchain with them.".to_owned(),
            String::new(),
        ];
        for (i, (profile, on)) in Profile::ALL.iter().zip(&self.on).enumerate() {
            let lead = if i == self.at { ">" } else { " " };
            let mark = if *on { "x" } else { " " };
            let note = if *profile == Profile::Base {
                "always on"
            } else {
                ""
            };
            let row = format!("{lead} [{mark}] {:<14}{note}", profile.as_str());
            rows.push(row.trim_end().to_owned());
        }
        rows
    }
}

// The width of a row's label, after its two spaces.
const LABEL: usize = 18;

// A row of Local and of a server's page: its label, then its value, wrapped under itself.
pub(super) fn row(label: &str, value: &str) -> Vec<String> {
    let width = TEXT_WIDTH - LABEL;
    (wrapped(&broken(value, width), width)
        .into_iter()
        .enumerate())
    .map(|(i, line)| format!("  {:<LABEL$}{line}", if i == 0 { label } else { "" }))
    .collect()
}

fn listed<T: std::fmt::Display>(items: &[T]) -> String {
    if items.is_empty() {
        return "none".to_owned();
    }
    (items.iter().map(T::to_string))
        .collect::<Vec<_>>()
        .join(", ")
}

// The rows of what the Mac holds; the ones of its toolchain only once a switch ended well. The
// profiles and packages are the file's: after a switch that failed, they are what it asked for.
fn mac_rows(this: &ThisMac) -> Vec<String> {
    let lists = &this.lists;
    let mut rows = Vec::new();
    match &this.installed {
        Some(installed) => {
            let at = match &installed.at {
                Some(at) => format!("installed {at}"),
                None => "installed".to_owned(),
            };
            let profiles: Vec<&str> = [Profile::Base]
                .iter()
                .chain(lists.profiles.iter().filter(|p| **p != Profile::Base))
                .map(|p| p.as_str())
                .collect();
            let versions = (installed.nixpkgs_date).map_or_else(|| "unknown".to_owned(), date_of);
            // Without the file the lists are only the default, not what the Mac was given.
            let (profiles, packages) = if this.recorded {
                (listed(&profiles), listed(&lists.packages))
            } else {
                ("not recorded yet".to_owned(), "not recorded yet".to_owned())
            };
            rows.extend(row("TOOLCHAIN", &at));
            rows.extend(row("profiles", &profiles));
            rows.extend(row("extra packages", &packages));
            rows.extend(row("versions", &versions));
        }
        None => rows.extend(row("TOOLCHAIN", "not installed")),
    }
    rows.push(String::new());
    rows.extend(row("GIT", this.git.as_deref().unwrap_or("not set")));
    // On once a switch has ended well and the file's lists have `private`; the address is
    // Tailscale's, which opening Local does not ask for.
    let ssh = match &this.installed {
        Some(_) if lists.profiles.contains(&Profile::Private) => format!(
            "on · Tailscale address, port {} · forwards: {}",
            lists.port.map_or(2222, u16::from),
            listed(&lists.forwards)
        ),
        _ => "off".to_owned(),
    };
    rows.extend(row("SSH SERVER", &ssh));
    rows
}

impl Screen {
    /// The rows of Local's own page: this Mac, or why it could not be read, and the note of the
    /// last refused plan.
    pub(super) fn local_rows(&self) -> Vec<String> {
        let mut rows = vec![rule()];
        match &self.this_mac {
            None => rows.push("  Reading this Mac …".to_owned()),
            Some(Ok(this)) => rows.extend(mac_rows(this)),
            Some(Err(why)) => {
                rows.push("  This Mac could not be read:".to_owned());
                rows.extend(indented(why));
            }
        }
        if let Some(note) = &self.mac_note {
            rows.push(String::new());
            rows.extend(indented(note));
        }
        rows
    }

    pub(super) fn local_bar(&self) -> &'static str {
        match &self.this_mac {
            Some(Ok(this)) if this.recorded => {
                "Tab cloud   u update toolchain   p profiles   q quit"
            }
            Some(Ok(_)) => "Tab cloud   p profiles   q quit",
            _ => "Tab cloud   q quit",
        }
    }

    // On Local nothing reaches Cloud's page: Tab goes back to it from Local's rows.
    pub(super) fn local_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let read = match &self.this_mac {
            Some(Ok(this)) => Some(this),
            _ => None,
        };
        match (&mut self.local, letter, read) {
            (Page::Local, _, _) if code == KeyCode::Tab => {
                self.tab = Tab::Cloud;
                Step::Stay
            }
            (Page::Local, Some('q'), _) => Step::Quit,
            (Page::Local, Some('u'), Some(this)) if this.recorded => {
                self.plan_mac(this.mac.clone())
            }
            (Page::Local, Some('p'), Some(this)) => {
                self.local = Page::Profiles(Profiles::new(this));
                Step::Stay
            }
            (Page::Profiles(list), _, _) => match list.key(code, letter) {
                Picked::Nothing => Step::Stay,
                Picked::Back => {
                    self.local = Page::Local;
                    Step::Stay
                }
                Picked::Plan(mac) => self.plan_mac(mac),
            },
            (Page::Review(_) | Page::Run(_), _, _) => self.plan_run_key(code, letter),
            _ => Step::Stay,
        }
    }

    fn plan_mac(&mut self, mac: Mac) -> Step {
        self.mac_note = None;
        let asked = Asked::Mac(mac);
        let step = asked.plan_step();
        self.local = Page::Review(Box::new(Review::new(Kept::Home, asked)));
        step
    }

    /// What Local hears of its workers, on either tab; the message back when it is not Local's.
    /// A tick goes on to Cloud's page too.
    pub(super) fn local_on(&mut self, msg: Msg) -> Option<Msg> {
        match (&mut self.local, msg) {
            // The note of a refused plan stays until Local opens again or a plan is asked: a read
            // asked before the plan may come after its refusal.
            (_, Msg::MacRead(read)) => self.this_mac = Some(read.map_err(|e| e.message)),
            (Page::Review(review), Msg::MacPlanned(planned)) if review.shown.is_none() => {
                match planned {
                    Ok(plan) => review.shown = Some(Shown { plan }),
                    Err(error) => {
                        self.local = Page::Local;
                        self.mac_note =
                            Some(format!("The plan could not be made: {}", error.message));
                    }
                }
            }
            (Page::Run(run), Msg::Progress(event)) if run.over.is_none() => run.event(event),
            (Page::Run(run), Msg::MacRan(ran)) if run.over.is_none() => {
                if let Some(this) = run.ran(ran) {
                    self.this_mac = Some(Ok(this));
                }
            }
            (Page::Run(run), Msg::Tick(elapsed)) => {
                run.tick(elapsed);
                return Some(Msg::Tick(elapsed));
            }
            (_, msg) => return Some(msg),
        }
        None
    }
}
