//! The one place that starts OpenTofu, for one server at a time: its state is the work-area
//! file the caller names, its description is the recipe folder. The vendors' credentials reach
//! `tofu` only in its environment, through `Cmd::env_secret`, never in an argument.

pub mod address;
pub mod machine;
pub mod volume;

use std::fs::{DirBuilder, File, TryLockError};
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, Output, Program, Runner, Secret};
use serde_json::Value;

use crate::engine::plan::Verb;
use address::{Action, Resource, describe};

// The files a command that changes a state prints to, beside the state.
const OUT: &str = "tfout";
const ERR: &str = "tferr";
const REFRESHED: &str = "refreshed";

/// The copy of `state` that a refresh writes, beside it.
pub fn refreshed_copy(state: &Path) -> PathBuf {
    state.with_extension(REFRESHED)
}

// The file OpenTofu writes beside a state while it holds the state's lock.
fn lock_info(state: &Path) -> PathBuf {
    let file = state.file_name().unwrap_or_default().to_string_lossy();
    state.with_file_name(format!(".{file}.lock.info"))
}

/// Whether a `tofu` that changes `state` is still running, from an earlier run of drydock or this
/// one: it holds a lock on its output file, which it keeps until it ends.
pub fn still_running(state: &Path) -> bool {
    File::open(state.with_extension(OUT))
        .is_ok_and(|out| matches!(out.try_lock(), Err(TryLockError::WouldBlock)))
}

/// Refuses, in words a person can act on, when `tofu` cannot be started: the first start and
/// every plan check it before they do anything else.
pub fn require_installed(runner: &Runner) -> Result<()> {
    if runner.can_start(Program::Tofu) {
        return Ok(());
    }
    Err(Error::failure(format!(
        "OpenTofu is not installed: drydock needs the program \"{}\" on its PATH (https://opentofu.org/docs/intro/install/); or set {} to where it is",
        Program::Tofu.name(),
        Program::Tofu.env_var()
    )))
}

/// What a command gives `tofu`: non-secret variables as arguments, secrets in the environment.
/// `rendered` are secrets the caller made, which nothing else owns.
pub struct Inputs<'a> {
    pub vars: Vec<(&'static str, String)>,
    pub secrets: Vec<(&'static str, &'a Secret)>,
    pub rendered: Vec<(&'static str, Secret)>,
}

pub struct Tofu<'a> {
    runner: &'a Runner,
    dir: PathBuf,
    state: PathBuf,
    inputs: Inputs<'a>,
    targets: &'static [&'static str],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Apply,
    Destroy,
}

/// What a plan would do, as OpenTofu counts it and by object, whether it makes the machine
/// itself new, and what it found changed outside drydock.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Summary {
    pub add: u32,
    pub change: u32,
    pub remove: u32,
    /// The plan creates or replaces the instance resource: a new key for the machine to join
    /// with alone does not.
    pub machine_made: bool,
    pub resources: Vec<Resource>,
    pub drift: Vec<Resource>,
}

/// One object's change in a kept plan: OpenTofu's actions (`create`, `update`, `delete`, …) and
/// its attributes before and after (JSON `null` where there is none).
#[derive(Debug, Clone, PartialEq)]
pub struct PlannedChange {
    pub actions: Vec<String>,
    pub before: Value,
    pub after: Value,
}

impl Summary {
    /// Nothing to apply; objects found changed outside drydock are no change.
    pub fn is_empty(&self) -> bool {
        self.add == 0 && self.change == 0 && self.remove == 0
    }

    /// A summary of these objects alone, counted as the plan's rows count them: a replacement
    /// is both an add and a destroy.
    pub fn of(resources: Vec<Resource>) -> Summary {
        let counted = |wanted: &[Action]| {
            resources
                .iter()
                .filter(|r| wanted.contains(&r.action))
                .count() as u32
        };
        Summary {
            add: counted(&[Action::Create, Action::Replace]),
            change: counted(&[Action::Update]),
            remove: counted(&[Action::Delete, Action::Replace]),
            resources,
            ..Summary::default()
        }
    }

