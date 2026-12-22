//! The parts a destroy shares with an add and a remove of an app, and a destroy's own: the stop of
//! the tunnel connector, the rows of the Services and Cloudflare objects the one apply changes, the words
//! for a tunnel Cloudflare would not delete, and what ends a destroy: the machine leaves
//! Tailscale, every login key item drydock made for the server leaves 1Password, and the
//! server's row and folder go.

use std::collections::BTreeMap;

use drydock_core::error::{Error, Result};
use drydock_core::types::{AppName, NonEmpty, ServerName};

use super::plan::{Account, Step, TUNNEL_CONNECTOR, Verb};
use super::{Engine, Prepared, server_counts};
use crate::model::App;
use crate::op::OpClient;
use crate::remote::Remote;
use crate::ssh::Login;
use crate::tofu::address::{define_public, define_service, destroys_tunnel, machine_only};
use crate::tofu::{Mode, Summary, Tofu};
use crate::workdir::ServerDir;

/// How the machine's removal from Tailscale ended.
pub(super) enum Removal {
    Removed,
    /// The tailnet lists no machine of the name: it is gone already, or never joined.
    Absent(String),
    /// Not taken: the note says what a person does instead.
    ByHand(String),
}

/// What the person does in Tailscale's console when drydock could not remove the machine.
fn by_hand(name: &ServerName, reason: &str) -> Removal {
    Removal::ByHand(format!(
        "remove machine {name} by hand in Tailscale's console ({reason})"
    ))
}

/// The machines of the name that drydock leaves alone, for it cannot tell which of them is the
/// server's: they may be another server's, in use.
fn left_alone(name: &ServerName, tag: &str, which: &str) -> Removal {
    Removal::ByHand(format!(
        "Tailscale lists machines named {name} with the tag {tag}{which}: in Tailscale's console, remove only a machine no other server uses"
    ))
}

/// Whether an app of the record is public, which is when the Cloudflare credential is read.
pub(super) fn any_public(apps: &BTreeMap<AppName, App>) -> bool {
    apps.values().any(|app| app.public.is_some())
}

/// The row that stops the tunnel connector, first in a destroy or a remove whose plan deletes the
/// tunnel: Cloudflare refuses to delete a tunnel it still sees connected, and OpenTofu's one apply
/// deletes it. A rerun after the apply has no tunnel left, and so no row.
pub(super) fn connector_row(changes: &Summary) -> Option<Step> {
    destroys_tunnel(changes).then(|| Step {
        account: Account::Server,
        verb: Verb::Remove,
        target: TUNNEL_CONNECTOR.into(),
        undo: None,
        server: None,
        footnote: None,
    })
}

/// What a destroy's plan counts for the machine: the machine alone, unless the plan names no
/// address object, which it is then as a whole.
pub(super) fn machine_of(changes: &Summary) -> Summary {
    let machine = machine_only(changes);
    if machine.resources.len() == changes.resources.len() {
        changes.clone()
    } else {
        machine
    }
}

/// The rows for the Services (with their approvals) and the Cloudflare objects the plan changes.
pub(super) fn address_rows(
    name: &ServerName,
    changes: &Summary,
    apps: &BTreeMap<AppName, App>,
) -> Vec<Step> {
    let mut rows = define_service(changes, apps);
    rows.extend(define_public(name, changes));
    rows
}

/// Whether OpenTofu's failure is Cloudflare refusing to delete a tunnel it still sees connected:
/// a message about a tunnel that holds the code 1022 as a whole word, so that an account, zone or
/// tunnel id that happens to hold those digits is not taken for it.
fn is_the_connected_tunnel(message: &str) -> bool {
    message.to_lowercase().contains("tunnel")
        && message
            .split(|c: char| !(c.is_alphanumeric() || c == '-' || c == '_'))
            .any(|word| word == "1022")
}

/// Cloudflare refuses to delete a tunnel it still sees connected, and says so with its code
/// 1022. What the state holds afterwards is read again, so that the person is told what a rerun
/// removes; the failure stays in the message.
pub(super) fn explain_the_refusal(
    tofu: &Tofu,
    name: &ServerName,
    apps: &BTreeMap<AppName, App>,
    refused: Error,
) -> Error {
    if !is_the_connected_tunnel(&refused.message) {
        return refused;
    }
    let first = format!(
        "Cloudflare still saw the tunnel connected, so it did not delete the tunnel. The failure was: \"{}\".",
        refused.message
    );
    let rerun = "Run the same destroy again: it removes what is left.";
    Error::failure(match tofu.plan(Mode::Destroy) {
        Ok(left) => {
            let mut held: Vec<String> = address_rows(name, &left, apps)
                .into_iter()
                .map(|row| row.target)
                .collect();
            let machine = machine_of(&left);
            if !machine.is_empty() {
                held.push(server_counts(name, &machine));
            }
            format!(
                "{first} What the state still holds of this destroy: {}. Everything else the apply was to remove is gone; the login keys and the machine were not touched. {rerun}",
                held.join("; ")
            )
        }
        Err(e) => format!(
            "{first} What is left could not be read ({}). {rerun}",
            e.message
        ),
    })
}

