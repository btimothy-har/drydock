//! What an action will do, step by step, as the screen and the plain commands show it. A
//! plan holds names and words only: a secret value never exists in the program, so it is
//! never in a plan.

use std::fmt;

use drydock_core::types::{AppName, ServerName, VolumeKind, VolumeName, required};
use serde::{Deserialize, Serialize};

/// What the login step of a new server says when it learns the host key.
pub const ADMIN_LOGIN: &str = "admin login";

/// What the target of the step that installs the server program on a new server is.
pub const SERVER_INSTALL: &str = "drydock-server";

/// What the target of the step that removes the server's machine from Tailscale starts with.
pub const MACHINE: &str = "machine: ";

/// What the target of a step about an app's login key in 1Password starts with.
pub const SSH_KEY: &str = "ssh key: ";

/// What the target of the step that removes the old note of an app's login key starts with.
pub const OLD_SSH_KEY: &str = "old ssh key: ";

/// What the target of the step that takes an app's kept token out of 1Password starts with.
pub const TOKEN: &str = "service account token: ";

/// What the target of the step that stops the tunnel connector of a server is.
pub const TUNNEL_CONNECTOR: &str = "tunnel: connector";

/// What the target of the step that switches a server's toolchain starts with.
pub const TOOLCHAIN: &str = "toolchain: ";

/// What the target of the step that updates Ubuntu's packages on a server starts with.
pub const PACKAGES: &str = "packages: ";

/// What the target of the step that moves a server's Tailscale starts with.
pub const TAILSCALE: &str = "tailscale: ";

/// What the target of the step that follows an update a server is already doing starts with.
pub const UNDER_WAY: &str = "the update under way";

/// What the target of the step that records git's name and email on a machine starts with.
pub const GIT: &str = "git: ";

/// The volume a person asked a new server to have: a new one of this size and kind, named
/// `<server>-data`, or a free one drydock already holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StorageChoice {
    New { size_gb: u32, kind: VolumeKind },
    Existing(VolumeName),
}

