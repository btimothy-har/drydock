//! `Toolchain`, and the toolchain row of a new server. The toolchain is switched as `admin`, over
//! the login every server action uses: the tree this program carries goes on standard input with
//! the server's lists in place of its `machine/values.json` and the chosen pin in place of its
//! lock, and the switch leaves a marker that names both. The lists are kept on the server, in
//! admin's `~/.config/drydock/toolchain.json`, never in 1Password. A plan reads them with the
//! marker and the lock beside it, reads main's lock, and says whether the switch would install,
//! change or leave the toolchain, and from which day's packages; a run writes the server's lists
//! first, then, with the profile `identity`, sets git's name and email in admin's `~/.gitconfig`,
//! then switches. The values, the switch row and `wanted` are shared with `drydock toolchain
//! --local`.

use std::net::IpAddr;

use drydock_core::error::{Error, Result};
use drydock_core::paths::ADMIN_USER;
use drydock_core::process::toolchain_marker;
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{CommitSha, Forward, Package, Profile, ServerName, Sha256, SshPort};
use serde::Serialize;

use super::app::run::{Course, refuse_unless_shown};
use super::event::{Ending, Event};
use super::git::GitIdentity;
use super::plan::{Account, Plan, Step, TOOLCHAIN, Verb};
use super::{Action, Engine, Prepared};
use crate::model::{LISTS_FILE, ServerFile, ServerLists, Settings, unique};
use crate::remote::{Held, HeldLists, MarkerAndLists, Remote};
use crate::server_tree::{File, tar_of};
use crate::ssh::Login;
use crate::toolchain_pin::{Chosen, Pin, date, date_of};
use crate::toolchain_tree;

const VALUES: &str = "machine/values.json";

/// The profiles the server's toolchain is switched to: `base` and `private`, then the lists'.
/// `private` adds nothing on Linux. It stays in what a server is sent, so that an older drydock
/// and this one find the same toolchain there unchanged; nothing a person reads names it.
pub(super) fn switched_profiles(lists: &ServerLists) -> Vec<Profile> {
    unique(&[&[Profile::Base, Profile::Private][..], &lists.profiles].concat())
}

/// The lists an action switches to: those it gives in place of `held`; one not given keeps
/// `held`'s.
pub(super) fn listed(held: &ServerLists, action: &Action) -> ServerLists {
    let mut lists = held.clone();
    if let Action::New {
        profiles, packages, ..
    }
    | Action::Toolchain {
        profiles, packages, ..
    } = action
    {
        if let Some(given) = profiles {
            lists.profiles = ServerLists::kept_profiles(given);
        }
        if let Some(given) = packages {
            lists.packages = unique(given);
        }
    }
    lists
}

/// A list as a row says it.
pub(crate) fn words<'w>(list: impl IntoIterator<Item = &'w str>) -> String {
    list.into_iter().collect::<Vec<_>>().join(", ")
}

/// What a switch of a server's toolchain is run with: the lists written there, what it is switched
/// to, and git's name and email with the profile `identity`.
pub(super) struct Switch {
    lists: ServerLists,
    wanted: Wanted,
    git: Option<GitIdentity>,
}

// What the toolchain is switched to: the profiles, the values and the pin of the tree, why the
// pin is not main's when it is not, and the names the marker holds once the switch ended well.
pub(super) struct Wanted {
    /// Those a row names.
    profiles: Vec<Profile>,
    values_json: Vec<u8>,
    pin: Pin,
    note: Option<String>,
    tree: CommitSha,
    values: Sha256,
}

impl Wanted {
    pub(super) fn marker(&self) -> String {
        toolchain_marker(&self.tree, &self.values)
    }

    fn target(&self) -> String {
        format!(
            "{TOOLCHAIN}{} · versions from {}",
            words(self.profiles.iter().map(|p| p.as_str())),
            date_of(self.pin.date)
        )
    }

    /// The tree with the pin as its lock and these values as its `machine/values.json`.
    pub(super) fn files(&self) -> Vec<File<'_>> {
        toolchain_tree::with_lock(&self.pin.bytes)
            .into_iter()
            .map(|file| File {
                bytes: if file.path == VALUES {
                    &self.values_json
                } else {
                    file.bytes
                },
                ..file
            })
            .collect()
    }

    // The tar the switch is sent.
    fn tar(&self) -> Result<Vec<u8>> {
        tar_of(&self.files())
    }
}

// `machine/values.json`, as the tree's flake reads it. `identity` is no profile of the tree: git's
// name and email are set apart from it.
#[derive(Serialize)]
struct Values<'a> {
    version: u32,
    user: &'a str,
    home: &'a str,
    profiles: &'a [Profile],
    packages: &'a [Package],
    private: Option<&'a Private>,
}