impl Engine<'_> {
    /// The 1Password client: a destroy lists the vault and deletes the login keys through it,
    /// and any action reads the Cloudflare token through it when an app is public.
    pub(super) fn need_op(&self) -> Result<&OpClient> {
        self.op.ok_or_else(|| {
            Error::failure("this action needs 1Password: the engine was given no op client")
        })
    }

    /// Removes the machine the server's record holds from Tailscale, and only that one: another
    /// server's machine can carry the same name. A replace (`sole`) takes no other machine of the
    /// name beside it, for the new machine would be taken for one of them. It returns no error:
    /// when the record holds no machine, or none listed is it, or `sole` and another is listed,
    /// or Tailscale is in trouble, drydock removes none and the note tells a person what to do in
    /// the console. A destroy goes on with the note, and a replace stops on it. No machine of
    /// the name at all is a note too, and not by hand: it is gone already. A removal Tailscale
    /// carried out but did not answer in time ends by hand too; the machine is then gone, and a
    /// run again finds none.
    pub(super) fn remove_machine(
        &self,
        name: &ServerName,
        tag: &str,
        recorded: Option<&NonEmpty>,
        sole: bool,
    ) -> Removal {
        self.try_remove(name, tag, recorded, sole)
            .unwrap_or_else(|e| by_hand(name, &e.message))
    }

    /// Deletes the login key item of the app a step names.
    pub(super) fn remove_login_key(&self, name: &ServerName, step: &Step) -> Result<()> {
        let app = step
            .removes_a_login_key()
            .expect("a destroy's 1Password rows name the apps' login keys");
        self.need_op()?.delete_login_key(name, &app)
    }

    fn try_remove(
        &self,
        name: &ServerName,
        tag: &str,
        recorded: Option<&NonEmpty>,
        sole: bool,
    ) -> Result<Removal> {
        let client = self.tailscale()?;
        let listed = client.find(name.as_str(), tag)?;
        if listed.is_empty() {
            return Ok(Removal::Absent(format!(
                "no machine named {name} with the tag {tag} was on the tailnet"
            )));
        }
        let found = recorded.and_then(|id| listed.iter().find(|d| d.id == id.as_str()));
        let device = match (found, recorded) {
            (Some(device), _) if !sole || listed.len() == 1 => device,
            (Some(_), _) => {
                let which = ", besides the one recorded for this server, and the new machine would be taken for one of the others";
                return Ok(left_alone(name, tag, which));
            }
            (None, Some(_)) => {
                let which = ", and none is the machine recorded for this server";
                return Ok(left_alone(name, tag, which));
            }
            (None, None) => {
                let which = ", and no machine is recorded for this server";
                return Ok(left_alone(name, tag, which));
            }
        };
        client.delete(&device.id)?;
        Ok(Removal::Removed)
    }

    /// Called once OpenTofu has destroyed what the state tracked: the row goes first, and the
    /// folder after it, whatever it holds, for the state of a destroyed server is rightly newer
    /// than the row that is going. A row that cannot go keeps the folder, which the rerun
    /// starts from.
    pub(super) fn forget(&self, dir: ServerDir, name: &ServerName) -> Result<()> {
        let folder = dir.folder().to_owned();
        let Err(e) = self.store.forget(name) else {
            return dir.clear();
        };
        // Ended by the usual rule: a state newer than the row stays.
        let _ = dir.release();
        let kept = if folder.exists() {
            format!(", and the state stays in {}", folder.display())
        } else {
            String::new()
        };
        Err(Error::failure(format!(
            "{}; the item for {name} is still in 1Password{kept}: run the same command again",
            e.message
        )))
    }

    /// Stops the tunnel connector with the code the server holds, over the admin login. It never
    /// fails the destroy: any failure of the stop (no answer within `connector_window`, a
    /// refusal, a build that does not know the command) is a note.
    pub(super) fn stop_connector(&self, p: &Prepared, name: &ServerName) -> Option<String> {
        self.try_stop_connector(p, name).err().map(|e| {
            format!(
                "the tunnel connector was not stopped ({}): Cloudflare may refuse to delete the tunnel, and the destroy then says what is left to remove",
                e.message
            )
        })
    }

    fn try_stop_connector(&self, p: &Prepared, name: &ServerName) -> Result<String> {
        let host = format!("{name}.{}", p.settings.tailnet);
        let login = Login::start(
            self.runner,
            self.item.field("admin key")?,
            &host,
            p.record.host_key.as_ref(),
            self.connector_window,
        )?;
        Remote::new(&login).stop_tunnel_held(self.connector_window)
    }
}
