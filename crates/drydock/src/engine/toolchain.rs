//! `Toolchain`, and the toolchain row of a new server. The toolchain is switched as `admin`, over
//! the login every server action uses: the tree this program carries goes on standard input with
//! the values of the server's record in place of its `machine/values.json`, and the switch leaves
//! a marker that names both. A plan reads the marker and says whether the switch would install,
//! change or leave the toolchain; a run writes the record's lists first, then switches. When the
//! profile `identity` finds no item `personal`, the plan only makes it empty, for the person to
//! fill in.

use drydock_core::error::{Error, Result};
use drydock_core::paths::ADMIN_USER;
use drydock_core::process::toolchain_marker;
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{CommitSha, Email, Package, PersonName, Profile, ServerName, Sha256};
use serde::Serialize;

use super::app::run::{Course, refuse_unless_shown};
use super::event::{Ending, Event};
use super::plan::{Account, PERSONAL, Plan, Step, TOOLCHAIN, Verb};
use super::{Action, Engine, Prepared};
use crate::model::{Personal, ServerFile};
use crate::remote::Remote;
use crate::server_tree::{File, tar_of};
use crate::ssh::Login;
use crate::store::Write;
use crate::toolchain_tree;

const VALUES: &str = "machine/values.json";

// Where the person writes what the profile `identity` reads.
const FILL_IN: &str = r#"fill in "name" and "email" in the section "git" of the item "personal""#;

/// The profiles a server's record keeps of those a person gave: `base` and `private` are every
/// server's and never kept, nor is a profile given twice.
pub(super) fn kept_profiles(given: &[Profile]) -> Vec<Profile> {
    unique(given)
        .into_iter()
        .filter(|p| !matches!(p, Profile::Base | Profile::Private))
        .collect()
}

/// `given` without the repeats, in its order.
pub(super) fn unique<T: PartialEq + Clone>(given: &[T]) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for item in given {
        if !kept.contains(item) {
            kept.push(item.clone());
        }
    }
    kept
}

/// The profiles the server's toolchain is switched to: `base` and `private`, then the record's.
pub(super) fn applied(record: &ServerFile) -> Vec<Profile> {
    unique(&[&[Profile::Base, Profile::Private][..], &record.profiles].concat())
}

/// A list as a row says it.
pub(super) fn words<'w>(list: impl IntoIterator<Item = &'w str>) -> String {
    list.into_iter().collect::<Vec<_>>().join(", ")
}

// What the toolchain is switched to: the profiles, the tar of the tree with its values, and the
// names the marker holds once the switch ended well.
pub(super) struct Wanted {
    profiles: Vec<Profile>,
    tar: Vec<u8>,
    tree: CommitSha,
    values: Sha256,
}

impl Wanted {
    fn marker(&self) -> String {
        toolchain_marker(&self.tree, &self.values)
    }

    fn target(&self) -> String {
        format!(
            "{TOOLCHAIN}{}",
            words(self.profiles.iter().map(|p| p.as_str()))
        )
    }
}

// `machine/values.json`, as the tree's flake reads it.
#[derive(Serialize)]
struct Values<'a> {
    version: u32,
    user: &'static str,
    home: String,
    profiles: &'a [Profile],
    packages: &'a [Package],
    identity: Option<Identity<'a>>,
    private: (),
}

#[derive(Serialize)]
struct Identity<'a> {
    name: &'a PersonName,
    email: &'a Email,
    signing_key: (),
}

// The first 8 hex digits of the SHA-256 of a marker: one short name that moves with the tree and
// with the values.
fn short(marker: &str) -> String {
    sha256_hex(marker.as_bytes())[..8].to_owned()
}

fn row(account: Account, verb: Verb, target: String) -> Step {
    Step {
        account,
        verb,
        target,
        undo: None,
        footnote: None,
        server: None,
    }
}

/// The plan of a new server or a toolchain whose profile `identity` finds no item `personal`:
/// its one row makes the item empty, so a plan, a dry run's too, writes nothing.
pub(super) fn personal_plan(p: &Prepared, action: &Action) -> Option<Plan> {
    let needs = matches!(action, Action::New { .. } | Action::Toolchain { .. })
        && p.personal.is_none()
        && applied(&p.record).contains(&Profile::Identity);
    needs.then(|| Plan {
        title: format!("Item personal for server {}", action.name()),
        steps: vec![row(Account::OnePassword, Verb::Create, PERSONAL.to_owned())],
    })
}

impl<'a> Engine<'a> {
    /// The toolchain row of a new server's plan; its run reads the marker then.
    pub(super) fn toolchain_row(&self, p: &Prepared) -> Result<Step> {
        let wanted = self.wanted(&p.record, p.personal.as_ref())?;
        Ok(row(Account::Server, Verb::Install, wanted.target()))
    }

