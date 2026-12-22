//! The folders on the mounted volume: `/data` itself root's and open to read, a folder per wanted
//! app made or handed over to its account at 0700 unless the app's uid or sub-id range already
//! owns it (then it is left as it is), and every other folder closed to root. Nothing is ever
//! deleted, and nothing is changed below a folder's top: what is inside belongs to its app.
//!
//! Owners and modes are read with `stat` and changed with `chown -h` and `chmod`, not through
//! the standard library, so that a test, which cannot own a file as another user, can stand
//! them in.

use std::fs::{self, DirBuilder};
use std::io;
use std::os::unix::fs::DirBuilderExt;
use std::path::Path;

use super::accounts::{app_uid, sub_range};
use super::storage::{mounted_source, run_ok};
use super::{Ctx, Report};
use drydock_core::error::{Error, Result};
use drydock_core::paths::APP_USER_PREFIX;
use drydock_core::process::{Cmd, Program};
use drydock_core::request::Did;
use drydock_core::types::AppName;

/// The owner, group and permission bits of a path, and whether it is a directory and not a link.
struct Node {
    uid: u32,
    gid: u32,
    mode: u32,
    dir: bool,
}

enum Change {
    /// `/data` to `root:root 0755`.
    OpenRoot,
    Make(AppName),
    HandOver(AppName),
    Keep(AppName),
    /// A folder that is no wanted app's, to `root:root 0700`.
    Close(String),
}

fn look(ctx: &Ctx, path: &Path) -> Result<Option<Node>> {
    let meta = match fs::symlink_metadata(path) {
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Error::failure(format!(
                "storage: cannot read {}: {e}",
                path.display()
            )));
        }
        Ok(meta) => meta,
    };
    let cmd = Cmd::new(Program::Stat)
        .args(["--printf", "%u %g %a", "--"])
        .arg(path);
    let out = run_ok(ctx.runner, cmd, &format!("stat {}", path.display()))?;
    let text = String::from_utf8_lossy(&out.stdout);
    let mut fields = text.split(' ');
    let mut number = |radix| {
        fields
            .next()
            .and_then(|f| u32::from_str_radix(f, radix).ok())
    };
    match (number(10), number(10), number(8)) {
        (Some(uid), Some(gid), Some(mode)) => Ok(Some(Node {
            uid,
            gid,
            mode,
            dir: meta.is_dir(),
        })),
        _ => Err(Error::failure(format!(
            "storage: stat {} gave {text:?}",
            path.display()
        ))),
    }
}

/// Owned by `uid` and its group of the same number (gid = uid, as the users phase ensures), with
/// exactly `mode`, special bits included.
fn owned(node: &Node, uid: u32, mode: u32) -> bool {
    node.uid == uid && node.gid == uid && node.mode == mode
}

/// What would bring the folders to their wanted state; `None` when no volume is in the request
/// or nothing is mounted on `/data`.
fn changes(ctx: &Ctx) -> Result<Option<Vec<Change>>> {
    if ctx.request.storage.is_none() || mounted_source(ctx.paths, ctx.runner)?.is_none() {
        return Ok(None);
    }
    let data = ctx.paths.data_dir();
    let mut list = Vec::new();
    if !look(ctx, &data)?.is_some_and(|n| n.dir && owned(&n, 0, 0o755)) {
        list.push(Change::OpenRoot);
    }
    for app in ctx.request.apps.keys() {
        let path = data.join(app.as_str());
        let uid = app_uid(app);
        let (first, last) = sub_range(uid);
        list.push(match look(ctx, &path)? {
            None => Change::Make(app.clone()),
            Some(n) if !n.dir => {
                return Err(Error::failure(format!(
                    "storage: {} is not a directory",
                    path.display()
                )));
            }
            // Its own, or a container's of the app (`podman unshare chown`): left as it is.
            Some(n) if n.uid == u32::from(uid) || (first..=last).contains(&u64::from(n.uid)) => {
                Change::Keep(app.clone())
            }
            Some(_) => Change::HandOver(app.clone()),
        });
    }
    let entries = fs::read_dir(&data)
        .map_err(|e| Error::failure(format!("storage: cannot read {}: {e}", data.display())))?;
    let mut others = Vec::new();
    for entry in entries {
        let name = entry
            .map_err(|e| Error::failure(format!("storage: cannot read {}: {e}", data.display())))?
            .file_name()
            .to_string_lossy()
            .into_owned();
        if !ctx.request.apps.keys().any(|a| a.as_str() == name) {
            others.push(name);
        }
    }
    others.sort_unstable();
    for name in others {
        if look(ctx, &data.join(&name))?.is_some_and(|n| n.dir && !owned(&n, 0, 0o700)) {
            list.push(Change::Close(name));
        }
    }
    Ok(Some(list))
}

