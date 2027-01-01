//! `drydock server new`, `destroy`, `update` and `restart`: the engine's plan and run, printed as lines and
//! asked about once. `drive` does the same for an app's action and a volume's.

use std::fmt::Display;
use std::io::{BufRead, Write};

use drydock_core::cli::{Spec, parse as read};
use drydock_core::error::{Error, Result};
use drydock_core::process::Runner;
use drydock_core::types::{ServerName, VendorWord, VolumeKind, VolumeName};

use super::ask::{confirm, confirm_name, type_name};
use super::{interrupt, toolchain};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::{Plan, StorageChoice, Verb};
use crate::engine::{Action, Engine};
use crate::remote::plain;

const USAGE: &str = "usage: drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]\n       drydock server destroy <name> [--purge] [--dry-run] [--yes] [--json]\n       drydock server update <name> [--dry-run] [--yes] [--json]\n       drydock server restart <name> [--dry-run] [--yes] [--json]\n       drydock update\n       drydock --version";

const OPTIONS: Spec = Spec {
    flags: &["dry-run", "yes", "json", "purge", "standard"],
    valued: &["region", "size", "storage"],
    positionals: 0..=usize::MAX,
};

/// A command line that is accepted: nothing has been read or touched to accept it.
#[derive(Debug, PartialEq, Eq)]
pub struct Request<A = Action> {
    pub action: A,
    pub dry_run: bool,
    pub yes: bool,
    pub json: bool,
}

/// How a person says yes to an order.
pub enum Yes<'a> {
    /// `y`, or `--yes`.
    Asked,
    /// The name typed, or `--yes`.
    Name(&'a str),
    /// The name typed on a terminal, whatever else is given: for what deletes data.
    NameTyped(&'a str),
}

/// What `drive` plans, asks about and runs: a server's or an app's action, a volume's, or this
/// Mac's toolchain.
pub trait Order {
    fn plan(&self, engine: &Engine) -> Result<Plan>;

    fn run(
        &self,
        engine: &Engine,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending>;

    /// What the rows of the machine's own part name in their left column.
    fn subject(&self) -> &dyn Display;

    fn yes(&self) -> Yes<'_>;

    /// What `Yes::Asked` asks.
    fn question(&self) -> String {
        "Do this?".to_owned()
    }

    /// A volume the plan deletes besides, whose name is typed as well: `Yes::NameTyped`'s rule.
    fn also_typed<'p>(&self, plan: &'p Plan) -> Option<&'p str> {
        let _ = plan;
        None
    }

    /// Whether a plan that changes nothing ends there: an update's does.
    fn may_change_nothing(&self) -> bool {
        false
    }

    /// Whether the engine needs the operator item: this Mac's toolchain reads no account's key.
    fn reads_the_operator_item(&self) -> bool {
        true
    }
}

impl Order for Action {
    fn plan(&self, engine: &Engine) -> Result<Plan> {
        engine.plan(self)
    }

    fn run(
        &self,
        engine: &Engine,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        engine.run(self, shown, emit, stop)
    }

    fn subject(&self) -> &dyn Display {
        self.name()
    }

    fn may_change_nothing(&self) -> bool {
        matches!(self, Action::Update { .. })
    }

    fn yes(&self) -> Yes<'_> {
        match self {
            Action::Destroy { name, .. } => Yes::Name(name.as_str()),
            Action::New { .. }
            | Action::Update { .. }
            | Action::Restart { .. }
            | Action::AddApp { .. }
            | Action::SwitchApp { .. }
            | Action::RemoveApp { .. }
            | Action::Toolchain { .. }
            | Action::Secrets { .. } => Yes::Asked,
        }
    }

    fn question(&self) -> String {
        match self {
            Action::Restart { name } => {
                format!("Restart {name} now? Its apps go down for a moment.")
            }
            _ => "Do this?".to_owned(),
        }
    }

    fn also_typed<'p>(&self, plan: &'p Plan) -> Option<&'p str> {
        plan.steps.iter().find_map(|s| s.deletes_a_volume())
    }
}

