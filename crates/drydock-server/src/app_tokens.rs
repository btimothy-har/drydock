//! The token of each app's own service account, which reads the app's 1Password Environment. The Mac
//! sends one when the server lacks it or it was replaced; the server keeps each in a file of
//! its own, which is `drydock`'s and is read and written *as* `drydock`.

use std::path::Path;

use crate::platform::{WRITE, as_drydock, holds, must, test};
use crate::{Ctx, Report, secret_of};
use drydock_core::error::Result;
use drydock_core::process::Secret;
use drydock_core::request::Did;
use drydock_core::state::State;
use drydock_core::types::AppName;

const STEP: &str = "app-token";

// Whether the file `$1` holds what standard input does; no when there is no file.
const SAME: &str = r#"[ -f "$1" ] || exit 1; exec cmp -s - "$1""#;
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

/// The apps that had an Environment, have none now, and still have a token here.
fn unneeded(ctx: &Ctx) -> Result<Vec<AppName>> {
    let Some(state) = State::load(&ctx.paths.state_file())? else {
        return Ok(Vec::new());
    };
    let mut found = Vec::new();
    for (app, recorded) in state.apps {
        let wanted = ctx.request.apps.get(&app);
        if recorded.environment.is_some()
            && wanted.is_none_or(|wanted| wanted.environment.is_none())
            && test(ctx, "-e", &ctx.paths.app_token(&app))?
        {
            found.push(app);
        }
    }
    Ok(found)
}

/// A missing token is a step even when the request does not bring it: that is how the Mac learns
/// that it has to.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    for due in due(ctx)? {
        report.step_for(STEP, Some(due.app), due.did, None);
    }
    for app in unneeded(ctx)? {
        report.step_for(STEP, Some(&app), Did::Removed, None);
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
    for app in unneeded(ctx)? {
        let remove = as_drydock(
            REMOVE,
            &[&paths.app_token(&app), &paths.secrets_tries(&app)],
        );
        must(ctx, remove, &format!("removing the token of {app}"))?;
        report.step_for(STEP, Some(&app), Did::Removed, None);
    }
    Ok(())
}