    /// The plan's counts as a plan row words them.
    pub fn counts(&self) -> String {
        format!(
            "add {}, change {}, destroy {}",
            self.add, self.change, self.remove
        )
    }

    /// The verb of a plan row: by the listed objects when the plan lists them (all created, all
    /// deleted, any replaced, else a change), else by the totals. A replaced object is what a
    /// person must not miss, so one among others still says replace.
    pub fn verb(&self) -> Verb {
        let all = |action| self.resources.iter().all(|r| r.action == action);
        if self.resources.is_empty() {
            match self {
                Summary {
                    add: 0,
                    remove: 1..,
                    ..
                } => Verb::Remove,
                Summary { remove: 1.., .. } => Verb::Replace,
                Summary { change: 0, .. } => Verb::Create,
                _ => Verb::Change,
            }
        } else if all(Action::Create) {
            Verb::Create
        } else if all(Action::Delete) {
            Verb::Remove
        } else if self.resources.iter().any(|r| r.action == Action::Replace) {
            Verb::Replace
        } else {
            Verb::Change
        }
    }
}

// The instance's address in the recipe's `main.tf`.
const MACHINE: &str = "vultr_instance.server";

/// The resources `main.tf` itself defines, the server's own part: the instance and the key it
/// joins the tailnet with. The apps' addresses are other files' resources.
pub const SERVER_OWN: [&str; 2] = [MACHINE, "tailscale_tailnet_key.join"];

// The description's sensitive output holding the token that runs the tunnel.
const RUN_TOKEN: &str = "tunnel_run_token";

// Where the description reads that token from Cloudflare.
const RUN_TOKEN_SOURCE: &str = "data.cloudflare_zero_trust_tunnel_cloudflared_token.public";

struct Diagnostic {
    summary: String,
    detail: String,
    address: Option<String>,
}

// The lines of `-json` output that matter: the last count of changes and the errors, and the
// planned changes of an action drydock does not know (`move`, `remove`, `import`, ...), by
// object. `noop` and `read` (a data source) change nothing and are left out.
fn read(stdout: &[u8]) -> (Summary, Vec<Diagnostic>, Vec<(String, String)>) {
    let (mut summary, mut errors, mut unknown) = (Summary::default(), Vec::new(), Vec::new());
    for line in String::from_utf8_lossy(stdout).lines() {
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            continue;
        };
        match message["type"].as_str() {
            Some("change_summary") => {
                let count = |key: &str| message["changes"][key].as_u64().unwrap_or(0) as u32;
                summary.add = count("add");
                summary.change = count("change");
                summary.remove = count("remove");
            }
            Some(kind @ ("planned_change" | "resource_drift")) => {
                let change = &message["change"];
                let addr = change["resource"]["addr"].as_str();
                let word = change["action"].as_str();
                let action = word.and_then(Action::parse);
                if let (Some(addr), Some(word), None) = (addr, word, action)
                    && kind == "planned_change"
                    && !matches!(word, "noop" | "read")
                {
                    unknown.push((addr.to_owned(), word.to_owned()));
                }
                if let (Some(addr), Some(action)) = (addr, action) {
                    let resource = Resource {
                        addr: addr.to_owned(),
                        action,
                    };
                    if kind == "resource_drift" {
                        summary.drift.push(resource);
                    } else {
                        summary.machine_made |=
                            addr == MACHINE && matches!(action, Action::Create | Action::Replace);
                        summary.resources.push(resource);
                    }
                }
            }
            Some("diagnostic") if message["diagnostic"]["severity"] == "error" => {
                let text = |key: &str| message["diagnostic"][key].as_str().map(str::to_owned);
                errors.push(Diagnostic {
                    summary: text("summary").unwrap_or_default(),
                    detail: text("detail").unwrap_or_default(),
                    address: text("address").filter(|a| !a.is_empty()),
                });
            }
            _ => {}
        }
    }
    (summary, errors, unknown)
}

