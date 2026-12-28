//! The page of one server, opened with Enter on its row of Cloud: what the list has no room for.
//! It is a view over Cloud's Home, so whatever goes back to Home while it is open comes back to
//! it; each key that brings it into view reads again what the server says of itself and its toolchain.

use crossterm::event::KeyCode;
use drydock_core::paths::ADMIN_USER;
use drydock_core::system::{Stage, SystemStatus, UbuntuStage};
use drydock_core::types::{DeployKey, ServerName};

use crate::engine::Action;
use crate::engine::toolchain::words;
use crate::toolchain_pin::date_of;

use super::draw::{TEXT_WIDTH, broken, kind_word, right_aligned, rule, table_row, wrapped};
use super::local::{Profiles, Purpose, row};
use super::plan_run::{Asked, Kept};
use super::scroll::Scroll;
use super::{Msg, Page, Screen, Step, Tab, Toolchain};

/// What the read of a server logs in to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerLogin {
    /// The number of this read, which its answer carries: only the last one asked is heard.
    pub read: u64,
    pub server: ServerName,
    /// `<name>.<tailnet>`.
    pub host: String,
    /// The host key the server's record holds.
    pub host_key: Option<DeployKey>,
}

/// What one read of a server found.
#[derive(Debug, Clone)]
pub struct ServerAnswer {
    pub toolchain: Toolchain,
    /// What it says of itself as a machine; `None` when its drydock-server is too old to say.
    pub system: Option<SystemStatus>,
}

enum Read {
    Reading,
    Unreachable,
    Done(Box<ServerAnswer>),
}

pub(super) struct ServerPage {
    name: ServerName,
    read: Read,
    /// The number of the last read asked for the page; 0 before any.
    asked: u64,
    scroll: Scroll,
}

// The packages that ask for a restart which the page names, before it counts the rest.
const NAMED: usize = 3;

impl ServerPage {
    /// Whether the page's read gives `p` something to act on: the server answered, and what it
    /// holds of its lists is valid.
    fn has_lists(&self) -> bool {
        matches!(&self.read, Read::Done(read) if read.toolchain.usable())
    }

    /// Whether the server answered and could be restarted: not while it updates itself.
    fn may_restart(&self) -> bool {
        matches!(&self.read, Read::Done(read) if !read.system.as_ref().is_some_and(updates_itself))
    }

    fn bar(&self) -> String {
        let keys = [
            ("Esc back", true),
            ("a add app", true),
            ("u update", true),
            ("R restart", self.may_restart()),
            ("p profiles", self.has_lists()),
            ("D destroy", true),
            ("q quit", true),
        ];
        let named: Vec<&str> = (keys.iter().filter(|(_, acts)| *acts))
            .map(|(key, _)| *key)
            .collect();
        named.join("   ")
    }
}

fn updates_itself(system: &SystemStatus) -> bool {
    (system.tailscale.as_ref()).is_some_and(|step| !step.stage.ended())
}

