//! The Local tab: this Mac's toolchain as the Mac holds it, the profiles picked from a list, the
//! address of its sshd typed on a page, and what Local hears of its workers. Its plan and run are
//! the pages Cloud's actions use.

use crossterm::event::KeyCode;
use drydock_core::types::{Profile, ServerName};

use crate::engine::{Action, Mac, ThisMac};
use crate::toolchain_pin::date_of;

use super::address_page::Heard;
use super::draw::{TEXT_WIDTH, broken, right_aligned, rule, wrapped};
use super::draw_plan_run::indented;
use super::new_server::NewServer;
use super::plan_run::{Asked, Kept, Review, Shown};
use super::{AddressPage, ChoiceList, Msg, Page, Screen, Step, Tab};

/// What a profile list is for, and what it is told to give back to.
pub enum Purpose {
    /// The toolchain of this Mac, as the Mac was read when the list opened: a read heard while it
    /// is open changes nothing of it.
    Mac(Mac),
    /// The toolchain of a server's page.
    Server(ServerName),
    /// The new-server form, kept behind the list.
    New(Box<NewServer>),
}

/// The profiles of `Profile::ALL`, each on or off, and the one marked.
pub struct Profiles {
    purpose: Purpose,
    on: Vec<bool>,
    at: usize,
}

/// What a key on the profile list comes to.
enum Picked {
    Nothing,
    Back,
    /// The marked profiles, but those that are always on.
    Chosen(Vec<Profile>),
}

impl Profiles {
    // `held` are the profiles the list opens with marked, besides those that are always on.
    pub fn new(purpose: Purpose, held: &[Profile]) -> Profiles {
        let mut list = Profiles {
            purpose,
            on: Vec::new(),
            at: 0,
        };
        let on = (Profile::ALL.iter())
            .map(|p| list.fixed(*p) || held.contains(p))
            .collect();
        list.on = on;
        list
    }

    // `base` is always on; so is `private`, on a server.
    fn fixed(&self, profile: Profile) -> bool {
        profile == Profile::Base
            || (profile == Profile::Private && !matches!(self.purpose, Purpose::Mac(_)))
    }

    pub fn header(&self) -> String {
        let thing = match &self.purpose {
            Purpose::Mac(_) => "this Mac",
            Purpose::Server(name) => name.as_str(),
            Purpose::New(_) => "new server",
        };
        right_aligned(" drydock ─ profiles", thing)
    }