/// What the profile `private` gives the Mac's own sshd: the address it listens on, the one the
/// Mac's file gives, else the one Tailscale gave this Mac.
/// A port not set is left to the profile, which owns its default.
#[derive(Serialize)]
pub(super) struct Private {
    pub(super) address: IpAddr,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(super) port: Option<SshPort>,
    pub(super) forwards: Vec<Forward>,
}

/// The account a toolchain is switched for, and what only a Mac has: the address of the profile
/// `private`.
pub(super) struct Machine<'a> {
    pub(super) user: &'a str,
    pub(super) home: &'a str,
    pub(super) private: Option<Private>,
}

pub(super) fn row(account: Account, verb: Verb, target: String) -> Step {
    Step {
        account,
        verb,
        target,
        undo: None,
        footnote: None,
        server: None,
    }
}

impl<'a> Engine<'a> {
    /// The toolchain row of a new server's plan, switching to `lists`. The plan logs in nowhere.
    pub(super) fn toolchain_row(&self, lists: &ServerLists) -> Result<Step> {
        let chosen = self.main_pin.chosen(self.runner, None)?;
        let wanted = server_wanted(lists, chosen)?;
        Ok(switch_row(Account::Server, &Held::default(), &wanted))
    }

    /// The toolchain of a new server, over a login that trusts the host key the check before it
    /// recorded: the lists its run gives are written, then switched to. Nothing is sent when the
    /// server holds a toolchain a switch left, and the note says so.
    pub(super) fn switch_new_server(&self, p: &Prepared, action: &Action) -> Result<Vec<String>> {
        let name = action.name();
        let login = self.admin_login(p, name)?;
        let remote = Remote::new(&login);
        if !remote.read_marker_and_lists()?.held.marker.is_empty() {
            return Ok(vec![format!(
                "{name} already holds a toolchain: it is left as it is; drydock toolchain {name} changes it"
            )]);
        }
        let lists = listed(&ServerLists::default(), action);
        let chosen = self.main_pin.chosen(self.runner, None)?;
        let wanted = server_wanted(&lists, chosen)?;
        remote
            .put_toolchain_lists(&lists)
            .and_then(|()| remote.apply_toolchain(wanted.tar()?, &wanted.tree, &wanted.values))
            .map_err(|e| {
                Error::failure(format!(
                    "{}; run the same server new again, with the same flags, to finish it",
                    e.message
                ))
            })
    }

    /// Sets git's name and email of the shown plan in admin's `~/.gitconfig` on a new server,
    /// unless the server holds a toolchain a switch left: a new leaves that toolchain as it is.
    pub(super) fn record_git_on_new_server(
        &self,
        p: &Prepared,
        name: &ServerName,
        git: &GitIdentity,
    ) -> Result<()> {
        let login = self.admin_login(p, name)?;
        let remote = Remote::new(&login);
        if !remote.read_marker_and_lists()?.held.marker.is_empty() {
            return Ok(());
        }
        git.set_on_server(self.runner, &remote, &self.git_scratch())
    }

    /// The server's lists are written first, so a switch that fails or is stopped leaves them
    /// there, and the same command finishes it.
    pub(super) fn run_toolchain(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let server = action.name();
        let lock = self.workdir.lock()?;
        let p = self.prepare(&lock, action)?;
        let (plan, login, switch) = self.toolchain_plan(&p, action)?;
        refuse_unless_shown(&p, Some(&plan), shown)?;
        let mut c = Course::new(emit, stop);
        self.switch_the_toolchain(server, &login, &switch, &plan.steps, 0, &mut c);
        Ok(c.finish())
    }

    /// Runs the `steps` of a toolchain's plan, the first of which is row `first` of the plan
    /// shown, until one fails or a stop is asked for.
    pub(super) fn switch_the_toolchain(
        &self,
        server: &ServerName,
        login: &Login,
        switch: &Switch,
        steps: &[Step],
        first: usize,
        c: &mut Course,
    ) {
        let Switch { lists, wanted, git } = switch;
        for (n, step) in steps.iter().enumerate() {
            let at = first + n;
            if c.stopped() {
                return;
            }
            let mut warnings = Vec::new();
            let mut went = false;
            c.step(at, || {
                let done = match (step.verb, git) {
                    (_, Some(git)) if step.records_git() => {
                        git.set_on_server(self.runner, &Remote::new(login), &self.git_scratch())
                    }
                    (Verb::Record, _) => Remote::new(login).put_toolchain_lists(lists),
                    (Verb::Check, _) => Ok(()),
                    _ => Remote::new(login)
                        .apply_toolchain(wanted.tar()?, &wanted.tree, &wanted.values)
                        .map(|said| warnings = said),
                };
                went = done.is_ok();
                done
            });
            for message in warnings {
                c.emit(Event::Note { message });
            }
            if !went && step.verb != Verb::Record && !lists.packages.is_empty() {
                c.emit(Event::Note {
                    message: format!(
                        r#"{server} holds the packages {}, and a name the server does not know fails the switch: give the right ones with drydock toolchain {server} --package <name>, or edit "packages" in {LISTS_FILE} on {server}"#,
                        words(lists.packages.iter().map(|p| p.as_str()))
                    ),
                });
            }
            if !went {
                return;
            }
        }
    }