// The block of the machine itself: whether it needs a restart, its Tailscale, and what keeps
// Ubuntu's packages from being updated.
fn system_rows(name: &ServerName, system: Option<&SystemStatus>) -> Vec<String> {
    let Some(system) = system else {
        return row(
            "SYSTEM",
            "not known yet. Press u to update this server first",
        );
    };
    let head = if updates_itself(system) {
        "updating now. Press u to follow it".to_owned()
    } else if system.restart.due {
        let asking = &system.restart.packages;
        let named = words(asking.iter().take(NAMED).map(String::as_str));
        match (asking.len(), asking.len().saturating_sub(NAMED)) {
            (0, _) => "needs a restart".to_owned(),
            (_, 0) => format!("needs a restart ({named})"),
            (_, more) => format!("needs a restart ({named} and {more} more)"),
        }
    } else {
        "no restart needed".to_owned()
    };
    let mut rows = row("SYSTEM", &head);
    let mut tailscale = (system.tailscale_version.clone()).unwrap_or_else(|| "unknown".to_owned());
    if let Some(step) = &system.tailscale {
        let to = &step.to;
        let why = step.why.as_deref().unwrap_or_default();
        // The reason names the version again when it is about that one.
        let why = (why.strip_prefix(&format!("Tailscale {to} ")))
            .map_or_else(|| why.to_owned(), |rest| format!("it {rest}"));
        match step.stage {
            Stage::Restored => {
                tailscale = format!("{tailscale}. The update to {to} was undone: {why}");
            }
            Stage::Failed => {
                tailscale = format!("{tailscale}. The update to {to} failed: {why}");
            }
            _ => {}
        }
    }
    rows.extend(row("tailscale", &tailscale));
    if !system.unmet.is_empty() {
        let names = words(system.unmet.iter().map(String::as_str));
        let needs = match system.unmet.len() {
            1 => "it needs",
            _ => "they need",
        };
        rows.extend(row(
            "updates",
            &format!(
                "blocked by {names}, and so are Ubuntu's daily security updates: something {needs} is missing. Press u to repair it. If that fails, run on {name}: sudo apt-get remove {}",
                system.unmet.join(" ")
            ),
        ));
    } else if let Some(step) = &system.ubuntu
        && step.stage == UbuntuStage::Failed
    {
        let why = step.why.as_deref().unwrap_or_default();
        rows.extend(row("updates", &format!("the last one failed: {why}")));
    }
    rows
}

impl Screen {
    /// Whether Cloud shows the server page.
    pub(super) fn server_shown(&self) -> bool {
        self.tab == Tab::Cloud && matches!(self.page, Page::Home) && self.opened.is_some()
    }

    /// Opens the page of the marked server; the mark is held on it while the page is open.
    pub(super) fn open_server(&mut self, name: ServerName) {
        self.hold_mark();
        self.opened = Some(ServerPage {
            name,
            read: Read::Reading,
            asked: 0,
            scroll: Scroll::default(),
        });
    }

    /// The page closes once Home holds no server of its name: a destroy, or a reload.
    pub(super) fn close_gone(&mut self) {
        if let Some(page) = &self.opened
            && !self
                .home
                .servers
                .iter()
                .any(|s| s.name == page.name.as_str())
        {
            self.opened = None;
        }
    }

    /// A new read of the open server; with no tailnet known there is nothing to log in to.
    pub(super) fn read_server(&mut self) -> Step {
        let Some(page) = &mut self.opened else {
            return Step::Stay;
        };
        let (Some(tailnet), Some(row)) = (
            &self.home.tailnet,
            (self.home.servers.iter()).find(|s| s.name == page.name.as_str()),
        ) else {
            page.read = Read::Unreachable;
            return Step::Stay;
        };
        page.read = Read::Reading;
        self.server_reads += 1;
        page.asked = self.server_reads;
        Step::ReadServer(ServerLogin {
            read: page.asked,
            server: page.name.clone(),
            host: format!("{}.{tailnet}", page.name),
            host_key: row.host_key.clone(),
        })
    }

    /// The keys of the bar; `a`, `u` and `D` are the server row's, on which the mark is held. `u`
    /// needs no answer of the server: its plan says what it could not look at.
    pub(super) fn server_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        match (code, letter) {
            (KeyCode::Esc, _) => {
                self.opened = None;
                Step::Stay
            }
            (_, Some('q')) => Step::Quit,
            (_, Some('p')) if !self.opened.as_ref().is_some_and(ServerPage::has_lists) => {
                Step::Stay
            }
            (_, Some('R')) => {
                let Some(page) = self.opened.as_ref().filter(|page| page.may_restart()) else {
                    return Step::Stay;
                };
                let action = Action::Restart {
                    name: page.name.clone(),
                };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            (_, Some('p')) => {
                if let Some(page) = &self.opened
                    && let Read::Done(read) = &page.read
                {
                    let purpose = Purpose::Server(page.name.clone());
                    self.page = Page::Profiles(Profiles::new(purpose, read.toolchain.held()));
                }
                Step::Stay
            }
            (_, Some('a' | 'u' | 'D')) => self.home_key(code, letter),
            _ => {
                let total = self.server_body().len();
                if let Some(page) = &mut self.opened {
                    page.scroll.key(code, letter, total);
                }
                Step::Stay
            }
        }
    }