    /// The toolchain of a new server, over a login that trusts the host key the check before it
    /// recorded. Nothing is sent when the marker names this toolchain already.
    pub(super) fn switch_new_server(&self, p: &Prepared, name: &ServerName) -> Result<()> {
        let wanted = self.wanted(&p.record, p.personal.as_ref())?;
        let login = self.admin_login(p, name)?;
        let remote = Remote::new(&login);
        if remote.toolchain_marker()? == wanted.marker() {
            return Ok(());
        }
        remote
            .apply_toolchain(wanted.tar, &wanted.tree, &wanted.values)
            .map_err(|e| {
                Error::failure(format!(
                    "{}; run drydock toolchain {name} or the same server new again to finish it",
                    e.message
                ))
            })
    }

    /// Makes the empty item `personal`, and tells the person what to fill in.
    pub(super) fn run_personal(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let lock = self.workdir.lock()?;
        let p = self.prepare(&lock, action)?;
        refuse_unless_shown(&p, &personal_plan(&p, action).unwrap_or_default(), shown)?;
        let mut c = Course::new(emit, stop);
        if c.asked() && c.step(0, || self.store.make_personal()) {
            c.emit(Event::Note {
                message: format!("{FILL_IN}, then run the same command again"),
            });
        }
        Ok(c.finish())
    }

    /// The record's lists are written first, so a switch that fails or is stopped leaves them
    /// in the record, and the same command finishes it.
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
        let (plan, login, wanted) = self.toolchain_plan(&p, server)?;
        refuse_unless_shown(&p, &plan, shown)?;
        let mut c = Course::new(emit, stop);
        // `asked` also ends the run once a step failed.
        for (at, step) in plan.steps.iter().enumerate() {
            if !c.asked() {
                break;
            }
            c.step(at, || match step.verb {
                Verb::Record => self.store.write(Write {
                    server: server.clone(),
                    record: p.record.clone(),
                    state: None,
                }),
                Verb::Check => Ok(()),
                _ => Remote::new(&login).apply_toolchain(
                    wanted.tar.clone(),
                    &wanted.tree,
                    &wanted.values,
                ),
            });
        }
        Ok(c.finish())
    }

    /// The plan, with the login its run goes over and what the switch is given.
    pub(super) fn toolchain_plan(
        &self,
        p: &Prepared,
        server: &ServerName,
    ) -> Result<(Plan, Login<'a>, Wanted)> {
        let wanted = self.wanted(&p.record, p.personal.as_ref())?;
        let login = self.admin_login(p, server)?;
        let marker = Remote::new(&login).toolchain_marker()?;
        let mut steps = Vec::new();
        let held = p.row.as_ref().map(|row| &row.record);
        if held
            .is_none_or(|r| (&r.profiles, &r.packages) != (&p.record.profiles, &p.record.packages))
        {
            steps.push(row(
                Account::OnePassword,
                Verb::Record,
                format!("server: {server}"),
            ));
        }
        let target = wanted.target();
        steps.push(if marker == wanted.marker() {
            row(
                Account::Server,
                Verb::Check,
                format!("{target} (unchanged)"),
            )
        } else if marker.is_empty() {
            row(Account::Server, Verb::Install, target)
        } else {
            let ids = format!("({} → {})", short(&marker), short(&wanted.marker()));
            row(Account::Server, Verb::Change, format!("{target} {ids}"))
        });
        let title = format!("Toolchain of server {server}");
        Ok((Plan { title, steps }, login, wanted))
    }

    // The profile `identity` needs the person's name and email, which the item `personal` holds
    // once the person filled it in.
    fn wanted(&self, record: &ServerFile, personal: Option<&Personal>) -> Result<Wanted> {
        let profiles = applied(record);
        let identity = match personal.map(|p| (&p.name, &p.email)) {
            _ if !profiles.contains(&Profile::Identity) => None,
            Some((Some(name), Some(email))) => Some(Identity {
                name,
                email,
                signing_key: (),
            }),
            _ => {
                return Err(Error::failure(format!(
                    "the profile identity needs its name and email: {FILL_IN} and run again"
                )));
            }
        };
        let values = serde_json::to_vec(&Values {
            version: 1,
            user: ADMIN_USER,
            home: format!("/home/{ADMIN_USER}"),
            profiles: &profiles,
            packages: &record.packages,
            identity,
            private: (),
        })?;
        let tree: Vec<File> = toolchain_tree::files()
            .iter()
            .map(|file| File {
                bytes: if file.path == VALUES {
                    &values
                } else {
                    file.bytes
                },
                ..*file
            })
            .collect();
        Ok(Wanted {
            tar: tar_of(&tree)?,
            tree: toolchain_tree::name(),
            values: Sha256::try_from(sha256_hex(&values)).map_err(Error::failure)?,
            profiles,
        })
    }

    fn admin_login(&self, p: &Prepared, server: &ServerName) -> Result<Login<'a>> {
        let host = format!("{server}.{}", p.settings.tailnet);
        Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            p.record.host_key.as_ref(),
            self.app_window,
        )
    }
}
