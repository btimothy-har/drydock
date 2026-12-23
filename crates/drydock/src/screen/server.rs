//! The page of one server, opened with Enter on its row of Cloud: what the list has no room for.
//! It is a view over Cloud's Home, so whatever goes back to Home while it is open comes back to
//! it; each key that brings it into view reads the server's toolchain again.

use crossterm::event::KeyCode;
use drydock_core::paths::ADMIN_USER;
use drydock_core::types::{DeployKey, ServerName};

use crate::toolchain_pin::date_of;

use super::draw::{TEXT_WIDTH, broken, kind_word, right_aligned, rule, table_row, wrapped};
use super::local::{Profiles, Purpose, row};
use super::scroll::Scroll;
use super::{Msg, Page, Screen, Step, Tab, Toolchain};

/// What the read of a server's toolchain logs in to.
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

enum Read {
    Reading,
    Unreachable,
    Done(Toolchain),
}

pub(super) struct ServerPage {
    name: ServerName,
    read: Read,
    /// The number of the last read asked for the page; 0 before any.
    asked: u64,
    scroll: Scroll,
}

const BAR: &str = "Esc back   a add app   u update toolchain   p profiles   D destroy   q quit";
// While the server's lists are not known, or not valid, `u` and `p` do nothing.
const BAR_UNREAD: &str = "Esc back   a add app   D destroy   q quit";

impl ServerPage {
    /// Whether the page's read gives `u` and `p` something to act on: the server answered, and
    /// what it holds of its lists is valid.
    fn actable(&self) -> bool {
        matches!(&self.read, Read::Done(read) if read.usable())
    }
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

    /// The keys of the bar; `a`, `u` and `D` are the server row's, on which the mark is held.
    pub(super) fn server_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        match (code, letter) {
            (KeyCode::Esc, _) => {
                self.opened = None;
                Step::Stay
            }
            (_, Some('q')) => Step::Quit,
            (_, Some('p' | 'u')) if !self.opened.as_ref().is_some_and(ServerPage::actable) => {
                Step::Stay
            }
            (_, Some('p')) => {
                if let Some(page) = &self.opened
                    && let Read::Done(read) = &page.read
                {
                    let purpose = Purpose::Server(page.name.clone());
                    self.page = Page::Profiles(Profiles::new(purpose, read.held()));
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
                Ok(found) => Read::Done(found),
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
        let bar = match page.actable() {
            true => BAR,
            false => BAR_UNREAD,
        };
        Some((header, rows, bar.to_owned()))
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
                let (profiles, packages) = read.lists_words();
                match &read.installed {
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