    /// The plan, with the login its run goes over and what the run is given. The server's lists
    /// are read with its marker: a server that does not answer gives no plan.
    pub(super) fn toolchain_plan(
        &self,
        p: &Prepared,
        action: &Action,
    ) -> Result<(Plan, Login<'a>, Switch)> {
        let server = action.name();
        let login = self.admin_login(p, server)?;
        let MarkerAndLists { held, lists: found } = Remote::new(&login).read_marker_and_lists()?;
        let (kept, recorded) = match found {
            HeldLists::Recorded(lists) => (lists, true),
            HeldLists::Installed(lists) => (lists, false),
            HeldLists::Absent => (ServerLists::default(), false),
            HeldLists::Invalid(message) => return Err(Error::failure(message)),
        };
        let lists = listed(&kept, action);
        let git = GitIdentity::of(self.runner, &switched_profiles(&lists))?;
        let chosen = self.main_pin.chosen(self.runner, held.lock.as_deref())?;
        let wanted = server_wanted(&lists, chosen)?;
        let mut steps = Vec::new();
        if !recorded || kept != lists {
            steps.push(row(
                Account::Server,
                Verb::Record,
                format!("lists: {LISTS_FILE}"),
            ));
        }
        steps.extend(git.as_ref().map(|git| git.row(Account::Server)));
        steps.push(switch_row(Account::Server, &held, &wanted));
        let title = format!("Toolchain of server {server}");
        Ok((Plan { title, steps }, login, Switch { lists, wanted, git }))
    }

    pub(super) fn admin_login(&self, p: &Prepared, server: &ServerName) -> Result<Login<'a>> {
        self.login_to(&p.settings, server, &p.record)
    }

    pub(super) fn login_to(
        &self,
        settings: &Settings,
        server: &ServerName,
        record: &ServerFile,
    ) -> Result<Login<'a>> {
        let host = format!("{server}.{}", settings.tailnet);
        Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            record.host_key.as_ref(),
            self.app_window,
        )
    }
}

// The first 8 hex digits of the SHA-256 of a marker: one short name that moves with the tree (and
// so with the pin) and with the values.
fn short(marker: &str) -> String {
    sha256_hex(marker.as_bytes())[..8].to_owned()
}

/// The row of the switch on `account`: install where no switch ended well, unchanged where the
/// marker is the one this switch leaves, else a change from the marker held to the one it leaves,
/// and from the day of the packages `held` when that is another day. It says why the pin is not
/// main's when it is not.
pub(super) fn switch_row(account: Account, held: &Held, wanted: &Wanted) -> Step {
    let mut said = Vec::new();
    let verb = if held.marker == wanted.marker() {
        said.push("unchanged".to_owned());
        Verb::Check
    } else if held.marker.is_empty() {
        Verb::Install
    } else {
        said.push(format!(
            "{} → {}",
            short(&held.marker),
            short(&wanted.marker())
        ));
        let was = (held.lock.as_deref()).and_then(date).map(date_of);
        if let Some(was) = was.filter(|was| *was != date_of(wanted.pin.date)) {
            said.push(format!("was {was}"));
        }
        Verb::Change
    };
    said.extend(wanted.note.clone());
    let target = match said.as_slice() {
        [] => wanted.target(),
        _ => format!("{} ({})", wanted.target(), said.join("; ")),
    };
    row(account, verb, target)
}

// A server's toolchain is admin's, which has Tailscale from its first boot.
fn server_wanted(lists: &ServerLists, chosen: Chosen) -> Result<Wanted> {
    let home = format!("/home/{ADMIN_USER}");
    let admin = Machine {
        user: ADMIN_USER,
        home: &home,
        private: None,
    };
    let mut wanted = wanted(switched_profiles(lists), &lists.packages, &admin, chosen)?;
    wanted.profiles.retain(|p| *p != Profile::Private);
    Ok(wanted)
}

/// What a switch of `profiles` and `packages` with the `chosen` pin is given on `machine`.
pub(super) fn wanted(
    profiles: Vec<Profile>,
    packages: &[Package],
    machine: &Machine,
    chosen: Chosen,
) -> Result<Wanted> {
    let tree_profiles: Vec<Profile> = (profiles.iter().copied())
        .filter(|p| *p != Profile::Identity)
        .collect();
    let values = serde_json::to_vec(&Values {
        version: 1,
        user: machine.user,
        home: machine.home,
        profiles: &tree_profiles,
        packages,
        private: machine.private.as_ref(),
    })?;
    Ok(Wanted {
        tree: toolchain_tree::name_with(&chosen.pin.bytes),
        values: Sha256::try_from(sha256_hex(&values)).map_err(Error::failure)?,
        values_json: values,
        pin: chosen.pin,
        note: chosen.note,
        profiles,
    })
}