/// What the target of a step about a block-storage volume starts with.
pub const VOLUME: &str = "volume: ";

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plan {
    pub title: String,
    pub steps: Vec<Step>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Step {
    pub account: Account,
    pub verb: Verb,
    pub target: String,
    /// How to take the step back, in words; `None` when it cannot be undone.
    #[serde(deserialize_with = "required")]
    pub undo: Option<String>,
    /// What the person may need to do about the step, told under its row; not part of the plan's
    /// JSON when there is none.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub footnote: Option<String>,
    /// The server a row on a server is about when the plan's subject is not that server: a
    /// volume's plan names it here. `None` for every other row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerName>,
}

// What a step that records what a killed run left says after the servers it names.
const LEFT_BEHIND: &str = "(left by an earlier run";

// What it says more when 1Password's own copy of a state did not match what its row says.
const REPAIRS: &str = "; replaces a damaged copy";

impl Plan {
    /// Whether every row only says how things are, or what is left to a person.
    pub fn changes_nothing(&self) -> bool {
        (self.steps.iter()).all(|step| matches!(step.verb, Verb::Check | Verb::ByHand))
    }
}

impl Step {
    /// The words of the row's left column: the server's own name for a row about it, else what
    /// `Account::place` says of the plan's `subject`.
    pub fn place(&self, subject: &dyn fmt::Display) -> String {
        match &self.server {
            Some(server) => server.to_string(),
            None => self.account.place(subject),
        }
    }

    /// This row as the one of `server`.
    pub fn on(self, server: &ServerName) -> Step {
        Step {
            server: Some(server.clone()),
            ..self
        }
    }

    /// The first step of a plan made after a killed run left newer states of these servers
    /// than the recorded ones. `repairs` says that the item 1Password holds is not usable as it
    /// is, and the state that was left is stored in its place.
    pub fn left_behind(servers: &[ServerName], repairs: bool) -> Step {
        let names: Vec<&str> = servers.iter().map(ServerName::as_str).collect();
        let noun = if names.len() == 1 {
            "server"
        } else {
            "servers"
        };
        Step::recorded_left(format!("{noun}: {}", names.join(", ")), repairs)
    }

    /// The same for a volume, before the rest of a volume's plan.
    pub fn volume_left_behind(volume: &VolumeName, repairs: bool) -> Step {
        Step::recorded_left(format!("{VOLUME}{volume}"), repairs)
    }

    fn recorded_left(what: String, repairs: bool) -> Step {
        let more = if repairs { REPAIRS } else { "" };
        Step {
            account: Account::OnePassword,
            verb: Verb::Record,
            target: format!("{what} {LEFT_BEHIND}{more})"),
            undo: None,
            server: None,
            footnote: None,
        }
    }

    pub fn is_left_behind(&self) -> bool {
        self.account == Account::OnePassword && self.target.contains(LEFT_BEHIND)
    }

    /// A step about a volume, which its own stack does: never the server's apply, never the
    /// remover of an app's login key.
    pub fn is_volume(&self) -> bool {
        self.target.starts_with(VOLUME)
    }

    /// The step that stops the apps and unmounts `volume` on the server before its machine goes.
    pub fn release(volume: &VolumeName) -> Step {
        Step {
            account: Account::Server,
            verb: Verb::Release,
            target: format!("{VOLUME}{volume}"),
            undo: None,
            server: None,
            footnote: None,
        }
    }

    /// The volume whose removal from Vultr this step is: the one deleted with all its data.
    pub fn deletes_a_volume(&self) -> Option<&str> {
        let what = self.target.strip_prefix(VOLUME)?;
        (self.account == Account::Vultr && self.verb == Verb::Remove)
            .then(|| what.split(' ').next())
            .flatten()
    }

    /// The login that learns the server's host key, not the one that checks it against the record.
    pub fn learns_the_host_key(&self) -> bool {
        self.account == Account::Server && self.verb == Verb::Check && self.target == ADMIN_LOGIN
    }

    /// The step that installs the server program on a new server.
    pub fn installs_the_server(&self) -> bool {
        self.account == Account::Server
            && self.verb == Verb::Install
            && self.target == SERVER_INSTALL
    }

    /// The step of a new server's plan that switches its toolchain.
    pub fn applies_the_toolchain(&self) -> bool {
        self.account == Account::Server && self.target.starts_with(TOOLCHAIN)
    }

    /// The step that records git's name and email on the machine.
    pub fn records_git(&self) -> bool {
        matches!(self.account, Account::Server | Account::Mac) && self.target.starts_with(GIT)
    }

    /// The step that takes the server's machine out of Tailscale.
    pub fn removes_the_machine(&self) -> bool {
        self.account == Account::Tailscale
            && self.verb == Verb::Remove
            && self.target.starts_with(MACHINE)
    }

    /// The step that stops the tunnel connector on the server, before its tunnel is deleted.
    pub fn stops_the_connector(&self) -> bool {
        self.account == Account::Server
            && self.verb == Verb::Remove
            && self.target == TUNNEL_CONNECTOR
    }

    /// The app whose login key pair this step removes from 1Password.
    pub fn removes_a_login_key(&self) -> Option<AppName> {
        let app = self.target.strip_prefix(SSH_KEY)?;
        (self.account == Account::OnePassword && self.verb == Verb::Remove)
            .then(|| AppName::try_from(app.to_owned()).ok())
            .flatten()
    }

    /// The server's apply after a volume was attached to it: it mounts the disk, formatting it
    /// first when it shows no data at all.
    pub fn mount(volume: &VolumeName) -> Step {
        Step {
            account: Account::Server,
            verb: Verb::Mount,
            target: format!("volume: {volume}"),
            undo: None,
            server: None,
            footnote: Some("formats it first when it shows no data at all".to_owned()),
        }
    }

    pub fn mounts_a_volume(&self) -> bool {
        self.account == Account::Server && self.verb == Verb::Mount
    }

    /// The server's apply after the volume it holds was made larger: it grows the filesystem.
    pub fn grow(volume: &VolumeName) -> Step {
        Step {
            account: Account::Server,
            verb: Verb::Change,
            target: format!("volume: {volume}"),
            undo: None,
            server: None,
            footnote: None,
        }
    }

    pub fn grows_a_volume(&self) -> bool {
        self.account == Account::Server
            && self.verb == Verb::Change
            && self.target.starts_with("volume: ")
    }
}

/// Where a step acts: the left column of a plan screen. `Server` is the server the action is
/// about, which the screens and the plain command name in its place; `Mac` is this Mac.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Account {
    Vultr,
    Tailscale,
    Cloudflare,
    #[serde(rename = "1password")]
    OnePassword,
    Server,
    Mac,
    Check,
}

impl Account {
    /// The words of the left column: the account as its owner writes it, the server's own name
    /// (or the volume's, in a volume's plan) for what happens on the server.
    pub fn place(self, server: &dyn fmt::Display) -> String {
        match self {
            Account::Vultr => "Vultr".to_owned(),
            Account::Tailscale => "Tailscale".to_owned(),
            Account::Cloudflare => "Cloudflare".to_owned(),
            Account::OnePassword => "1Password".to_owned(),
            Account::Server => server.to_string(),
            Account::Mac => "this Mac".to_owned(),
            Account::Check => "check".to_owned(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Verb {
    Create,
    Change,
    Replace,
    Remove,
    Write,
    Record,
    Install,
    Wait,
    Mount,
    Release,
    Check,
    Restart,
    /// A step only a person can take, such as one in a vendor's console: the run never
    /// takes it and ends on its words as a note.
    #[serde(rename = "by_hand")]
    ByHand,
}

// The words of the JSON, so a plan reads the same as text and as JSON.
pub(crate) fn word(value: &impl Serialize, f: &mut fmt::Formatter) -> fmt::Result {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(word)) => f.write_str(&word),
        _ => Err(fmt::Error),
    }
}

// The words of the screens and the plain command; the JSON keeps `by_hand`.
impl fmt::Display for Verb {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        match self {
            Verb::ByHand => f.write_str("by hand"),
            _ => word(self, f),
        }
    }
}
