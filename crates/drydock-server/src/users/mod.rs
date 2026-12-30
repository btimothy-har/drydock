//! The users phase: one Unix account per app with its deploy key, and a secrets folder for an app
//! that has a 1Password Environment, and the state file that remembers them. Plan and apply share
//! one list of changes, so they print the same lines and a converged server prints nothing but its
//! notes.
//!
//! Root never opens a path inside an app's home, and the secrets folders belong to `drydock`:
//! keys are root-owned files, so a link an app plants changes nothing.

mod apply;
mod plan;

pub use apply::apply;
pub use plan::plan;

use drydock_core::paths::{APP_PROFILE, APP_USER_PREFIX, KEYS_DIR, PLATFORM_USER, SECRETS_DIR};
use drydock_core::request::Request;

use super::storage::UNIT as DATA_UNIT;

/// The path sshd gives a login on Ubuntu, which `SetEnv` replaces whole: `SetEnv` cannot add to
/// it, so the app's PATH is this list with the tools' profile in front.
const LOGIN_PATH: &str = "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin";

/// The sshd drop-in: every user may also log in with keys of the home, but an
/// app's login keys are the root-owned file and nothing else, so a key an app adds in its own
/// home opens nothing. An app's logins, and the commands run over them, also find the shared
/// tools: `/etc/environment.d` is read by systemd's user sessions, not by sshd.
fn sshd_text() -> String {
    format!(
        "AuthorizedKeysFile {KEYS_DIR}/%u .ssh/authorized_keys\nMatch User {APP_USER_PREFIX}*\n\tAuthorizedKeysFile {KEYS_DIR}/%u\n\tSetEnv PATH={APP_PROFILE}/bin:{LOGIN_PATH}\n"
    )
}

fn user(app: &str) -> String {
    format!("{APP_USER_PREFIX}{app}")
}

/// How many keys a login may offer before sshd gives up. 1Password's agent offers every key of the
/// owner's vault in turn, oldest first: the admin's and one per app of every server, beside any of
/// the owner's own. sshd's 6 would refuse the owner at the seventh. 100 leaves room for more apps
/// than a personal cloud has. It helps nobody to guess: there are no passwords, only keys.
const MAX_AUTH_TRIES: u32 = 100;

/// The sshd drop-in for every login, the admin's too. It is a file of its own because drydock 0.7.0
/// and older put `sshd_text` back as they know it, and would take the tries away with it.
fn tries_text() -> String {
    format!("MaxAuthTries {MAX_AUTH_TRIES}\n")
}

/// The login has a terminal, for the owner; forwarding and all else stays off.
fn key_text(key: &str) -> String {
    format!("restrict,pty {key}\n")
}

/// How long an app's user manager has to stop, after which everything in it is killed. Within
/// it the app's own units and containers say how long they get. drydock waits 10 minutes for a
/// server to answer after a restart, which an app that never ends must not use up.
const STOP_LIMIT: &str = "5min";

/// The drop-in for an app's manager. It comes after the volume's mount, so at a shutdown the
/// volume stays until the manager has stopped: a mount with `nofail` is otherwise ordered
/// before nothing, and would go while an app that has no file open on it still ends. `After=`
/// alone needs no volume: the manager starts on a server without one, and after a mount that
/// failed.
fn manager_text() -> String {
    format!("[Unit]\nAfter={DATA_UNIT}\n\n[Service]\nTimeoutStopSec={STOP_LIMIT}\n")
}

/// The journal's name for a change of a drop-in that systemd has not read yet.
const MANAGER_RELOAD: &str = "app-manager-reload";

fn tmpfiles_line(app: &str) -> String {
    format!(
        "d {SECRETS_DIR}/{} 0750 {PLATFORM_USER} {} -",
        user(app),
        user(app)
    )
}

/// The tmpfiles file: the two parent folders, then one folder per wanted app that has a 1Password
/// Environment. The secrets program writes an app's secrets there, and only for such an app; the Mac's
/// secret-names command tests for the file before it reads it.
fn tmpfiles_text(request: &Request) -> String {
    let (run_drydock, _) = SECRETS_DIR.rsplit_once('/').unwrap_or(("", SECRETS_DIR));
    let mut text = format!("d {run_drydock} 0755 root root -\nd {SECRETS_DIR} 0755 root root -\n");
    for (app, wanted) in &request.apps {
        if wanted.environment.is_none() {
            continue;
        }
        text.push_str(&tmpfiles_line(app.as_str()));
        text.push('\n');
    }
    text
}