// The kinds of `-json` message whose `@message` is reported as a line of a step's output.
// `@message` is the text `tofu` itself words from resource addresses, ids and counts; it never
// holds a variable it was given or a sensitive output's value, which are other fields of a
// message and are not read. A kind is on the list only when its text is of that sort:
// - `apply_start`, `apply_progress`, `apply_errored`: an address and a time ("... Creating...").
// - `apply_complete`: an address, a time and the object's id (an id names an object, as in the
//   state's own address list; no attribute value is in it).
// - `change_summary`: the counts of added, changed and destroyed objects.
// - `diagnostic`: "Error: <summary>", for an error only (a warning, such as a targeted apply's
//   "Applied changes may be incomplete", is not a step's output); the detail and the snippet,
//   which can quote configuration values, are other fields. The summary is what a failed
//   step's own text already shows.
// Left out, so that a new kind says nothing until it is judged: `outputs` (its value field can
// hold the tunnel's run token), `version`, `log`, `planned_change`, `resource_drift`, `refresh_*`,
// `provision_*`, `test_*`.
const SAID: [&str; 6] = [
    "apply_start",
    "apply_progress",
    "apply_complete",
    "apply_errored",
    "change_summary",
    "diagnostic",
];

// The lines of `-json` output that are reported, in order, by `SAID`.
fn said(stdout: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(stdout)
        .lines()
        .filter_map(|line| serde_json::from_str::<Value>(line).ok())
        .filter(|message| {
            message["type"].as_str().is_some_and(|k| SAID.contains(&k))
                && (message["type"] != "diagnostic" || message["diagnostic"]["severity"] == "error")
        })
        .filter_map(|message| message["@message"].as_str().map(str::to_owned))
        .collect()
}

// The summary of a finished `-json` command, or the words for how it failed. A plan (`plan`)
// that holds a change of an action drydock does not know fails too, before anything was done.
fn judge(what: &str, out: &Output, plan: bool) -> Result<Summary> {
    let (summary, errors, unknown) = read(&out.stdout);
    if out.status != 0 {
        return Err(failure(what, out, errors));
    }
    match unknown.first() {
        Some((addr, action)) if plan => Err(Error::failure(format!(
            "the plan holds a change of a kind drydock does not know, `{action}` of {}: nothing was applied",
            describe(addr)
        ))),
        _ => Ok(summary),
    }
}

fn first_line(text: &str) -> &str {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("")
}

// Words for a failed command from what `tofu` said: its error diagnostics, or for a command
// without `-json` the first line of its standard error. Two causes get the sentence a person
// can act on. Nothing is repeated that `tofu` did not print itself, and `tofu` does not print
// the variables it was given.
fn failure(what: &str, out: &Output, mut errors: Vec<Diagnostic>) -> Error {
    if errors.is_empty() {
        errors.push(Diagnostic {
            summary: first_line(&String::from_utf8_lossy(&out.stderr)).to_owned(),
            detail: String::new(),
            address: None,
        });
    }
    for d in &errors {
        let text = format!("{} {}", d.summary, d.detail).to_lowercase();
        if text.contains("already exists") {
            return Error::failure(format!(
                "`{}` already exists, and this server's state does not hold it: it is another server's, was left by an earlier run of this server that did not finish, or was made by hand. Find which in the vendor's console or its dashboard: for another server's, choose another name; for one left by a run or made by hand that nothing uses, remove it. Then run again",
                describe(d.address.as_deref().unwrap_or(""))
            ));
        }
        if text.contains("state lock") {
            return Error::failure(
                "a previous OpenTofu run may still be running: wait and run again",
            );
        }
    }
    let d = &errors[0];
    let said = match (d.summary.as_str(), first_line(&d.detail)) {
        ("", "") => format!("exited with status {}", out.status),
        (summary, "") => summary.to_owned(),
        ("", detail) => detail.to_owned(),
        (summary, detail) => format!("{summary}: {detail}"),
    };
    Error::failure(format!("tofu {what} failed: {said}"))
}

