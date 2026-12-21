//! The two commands on the state that are not part of an apply: removing a retired app's
//! account and home for good, and recording the hash of what was last pushed to Cloudflare.

use std::io::Write;

use super::accounts::Accounts;
use super::{require_root, say};
use drydock_core::error::{Error, Result};
use drydock_core::paths::{APP_USER_PREFIX, Paths};
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::state::State;
use drydock_core::types::{AppName, CloudflareHash};

/// Deletes the account and home of a retired app; its record and id stay, so the id is
/// never given to another app. Prints nothing when the account is already gone. An app the
/// state never recorded (an apply that failed after making its account, before saving the
/// state) has nothing to purge: it is `Ok`, and an account of its name is named and left
/// alone, as the plan leaves an account drydock has no record of. An app recorded and not retired
/// is refused, and so is an account whose id is not the one the state recorded: that is not
/// this app's.
pub fn purge(paths: &Paths, runner: &Runner, app: &AppName, out: &mut dyn Write) -> Result<()> {
    require_root(runner, "purge")?;
    let name = format!("{APP_USER_PREFIX}{app}");
    let recorded = State::load(&paths.state_file())?
        .and_then(|state| state.apps.get(app).map(|a| (a.retired, u32::from(a.uid))));
    let Some((retired, recorded_uid)) = recorded else {
        if Accounts::load(&paths.passwd())?.uid_of(&name).is_some() {
            let line = format!("left alone: {name} is an account drydock has no record of");
            say(out, &line)?;
        }
        return Ok(());
    };
    if !retired {
        return Err(Error::failure(format!("purge: {app} is not a retired app")));
    }
    let Some(uid) = Accounts::load(&paths.passwd())?.uid_of(&name) else {
        return Ok(());
    };
    if uid != recorded_uid {
        return Err(Error::failure(format!(
            "purge: {name} has uid {uid}, the state recorded {recorded_uid}: it is not deleted"
        )));
    }
    let cmd = Cmd::new(Program::Userdel).arg("-r").arg(&name);
    match runner.run(cmd) {
        Ok(output) if output.status == 0 => say(out, &format!("purge {app}")),
        _ => Err(Error::failure(format!("userdel {name} failed"))),
    }
}

/// `arg` as a Cloudflare hash: 64 lowercase hex digits, with or without `sha256:`.
pub fn parse_hash_arg(arg: &str) -> Result<CloudflareHash> {
    let digest = arg.strip_prefix("sha256:").unwrap_or(arg);
    CloudflareHash::try_from(format!("sha256:{digest}")).map_err(Error::usage)
}

/// Records `hash` as the last push. Prints nothing when it is already recorded.
pub fn set_hash(
    paths: &Paths,
    runner: &Runner,
    hash: &CloudflareHash,
    out: &mut dyn Write,
) -> Result<()> {
    require_root(runner, "set-hash")?;
    let Some(mut state) = State::load(&paths.state_file())? else {
        return Err(Error::failure("set-hash: no state yet; run apply first"));
    };
    if state.cloudflare_hash.as_ref() != Some(hash) {
        say(out, &format!("hash {hash}"))?;
        state.cloudflare_hash = Some(hash.clone());
        state.save(&paths.state_file())?;
    }
    Ok(())
}