    /// The answer of the last read asked for the open page is heard; any other message goes on.
    pub(super) fn server_on(&mut self, msg: Msg) -> Option<Msg> {
        let Msg::ServerRead(asked, read) = msg else {
            return Some(msg);
        };
        if let Some(page) = self.opened.as_mut().filter(|page| page.asked == asked) {
            page.read = match read {
                Ok(found) => Read::Done(Box::new(found)),
                Err(_) => Read::Unreachable,
            };
        }
        None
    }

    /// The header, the rows and the bar of the open page.
    pub(super) fn server_page(&self) -> Option<(String, Vec<String>, String)> {
        let page = self.opened.as_ref()?;
        let header = right_aligned(" drydock ─ cloud server", page.name.as_str());
        let mut rows = vec![rule()];
        rows.extend(page.scroll.window(self.server_body(), true));
        Some((header, rows, page.bar()))
    }

    // What the page holds under its rule, before it is scrolled.
    fn server_body(&self) -> Vec<String> {
        let Some(page) = &self.opened else {
            return Vec::new();
        };
        let Some(server) = (self.home.servers.iter()).find(|s| s.name == page.name.as_str()) else {
            return Vec::new();
        };
        let volume = (self.home.volumes.iter())
            .find(|v| v.server.as_deref() == Some(server.name.as_str()))
            .map_or("none".to_owned(), |v| {
                format!("{} · {} GB · {}", v.name, v.size_gb, kind_word(v.kind))
            });
        let mut rows = Vec::new();
        rows.extend(row(
            "MACHINE",
            &format!("{} · {}", server.region, server.size),
        ));
        rows.extend(row("login", &format!("ssh {ADMIN_USER}@{}", server.name)));
        rows.extend(row("volume", &volume));
        rows.push(String::new());
        rows.extend(match &page.read {
            Read::Reading => row("SYSTEM", "reading …"),
            Read::Unreachable => row("SYSTEM", "could not be reached"),
            Read::Done(read) => system_rows(&page.name, read.system.as_ref()),
        });
        rows.push(String::new());
        let (head, versions, profiles, packages) = match &page.read {
            Read::Reading => {
                let said = "reading …".to_owned();
                (said.clone(), Some(said.clone()), said.clone(), said)
            }
            Read::Unreachable => {
                let said = "could not be reached".to_owned();
                (said.clone(), Some(said.clone()), said.clone(), said)
            }
            Read::Done(read) => {
                let toolchain = &read.toolchain;
                let (profiles, packages) = toolchain.lists_words();
                match &toolchain.installed {
                    None => ("not installed".to_owned(), None, profiles, packages),
                    Some(installed) => (
                        installed
                            .at
                            .as_ref()
                            .map_or_else(|| "installed".to_owned(), |at| format!("installed {at}")),
                        Some(
                            (installed.nixpkgs_date).map_or_else(|| "unknown".to_owned(), date_of),
                        ),
                        profiles,
                        packages,
                    ),
                }
            }
        };
        rows.extend(row("TOOLCHAIN", &head));
        rows.extend(row("profiles", &profiles));
        rows.extend(row("extra packages", &packages));
        if let Some(versions) = versions {
            rows.extend(row("versions", &versions));
        }
        rows.push(String::new());
        rows.push(table_row("APPS", "ADDRESS", "PORT", ""));
        if server.apps.is_empty() {
            rows.push("  No apps yet.".to_owned());
        }
        for app in &server.apps {
            rows.push(table_row(
                &app.name,
                &app.address,
                &app.port.to_string(),
                "",
            ));
        }
        if let Some(note) = &self.home.note {
            rows.push(String::new());
            let lines = wrapped(&broken(note, TEXT_WIDTH), TEXT_WIDTH);
            rows.extend(lines.iter().map(|line| format!("  {line}")));
        }
        rows
    }
}