pub fn parse(args: &[String]) -> Result<Request> {
    let toolchain::Lists {
        rest,
        profiles,
        packages,
    } = toolchain::lists(&OPTIONS, args)?;
    let parsed = read(&OPTIONS, rest.into_iter())?;
    let [command, name] = parsed.positionals.as_slice() else {
        return Err(Error::usage(USAGE));
    };
    let vendor_word = |option: &str| {
        parsed
            .values
            .get(option)
            .map(|v| VendorWord::try_from(v.clone()).map_err(Error::usage))
            .transpose()
    };
    let name = ServerName::try_from(name.clone()).map_err(Error::usage)?;
    let purge = parsed.flags.contains("purge");
    let standard = parsed.flags.contains("standard");
    let storage = parsed.values.get("storage");
    // `destroy`, `update` and `restart` take none of the options that `new` does.
    let only_flags = !standard
        && profiles.is_none()
        && packages.is_none()
        && ["region", "size", "storage"]
            .iter()
            .all(|option| !parsed.values.contains_key(*option));
    let action = match command.as_str() {
        "new" if !purge && (storage.is_some() || !standard) => Action::New {
            name,
            region: vendor_word("region")?,
            size: vendor_word("size")?,
            storage: storage
                .map(|word| storage_choice(word, standard))
                .transpose()?,
            profiles,
            packages,
        },
        "destroy" if only_flags => Action::Destroy { name, purge },
        "update" if only_flags && !purge => Action::Update { name },
        "restart" if only_flags && !purge => Action::Restart { name },
        _ => return Err(Error::usage(USAGE)),
    };
    Ok(Request {
        action,
        dry_run: parsed.flags.contains("dry-run"),
        yes: parsed.flags.contains("yes"),
        json: parsed.flags.contains("json"),
    })
}

// A number is the size in GB of a new volume, named after the server; a name is a free volume
// drydock holds. `--standard` is the kind of a new one only.
fn storage_choice(word: &str, standard: bool) -> Result<StorageChoice> {
    if let Ok(size_gb) = word.parse::<u32>() {
        let kind = if standard {
            VolumeKind::Standard
        } else {
            VolumeKind::Performance
        };
        return Ok(StorageChoice::New { size_gb, kind });
    }
    if standard {
        return Err(Error::usage(
            "--standard is the kind of a new volume: give --storage its size in GB",
        ));
    }
    VolumeName::try_from(word.to_owned())
        .map(StorageChoice::Existing)
        .map_err(Error::usage)
}

fn emit(out: &mut impl Write, text: &str) -> Result<()> {
    writeln!(out, "{text}").map_err(|e| Error::failure(format!("cannot write the output: {e}")))
}

// The text of an event; none for a step's output, which only `--json` carries. A message can
// quote what OpenTofu or a vendor said, so its control characters are replaced as in a step's
// output; `--json` escapes them.
fn event_line(event: &Event, plan: &Plan, name: &dyn Display, json: bool) -> Option<String> {
    if json {
        return Some(serde_json::to_string(event).expect("an event is JSON"));
    }
    let total = plan.steps.len();
    match event {
        Event::Preparing => Some("prepare".to_owned()),
        Event::StepStarted { step } => {
            let s = &plan.steps[*step];
            Some(format!(
                "{}/{total} {} {} {}",
                step + 1,
                s.place(name),
                s.verb,
                s.target
            ))
        }
        Event::StepDone { step } => Some(format!("{}/{total} done", step + 1)),
        Event::StepFailed { step, message } => {
            Some(format!("{}/{total} failed: {}", step + 1, plain(message)))
        }
        Event::StepByHand { step } => Some(format!("{}/{total} by hand", step + 1)),
        Event::Output { .. } => None,
        Event::Note { message } => Some(format!("note: {}", plain(message))),
        Event::Finished { ending } => Some(format!("finished: {ending}")),
    }
}