    pub fn bar(&self) -> &'static str {
        match self.purpose {
            Purpose::New(_) => "Up/Down move   Space on/off   Enter keep   Esc back",
            _ => "Up/Down move   Space on/off   Enter plan   Esc back",
        }
    }

    fn key(&mut self, code: KeyCode, letter: Option<char>) -> Picked {
        let last = Profile::ALL.len() - 1;
        match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => self.at = self.at.saturating_sub(1),
            (KeyCode::Down, _) | (_, Some('j')) => self.at = (self.at + 1).min(last),
            (_, Some(' ')) if !self.fixed(Profile::ALL[self.at]) => {
                self.on[self.at] = !self.on[self.at];
            }
            (KeyCode::Esc, _) => return Picked::Back,
            (KeyCode::Enter, _) => {
                let marked = (Profile::ALL.iter().zip(&self.on))
                    .filter(|(p, on)| **on && !self.fixed(**p))
                    .map(|(p, _)| *p)
                    .collect();
                return Picked::Chosen(marked);
            }
            _ => {}
        }
        Picked::Nothing
    }

    pub fn rows(&self) -> Vec<String> {
        let enter = match self.purpose {
            Purpose::New(_) => "keeps them for the new server",
            _ => "plans the toolchain with them",
        };
        let mut rows = vec![
            rule(),
            format!("  Space turns a profile on or off; Enter {enter}."),
            String::new(),
        ];
        for (i, (profile, on)) in Profile::ALL.iter().zip(&self.on).enumerate() {
            let lead = if i == self.at { ">" } else { " " };
            let mark = if *on { "x" } else { " " };
            let note = if self.fixed(*profile) {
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
    // On once a switch has ended well and the file's lists have `private`; without an address in
    // the file the address is Tailscale's, which opening Local does not ask for.
    let ssh = match &this.installed {
        Some(_) if lists.profiles.contains(&Profile::Private) => format!(
            "on · {}, port {} · forwards: this Mac{}",
            lists
                .address
                .map_or_else(|| "Tailscale address".to_owned(), |a| a.to_string()),
            lists.port.map_or(2222, u16::from),
            (lists.forwards.iter()).fold(String::new(), |all, f| format!("{all}, {f}"))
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
                "Tab cloud   u update toolchain   p profiles   a address   q quit"
            }
            Some(Ok(_)) => "Tab cloud   p profiles   a address   q quit",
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
                let purpose = Purpose::Mac(this.mac.clone());
                self.local = Page::Profiles(Profiles::new(purpose, &this.lists.profiles));
                Step::Stay
            }
            (Page::Local, Some('a'), Some(this)) => {
                self.local = Page::Address(AddressPage::new(this.mac.clone(), this.lists.address));
                Step::Stay
            }
            (Page::Profiles(_), _, _) => self.profiles_key(code, letter),
            (Page::Address(_), _, _) => self.address_key(code, letter),
            (Page::AddressList(_), _, _) => self.address_list_key(code, letter),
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

    // A key on the address page: Esc goes back to Local as it was, Space on its choice opens the
    // list, and Enter plans this Mac with what was chosen, unless that is refused.
    fn address_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let Page::Address(page) = &mut self.local else {
            return Step::Stay;
        };
        match page.key(code, letter) {
            Heard::Nothing => {}
            Heard::Back => self.local = Page::Local,
            Heard::List => {
                if let Page::Address(page) = std::mem::replace(&mut self.local, Page::Local) {
                    self.local = Page::AddressList(Box::new(ChoiceList::new(page)));
                }
            }
            Heard::Plan(mac) => return self.plan_mac(mac),
        }
        Step::Stay
    }

    // A key on the choice of the address page: the list ends with a choice made or without one,
    // and the page comes back.
    fn address_list_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let Page::AddressList(list) = &mut self.local else {
            return Step::Stay;
        };
        if list.key(code, letter)
            && let Page::AddressList(list) = std::mem::replace(&mut self.local, Page::Local)
        {
            self.local = Page::Address(list.form);
        }
        Step::Stay
    }

    // A key on the profile list of either tab: it ends with the marks given to what the list was
    // opened for, or goes back to what it was opened from.
    pub(super) fn profiles_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let Page::Profiles(list) = self.shown_mut() else {
            return Step::Stay;
        };
        let picked = list.key(code, letter);
        if matches!(picked, Picked::Nothing) {
            return Step::Stay;
        }
        let back = match self.tab {
            Tab::Cloud => Page::Home,
            Tab::Local => Page::Local,
        };
        let Page::Profiles(list) = std::mem::replace(self.shown_mut(), back) else {
            return Step::Stay;
        };
        match (list.purpose, picked) {
            (Purpose::New(form), Picked::Back) => {
                self.page = Page::New(*form);
                Step::Stay
            }
            (Purpose::New(mut form), Picked::Chosen(profiles)) => {
                form.profiles = Some(profiles);
                self.page = Page::New(*form);
                Step::Stay
            }
            (Purpose::Mac(mac), Picked::Chosen(profiles)) => self.plan_mac(Mac {
                profiles: Some(profiles),
                ..mac
            }),
            (Purpose::Server(server), Picked::Chosen(profiles)) => {
                let action = Action::Toolchain {
                    server,
                    profiles: Some(profiles),
                    packages: None,
                };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            _ => Step::Stay,
        }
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