fn record(report: &mut Report, change: &Change) {
    match change {
        Change::OpenRoot => {}
        Change::Make(app) => report.step_for("data-folder", Some(app), Did::Created, None),
        Change::HandOver(app) => report.step_for("data-folder", Some(app), Did::Changed, None),
        Change::Keep(app) => report.step_for("data-folder", Some(app), Did::Unchanged, None),
        Change::Close(name) => {
            report.step("data-closed", Did::Changed);
            report.note(format!(
                "storage: /data/{name} belongs to no app of this server: closed to root, its files kept"
            ));
        }
    }
}

pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    for change in changes(ctx)?.unwrap_or_default() {
        record(report, &change);
    }
    Ok(())
}

/// Gives the top of `path`, not what is below it, to `uid` and `mode`. The mode goes first: a
/// stop between the two leaves a foreign owner, which the next run hands over again, where the
/// app as owner would be left alone with the old mode. `mode` has five digits, because GNU
/// chmod keeps a directory's setuid and setgid bits for a mode of four.
fn set(ctx: &Ctx, path: &Path, uid: u32, mode: &str) -> Result<()> {
    let chmod = Cmd::new(Program::Chmod).args([mode, "--"]).arg(path);
    run_ok(ctx.runner, chmod, &format!("chmod {}", path.display()))?;
    let owner = format!("{uid}:{uid}");
    let chown = Cmd::new(Program::Chown)
        .args(["-h", &owner, "--"])
        .arg(path);
    run_ok(ctx.runner, chown, &format!("chown {}", path.display()))?;
    Ok(())
}

pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let Some(list) = changes(ctx)? else {
        return Ok(());
    };
    let data = ctx.paths.data_dir();
    for change in &list {
        match change {
            Change::OpenRoot => set(ctx, &data, 0, "00755")?,
            Change::Make(app) => {
                let path = data.join(app.as_str());
                DirBuilder::new().mode(0o700).create(&path).map_err(|e| {
                    Error::failure(format!("storage: cannot make {}: {e}", path.display()))
                })?;
                set(ctx, &path, app_uid(app).into(), "00700")?;
            }
            Change::HandOver(app) => {
                set(ctx, &data.join(app.as_str()), app_uid(app).into(), "00700")?
            }
            Change::Keep(_) => {}
            Change::Close(name) => set(ctx, &data.join(name), 0, "00700")?,
        }
        record(report, change);
    }
    // The users phase lingers an account it makes or reopens; this starts again the user
    // managers a `storage-release` stopped before it unmounted /data. Its failure is noted once.
    for app in ctx.request.apps.keys() {
        let name = format!("{APP_USER_PREFIX}{app}");
        let cmd = Cmd::new(Program::Loginctl).args(["enable-linger", &name]);
        let note = format!("could not enable linger for {name}");
        if !matches!(ctx.runner.run(cmd), Ok(out) if out.status == 0)
            && !report.notes.contains(&note)
        {
            report.note(note);
        }
    }
    Ok(())
}