/// The plan as the plain command prints it: its rows, each with its `note:` footnote under it
/// when it has one, then each distinct undo sentence once.
pub fn plan_lines(plan: &Plan, name: &dyn Display) -> String {
    let mut lines = vec![plan.title.clone()];
    let mut undo: Vec<&str> = Vec::new();
    for (n, step) in plan.steps.iter().enumerate() {
        lines.push(format!(
            "{}. {} {} {}",
            n + 1,
            step.place(name),
            step.verb,
            step.target
        ));
        if let Some(footnote) = &step.footnote {
            lines.push(format!("note: {footnote}"));
        }
        if let Some(word) = step.undo.as_deref()
            && !undo.contains(&word)
        {
            undo.push(word);
        }
    }
    if !undo.is_empty() {
        lines.push(format!("Undo: {}", undo.join("; ")));
    }
    lines.join("\n")
}

/// Plans and shows the plan (stops there with `--dry-run`), asks once (for a destroy, the
/// name typed), runs, and prints each event. An update that changes nothing is reported
/// as that and neither asked about nor run. A run that does not end done is an error.
pub fn drive<A: Order>(
    request: &Request<A>,
    runner: &Runner,
    engine: &Engine,
    terminal: bool,
    input: &mut impl BufRead,
    out: &mut impl Write,
) -> Result<()> {
    interrupt::planning(true);
    let planned = request.action.plan(engine);
    interrupt::planning(false);
    // A Ctrl-C while planning cancelled the work: the plan's error says nothing a person needs.
    if interrupt::asked() {
        return Err(interrupt::stopped());
    }
    let plan = planned?;
    let shown = if request.json {
        serde_json::to_string(&plan).expect("a plan is JSON")
    } else {
        plan_lines(&plan, request.action.subject())
    };
    emit(out, &shown)?;
    // A plan that changes nothing asks nothing; a script reads the plan alone.
    if request.action.may_change_nothing() && plan.changes_nothing() {
        let by_hand = plan.steps.iter().any(|step| step.verb == Verb::ByHand);
        let said = if by_hand {
            "nothing drydock can change: what is left is by hand"
        } else {
            "nothing to change"
        };
        return if request.json {
            Ok(())
        } else {
            emit(out, said)
        };
    }
    if request.dry_run {
        return Ok(());
    }
    // A script reads a `--json` run: nothing is asked of it.
    let asked = terminal && !request.json;
    let confirmed = match request.action.yes() {
        Yes::Asked => confirm(&request.action.question(), request.yes, asked, input, out)?,
        Yes::Name(name) => confirm_name(name, request.yes, asked, input, out)?,
        Yes::NameTyped(name) => type_name(name, asked, input, out)?,
    };
    let confirmed = confirmed
        && match request.action.also_typed(&plan) {
            Some(volume) => type_name(volume, asked, input, out)?,
            None => true,
        };
    if !confirmed {
        return emit(out, "Nothing was done.");
    }
    let mut broken = None;
    let mut begun = false;
    interrupt::begin_run(runner);
    let ending = request.action.run(
        engine,
        &plan,
        &mut |event| {
            match event {
                // Once a step has started (also one a killed run left, recorded), a stop is not "before" the first step.
                Event::Preparing if !begun => interrupt::preparing(),
                Event::StepStarted { .. } => {
                    begun = true;
                    interrupt::step_started();
                }
                _ => {}
            }
            if let Some(line) = event_line(&event, &plan, request.action.subject(), request.json)
                && let Err(e) = emit(out, &line)
            {
                broken.get_or_insert(e);
            }
        },
        &interrupt::asked,
    )?;
    if let Some(e) = broken {
        return Err(e);
    }
    match ending {
        Ending::Done => Ok(()),
        Ending::Failed => Err(Error::failure(
            "the run failed: run the same command again to finish it",
        )),
        Ending::Stopped if begun => Err(Error::failure(
            "the run stopped after a step: run the same command again to finish it",
        )),
        Ending::Stopped => Err(Error::failure(
            "the run stopped before the first step: nothing was changed or recorded; run the same command again",
        )),
    }
}
