//! The token of each app's own service account, which reads the app's 1Password Environment. The Mac
//! sends one when the server lacks it or it was replaced; the server keeps each in a file of
//! its own, which is `drydock`'s and is read and written *as* `drydock`.

use std::path::Path;

use crate::platform::{WRITE, as_drydock, holds, must, test};
use crate::{Ctx, Report, secret_of};
use drydock_core::error::{Error, Result};
use drydock_core::process::Secret;
use drydock_core::request::Did;
use drydock_core::types::AppName;

const STEP: &str = "app-token";

// Whether the file `$1` holds what standard input does; no when there is no file.
const SAME: &str = r#"[ -f "$1" ] || exit 1; exec cmp -s - "$1""#;
const LIST: &str = r#"[ ! -d "$1" ] || ls -A "$1""#;
const REMOVE: &str = r#"rm -f "$1" "$2""#;

struct Due<'a> {
    app: &'a AppName,
    did: Did,
    /// What to place; `None` for a token that is missing and that the request does not bring.
    token: Option<Secret>,
}

/// The apps whose token is missing, or is another than the one the request brings.
fn due<'a>(ctx: &Ctx<'a>) -> Result<Vec<Due<'a>>> {
    let mut due = Vec::new();
    for (app, wanted) in &ctx.request.apps {
        if wanted.environment.is_none() {
            continue;
        }
        let file = ctx.paths.app_token(app);
        let token = secret_of(wanted.environment_token.as_ref())?;
        let did = if !test(ctx, "-e", &file)? {
            Did::Created
        } else if let Some(token) = &token
            && !holds(ctx, as_drydock(SAME, &[&file]).stdin_secret_ref(token))?
        {
            Did::Changed
        } else {
            continue;
        };
        due.push(Due { app, did, token });
    }
    Ok(due)
}

/// The names in the tokens folder that are no app with an Environment in the request. The folder is
/// what is asked, not the state: an apply that stopped early may have placed a token for an app the
/// state never got. A temporary file such an apply left holds a token too, and its name is no app's.
fn unneeded(ctx: &Ctx) -> Result<Vec<String>> {
    let output = ctx
        .runner
        .run(as_drydock(LIST, &[&ctx.paths.app_tokens_dir()]))?;
    if output.status != 0 {
        return Err(Error::failure("cannot list the tokens of the apps"));
    }
    let needed = |name: &str| {
        let wanted = ctx.request.apps.get(name);
        wanted.is_some_and(|wanted| wanted.environment.is_some())
    };
    let listed = String::from_utf8_lossy(&output.stdout).into_owned();
    let names = listed.lines().filter(|name| !needed(name));
    Ok(names.map(str::to_owned).collect())
}

fn record_removal(name: String, report: &mut Report) {
    if let Ok(app) = AppName::try_from(name) {
        report.step_for(STEP, Some(&app), Did::Removed, None);
    }
}

/// A missing token is a step even when the request does not bring it: that is how the Mac learns
/// that it has to.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    for due in due(ctx)? {
        report.step_for(STEP, Some(due.app), due.did, None);
    }
    for name in unneeded(ctx)? {
        record_removal(name, report);
    }
    Ok(())
}

pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let paths = ctx.paths;
    for Due { app, did, token } in due(ctx)? {
        let Some(token) = token else {
            report.note(format!(
                "{app}: the server has no token for its 1Password Environment, so its secrets are not read; run `drydock app secrets` for this app"
            ));
            continue;
        };
        // The tries of the token before it do not count against this one.
        let tries = paths.secrets_tries(app);
        let place = as_drydock(WRITE, &[&paths.app_token(app), Path::new(""), &tries]);
        must(
            ctx,
            place.stdin_secret(token),
            &format!("placing the token of {app}"),
        )?;
        report.step_for(STEP, Some(app), did, None);
    }
    for name in unneeded(ctx)? {
        let tries = paths.secrets_guard_dir().join(format!("tries-{name}"));
        let remove = as_drydock(REMOVE, &[&paths.app_tokens_dir().join(&name), &tries]);
        must(ctx, remove, "removing a token that no app needs")?;
        record_removal(name, report);
    }
    Ok(())
}