impl<'a> Tofu<'a> {
    /// `dir` is the folder holding the description, `state` the server's state file.
    pub fn new(runner: &'a Runner, dir: PathBuf, state: PathBuf, inputs: Inputs<'a>) -> Tofu<'a> {
        Tofu {
            runner,
            dir,
            state,
            inputs,
            targets: &[],
        }
    }

    /// Limits the plans and the plans kept for an apply to the objects at `targets`, as
    /// OpenTofu's `-target`; what they depend on is planned with them.
    pub fn only(mut self, targets: &'static [&'static str]) -> Self {
        self.targets = targets;
        self
    }

    /// Fetches the providers the description names. It reads no account.
    pub fn init(&self) -> Result<()> {
        let out = self
            .runner
            .run(self.base(&["init", "-input=false", "-no-color"])?)?;
        if out.status == 0 {
            Ok(())
        } else {
            Err(failure("init", &out, Vec::new()))
        }
    }

    /// The Cloudflare token the description is given, for the read-only lookups beside it.
    pub fn cloudflare_token(&self) -> Option<&Secret> {
        let named = |(name, _): &&(&str, Secret)| *name == address::CLOUDFLARE_TOKEN;
        self.inputs
            .rendered
            .iter()
            .find(named)
            .map(|(_, token)| token)
    }

    // A umask of 077, so the state, its backup and the plan file are private to the owner whatever
    // the shell's umask is.
    fn base(&self, args: &[&str]) -> Result<Cmd> {
        let mut cmd = Cmd::new(Program::Tofu)
            .current_dir(&self.dir)
            .args(args)
            .private_files();
        for (name, secret) in &self.inputs.secrets {
            cmd = cmd.env_secret(name, secret)?;
        }
        for (name, secret) in &self.inputs.rendered {
            cmd = cmd.env_secret(name, secret)?;
        }
        Ok(cmd)
    }

    // A command on the server's own state file; `vars` also gives it the description's variables.
    // A lock file a dead run left is removed first: OpenTofu holds its lock on the state while it
    // runs, and no tofu holds it now.
    fn stated(&self, args: &[&str], vars: bool, tail: &[&str]) -> Result<Cmd> {
        if !still_running(&self.state) {
            let _ = std::fs::remove_file(lock_info(&self.state));
        }
        let mut cmd = self
            .base(args)?
            .arg(format!("-state={}", self.state.display()));
        if vars {
            for (name, value) in &self.inputs.vars {
                cmd = cmd.arg(format!("-var={name}={value}"));
            }
        }
        Ok(cmd.args(tail))
    }

    // A command that changes the state outlives drydock: what it prints goes to files beside the
    // state, not to a pipe a killed drydock would break under it (a write to a closed pipe kills
    // OpenTofu before it writes the state).
    fn detached(&self, cmd: Cmd) -> Cmd {
        cmd.detached(
            self.state.with_extension(OUT),
            self.state.with_extension(ERR),
        )
    }

    fn run_json(&self, what: &str, cmd: Cmd) -> Result<Summary> {
        judge(what, &self.runner.run(cmd)?, true)
    }

    // `tofu plan` for `mode`, limited to `targets`, and `tail` after them.
    fn plan_cmd(&self, mode: Mode, targets: &[&str], tail: &[&str]) -> Result<Cmd> {
        let mut args = vec!["plan", "-json", "-input=false", "-no-color"];
        if mode == Mode::Destroy {
            args.push("-destroy");
        }
        let cmd = targets
            .iter()
            .fold(self.stated(&args, true, &[])?, |cmd, target| {
                cmd.arg(format!("-target={target}"))
            });
        Ok(cmd.args(tail))
    }

    /// What applying, or destroying, would change; reads the accounts, changes nothing.
    pub fn plan(&self, mode: Mode) -> Result<Summary> {
        self.run_json("plan", self.plan_cmd(mode, self.targets, &[])?)
    }

    /// What applying would change in the whole description, whatever `only` limited this to;
    /// reads the accounts, changes nothing.
    pub fn plan_everything(&self) -> Result<Summary> {
        self.run_json("plan", self.plan_cmd(Mode::Apply, &[], &[])?)
    }

    /// The same plan as `plan(mode)`, kept in a file beside the state for `apply`.
    pub fn plan_to_apply(&self, mode: Mode) -> Result<Summary> {
        self.keep_plan(mode, self.targets)
    }

    /// The part of a plan that changes the objects at `targets`, kept for `apply` when `save`. The
    /// token that runs the tunnel is read with one of Cloudflare's: OpenTofu leaves an output as it
    /// was when what it is made from is no target. With none of them it is no target, for it would
    /// have the tunnel made. No target is no part, where OpenTofu would take it for the whole.
    pub fn plan_part(&self, targets: &[&str], save: bool) -> Result<Summary> {
        if targets.is_empty() {
            self.drop_plan()?;
            return Ok(Summary::default());
        }
        let mut targets = targets.to_vec();
        if targets
            .iter()
            .any(|target| target.starts_with("cloudflare_"))
        {
            targets.push(RUN_TOKEN_SOURCE);
        }
        if save {
            self.keep_plan(Mode::Apply, &targets)
        } else {
            self.run_json("plan", self.plan_cmd(Mode::Apply, &targets, &[])?)
        }
    }

    /// The plan that deletes the objects at `targets`, kept for `apply`. A plan of an apply limited
    /// to them would take in what they depend on, and delete a tunnel that is to go as well.
    pub fn plan_to_delete(&self, targets: &[&str]) -> Result<Summary> {
        // OpenTofu would take no target for the whole server.
        if targets.is_empty() {
            return Err(Error::failure("no object to delete was named"));
        }
        self.keep_plan(Mode::Destroy, targets)
    }

    // The plan kept is always the one whose summary is returned: an earlier one goes first, and one
    // that failed or changes nothing is not kept.
    fn keep_plan(&self, mode: Mode, targets: &[&str]) -> Result<Summary> {
        if let Some(dir) = self.state.parent() {
            DirBuilder::new()
                .recursive(true)
                .mode(0o700)
                .create(dir)
                .map_err(|e| Error::failure(format!("{}: {e}", dir.display())))?;
        }
        self.drop_plan()?;
        let out = format!("-out={}", self.plan_file().display());
        let planned = self.run_json("plan", self.plan_cmd(mode, targets, &[&out])?);
        if !planned.as_ref().is_ok_and(|summary| !summary.is_empty()) {
            self.drop_plan()?;
        }
        planned
    }

    fn drop_plan(&self) -> Result<()> {
        let plan = self.plan_file();
        match std::fs::remove_file(&plan) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(Error::failure(format!("{}: {e}", plan.display())))
            }
            _ => Ok(()),
        }
    }

    // In the server's folder, beside the state, and removed with the folder.
    fn plan_file(&self) -> PathBuf {
        self.state.with_extension("tfplan")
    }

    /// Applies the plan that was kept, and nothing else: with none kept it fails. The file is
    /// removed once the apply has run, since the state it was made from has moved on. What `tofu`
    /// said, as `said` takes it, is added to `lines` whether the apply succeeded or not, once
    /// `tofu` has ended.
    pub fn apply(&self, lines: &mut Vec<String>) -> Result<Summary> {
        let plan = self.plan_file();
        if !plan.exists() {
            return Err(Error::failure(
                "no plan of OpenTofu is kept, so nothing was applied: run the same again",
            ));
        }
        let args = ["apply", "-json", "-input=false", "-no-color"];
        let cmd = self.stated(&args, false, &[&plan.display().to_string()])?;
        let applied = self.runner.run(self.detached(cmd)).and_then(|out| {
            lines.extend(said(&out.stdout));
            judge("apply", &out, false)
        });
        let _ = std::fs::remove_file(&plan);
        applied
    }

    /// What the plan `plan_to_apply` kept does to the one object of type `kind`, as `tofu show`
    /// reads the plan file: its actions and its attributes before and after. `None` when the plan
    /// changes no such object, or changed nothing and was not kept. Called for a volume's stack
    /// only, whose attributes hold no secret.
    pub fn planned_change(&self, kind: &str) -> Result<Option<PlannedChange>> {
        let plan = self.plan_file();
        if !plan.exists() {
            return Ok(None);
        }
        let plan = plan.display().to_string();
        let out = self
            .runner
            .run(self.base(&["show", "-json", "-no-color", &plan])?)?;
        if out.status != 0 {
            return Err(failure("show", &out, Vec::new()));
        }
        let shown: Value = serde_json::from_slice(&out.stdout)
            .map_err(|_| Error::failure("tofu show did not answer in JSON"))?;
        let changes = shown["resource_changes"]
            .as_array()
            .cloned()
            .unwrap_or_default();
        Ok(changes
            .into_iter()
            .find(|c| c["type"] == kind && c["change"]["actions"] != serde_json::json!(["no-op"]))
            .map(|c| PlannedChange {
                actions: c["change"]["actions"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|a| a.as_str().map(str::to_owned))
                    .collect(),
                before: c["change"]["before"].clone(),
                after: c["change"]["after"].clone(),
            }))
    }

    /// Reads every object of the description from its vendor, changing nothing at the vendor:
    /// OpenTofu's `apply -refresh-only`. What it found is written to a copy of the state, beside
    /// it, and the state is left as it was: the caller looks at the copy and moves it over the
    /// state, or discards it, whichever the finding calls for. A copy that has lost an object the
    /// state holds (the vendor no longer lists it) must be discarded, never moved over the state:
    /// `VolumeDir::take_refreshed` is that rule for a volume. The copy is returned. It is written
    /// like an apply's state, so the run is detached like one, and what `tofu` said is added to
    /// `lines`.
    pub fn refresh(&self, lines: &mut Vec<String>) -> Result<PathBuf> {
        let copy = refreshed_copy(&self.state);
        // One an earlier run left is not this run's finding.
        let _ = std::fs::remove_file(&copy);
        let args = [
            "apply",
            "-refresh-only",
            "-auto-approve",
            "-json",
            "-input=false",
            "-no-color",
        ];
        let state_out = format!("-state-out={}", copy.display());
        let cmd = self.stated(&args, true, &[&state_out])?;
        let out = self.runner.run(self.detached(cmd))?;
        lines.extend(said(&out.stdout));
        judge("refresh", &out, false)?;
        Ok(copy)
    }

    /// Takes over an object that exists, as OpenTofu's own `import`: `address` is its place in
    /// the description and `id` the vendor's id for it. It changes the state like an apply, so it
    /// is detached like one.
    pub fn import(&self, address: &str, id: &str) -> Result<()> {
        let args = ["import", "-input=false", "-no-color"];
        let cmd = self.stated(&args, true, &[address, id])?;
        let out = self.runner.run(self.detached(cmd))?;
        if out.status == 0 {
            Ok(())
        } else {
            Err(failure("import", &out, Vec::new()))
        }
    }

    /// The token that runs the server's tunnel, from the state's outputs; none before the
    /// first apply or while no app is public.
    pub fn run_token(&self) -> Result<Option<Secret>> {
        if !self.state.exists() {
            return Ok(None);
        }
        let out = self
            .runner
            .run(self.stated(&["output", "-json", "-no-color"], false, &[])?)?;
        if out.status != 0 {
            return Err(failure("output", &out, Vec::new()));
        }
        let outputs: Value = serde_json::from_slice(&out.stdout)
            .map_err(|_| Error::failure("tofu output did not answer in JSON"))?;
        outputs[RUN_TOKEN]["value"]
            .as_str()
            .map(|token| Secret::token(token.to_owned()))
            .transpose()
    }
}
