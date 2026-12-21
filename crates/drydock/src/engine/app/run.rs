//! The run of `AddApp` and `RemoveApp`: the plan's steps in order, each its events, and the
//! record row at the end, also after a step failed or the run was stopped.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::paths::APP_USER_PREFIX;
use drydock_core::request::{Did, Outcome, WireToken};
use drydock_core::types::{AppName, ServerName, ServiceName, StepName};

use super::rows::{Built, request_for, target_of};
use super::{Change, Job};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Action, Engine, Prepared, Service, service};
use crate::model::App;
use crate::op::server::login_key_title;
use crate::remote::{Planned, Remote};
use crate::store::Write;
use crate::tofu::Tofu;

// The run's events, and how it ends.
pub(super) struct Course<'r> {
    out: &'r mut dyn FnMut(Event),
    stop: &'r dyn Fn() -> bool,
    ending: Ending,
    // The step whose start was sent last.
    started: Option<usize>,
}

impl<'r> Course<'r> {
    pub(super) fn new(out: &'r mut dyn FnMut(Event), stop: &'r dyn Fn() -> bool) -> Course<'r> {
        Course {
            out,
            stop,
            ending: Ending::Done,
            started: None,
        }
    }

    pub(super) fn emit(&mut self, event: Event) {
        (self.out)(event);
    }

    fn fail(&mut self, step: usize, message: String) {
        self.emit(Event::StepFailed { step, message });
        self.ending = Ending::Failed;
    }

    // Asks `stop` at the top of a step; true while the run goes on, false once it failed or was
    // stopped. A stop heard while the last step ran is never asked, so it ends done.
    pub(super) fn asked(&mut self) -> bool {
        if self.ending == Ending::Done && (self.stop)() {
            self.ending = Ending::Stopped;
        }
        self.ending == Ending::Done
    }

    pub(super) fn go_on(&self) -> bool {
        self.ending == Ending::Done
    }

    // Sends the start of `step`, unless the entry write already sent it.
    fn start(&mut self, step: usize) {
        if self.started != Some(step) {
            self.started = Some(step);
            self.emit(Event::StepStarted { step });
        }
    }

    // One plan step of one piece of work; whether the run goes on.
    pub(super) fn step(&mut self, at: usize, work: impl FnOnce() -> Result<()>) -> bool {
        self.start(at);
        match work() {
            Ok(()) => self.emit(Event::StepDone { step: at }),
            Err(e) => self.fail(at, e.message),
        }
        self.go_on()
    }

    // What the server did on an install, which the plan could not list: its steps are the output
    // of the install row, and one note counts them.
    fn note_the_server(&mut self, outcome: Outcome, server: &ServerName, step: usize) {
        for done in &outcome.steps {
            let did = match done.did {
                Did::Created => "created",
                Did::Changed => "changed",
                Did::Removed => "removed",
                Did::Unchanged => "unchanged",
            };
            let target = target_of(&done.step, done.app.as_ref());
            self.emit(Event::Output {
                step,
                line: format!("{target} {did}"),
            });
        }
        if !outcome.steps.is_empty() {
            self.emit(Event::Note {
                message: format!("{server} ran {} steps", outcome.steps.len()),
            });
        }
        for message in outcome.notes {
            self.emit(Event::Note { message });
        }
    }

    pub(super) fn finish(&mut self) -> Ending {
        self.emit(Event::Finished {
            ending: self.ending,
        });
        self.ending
    }
}

// A plan made again under the lock the run holds is run only when it is the plan shown and no
// earlier run has left something to store first.
pub(super) fn refuse_unless_shown(held: &Prepared, planned: &Plan, shown: &Plan) -> Result<()> {
    if held.left.is_none() && planned == shown {
        return Ok(());
    }
    Err(Error::failure(
        "the plan changed since it was shown; nothing was done: open it again",
    ))
}

// What the person does for a row they approve by hand, in the words of the row: where, and that
// the tailnet's policy may have done it already.
fn console_note(row: &str) -> String {
    let (what, unless) = row.split_once(", unless ").unwrap_or((row, ""));
    let what = what.replace(" as host ", " as the host ");
    match unless {
        "" => format!("{what} in Tailscale's console"),
        policy => format!("{what} in Tailscale's console, unless {policy} automatically"),
    }
}

impl<'a> Engine<'a> {
    pub(in crate::engine) fn run_app(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let lock = self.workdir.lock()?;
        let mut held = self.prepare(&lock, action)?;
        let job = Job::of(action, &held.record)?;
        if let Some(left) = self.leftovers(&held, &job)? {
            refuse_unless_shown(&held, &left, shown)?;
            return self.finish_removal(&job, emit, stop);
        }
        let (login, tofu, built) = self.build_app(&lock, &held, &job, true)?;
        refuse_unless_shown(&held, &built.plan, shown)?;
        let remote = Remote::new(&login);
        let mut c = Course::new(emit, stop);
        // A stop heard before the first step leaves nothing written.
        if !c.asked() {
            return Ok(c.finish());
        }
        let entry_out = match &job.change {
            // The first thing an add writes is the app's entry, so a half-added app is in the
            // record and a rerun finishes it. The first step starts before it, so a stop heard
            // while the entry is written is told that the run stops after this step.
            Change::Add(wanted) => {
                if !held.record.apps.contains_key(job.app) {
                    c.start(0);
                    if let Err(e) = self.write_entry(&mut held, &job, Some(wanted.clone())) {
                        c.fail(0, e.message.clone());
                        return Err(e);
                    }
                }
                // The stop is asked after the key and after the addresses, each only when its
                // step ran.
                let key_done = !built.makes_key
                    || (c.step(0, || self.key_pair(&mut held, &job, wanted)) && c.asked());
                if key_done
                    && (built.apply.is_empty()
                        || (self.apply_address(&mut held, &tofu, action, &built, &mut c)
                            && c.asked()))
                {
                    for step in built.by_hand.clone() {
                        c.emit(Event::StepByHand { step });
                        c.emit(Event::Note {
                            message: console_note(&built.plan.steps[step].target),
                        });
                    }
                    self.call_server(&mut held, &job, &remote, &built, &mut c);
                }
                // The one before the last row waits for a private name's Service to answer,
                // which is asked after the server's call.
                if let Some((at, name)) = built
                    .wait
                    .zip(wanted.private.as_ref())
                    .filter(|_| c.asked())
                {
                    self.wait_for_service(&held, &job, &remote, name, at, &mut c);
                }
                Ok(())
            }
            Change::Remove { .. } => {
                if self.take_down_addresses(&mut held, &tofu, action, &remote, &built, &mut c) {
                    self.remove(&mut held, &job, &remote, &built, &mut c)
                } else {
                    Ok(())
                }
            }
        };
        // An add writes nothing here: the entry and its key were written by the steps before. A
        // remove's entry that could not be taken out is this row's failure. The row closes the
        // run, so what was done is told.
        let record = built.plan.steps.len() - 1;
        c.step(record, || entry_out);
        if job.wanted().is_some() && c.go_on() {
            c.emit(Event::Note {
                message: format!(
                    "To deploy: ssh {APP_USER_PREFIX}{app}@{server}   key: 1Password item \"{title}\"",
                    app = job.app,
                    server = job.server,
                    title = login_key_title(job.server, job.app),
                ),
            });
        }
        Ok(c.finish())
    }

    // Looks at the Service's name until it answers, the window ends or a stop is heard, telling
    // what the look finds each time that changes.
    fn wait_for_service(
        &self,
        held: &Prepared,
        job: &Job,
        remote: &Remote,
        name: &ServiceName,
        at: usize,
        c: &mut Course,
    ) {
        c.start(at);
        let host = format!("{name}.{}", held.settings.tailnet);
        let end = Instant::now() + self.service_window;
        let mut seen = None;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            let look = match self.service_check {
                Some(check) => check(&host),
                None => match service::answers_over_https(self.runner, &host, left) {
                    Ok(look) => look,
                    Err(e) => {
                        c.fail(at, e.to_string());
                        return;
                    }
                },
            };
            let (seen_now, failure) = match look {
                Service::Answers => {
                    c.emit(Event::StepDone { step: at });
                    return;
                }
                Service::NameUnresolved => (
                    "the name does not resolve yet (usually its host is not approved)",
                    format!(
                        r#"the name {host} does not resolve yet: usually its host is not approved: unless the tailnet's policy approves it automatically, approve {} as the host of Service "{name}" in Tailscale's console, then run the same command again"#,
                        job.server
                    ),
                ),
                Service::NotAnswering => (
                    "approved, not answering (port 443)",
                    format!(
                        "{host} resolves but port 443 does not answer: usually the policy has no grant from this Mac to the apps' tag: check the grant line of your policy, then run the same command again"
                    ),
                ),
            };
            if seen != Some(seen_now) {
                seen = Some(seen_now);
                c.emit(Event::Note {
                    message: format!(r#"Service "{name}": {seen_now}"#),
                });
            }
            if Instant::now() >= end {
                // A name that never resolves is blamed on the policy only when the server is up.
                let failure = if remote.answers() {
                    failure
                } else {
                    format!(
                        "no response from {}\nCheck that it is online, then run again",
                        job.server
                    )
                };
                c.fail(at, failure);
                return;
            }
            if (c.stop)() {
                c.emit(Event::StepFailed {
                    step: at,
                    message: format!(
                        r#"stopped while waiting for Service "{name}": run the same command again to wait for it again"#
                    ),
                });
                c.ending = Ending::Stopped;
                return;
            }
            thread::sleep(self.service_pause);
        }
    }

    // Puts the app's entry in the record the store holds, or takes it out when there is none,
    // and in `held`.
    pub(super) fn write_entry(
        &self,
        held: &mut Prepared,
        job: &Job,
        entry: Option<App>,
    ) -> Result<()> {
        let mut record = held.record.clone();
        match entry {
            Some(entry) => record.apps.insert(job.app.clone(), entry),
            None => record.apps.remove(job.app),
        };
        self.store.write(Write {
            server: job.server.clone(),
            record: record.clone(),
            state: None,
        })?;
        held.record = record;
        Ok(())
    }

    // The public half is the entry's key; the entry is written with it, which makes the key
    // item and the record agree before the server is asked for anything.
    fn key_pair(&self, held: &mut Prepared, job: &Job, wanted: &App) -> Result<()> {
        let public = self.login_key(job)?;
        let keyed = App {
            login_key: Some(public),
            ..wanted.clone()
        };
        self.write_entry(held, job, Some(keyed))
    }

    // OpenTofu's one apply does every address row; its lines are told on the first, and the
    // other rows have nothing left to do. Whether the run goes on.
    pub(super) fn apply_address(
        &self,
        held: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        built: &Built,
        c: &mut Course,
    ) -> bool {
        let rows = built.apply.clone();
        c.start(rows.start);
        match self.apply(held, tofu, action, false, rows.start, &mut *c.out) {
            Ok(()) => rows.for_each(|step| {
                c.start(step);
                c.emit(Event::StepDone { step });
            }),
            Err(e) => c.fail(rows.start, e.message),
        }
        c.go_on()
    }

    // The first server step is started, the call is made, and then its answer is told in plan
    // order: each step is started and ended in turn up to the one the failure is on, which
    // fails; the steps after it are never reached and have no event.
    pub(super) fn call_server(
        &self,
        held: &mut Prepared,
        job: &Job,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) {
        let range = built.server_rows.clone();
        if range.is_empty() {
            return;
        }
        c.emit(Event::StepStarted { step: range.start });
        let applied = request_for(&held.record, job, false).and_then(|mut request| {
            request.tunnel_token = match held.run_token.take() {
                Some(token) => Some(WireToken::from_secret(&token)?),
                None => built.token.clone(),
            };
            if job.wanted().is_some_and(|w| w.public.is_some()) && request.tunnel_token.is_none() {
                return Err(Error::failure(format!(
                    "OpenTofu's output has no run token for the tunnel of {}: nothing was started on the server; run the same command again",
                    job.server
                )));
            }
            remote.apply(&request)
        });
        let outcome = match applied {
            Ok(outcome) => outcome,
            Err(e) => {
                c.fail(range.start, e.message);
                return;
            }
        };
        // The plan step the server's step and app name, if there is one.
        let plan_step = |step: &StepName, app: Option<&AppName>| {
            built
                .server_step_names
                .iter()
                .position(|(name, of)| name == step && of.as_ref() == app)
                .map(|i| range.start + i)
        };
        let listed: Vec<usize> = outcome
            .steps
            .iter()
            .filter_map(|done| plan_step(&done.step, done.app.as_ref()))
            .collect();
        // The server names a step by its program's phase, which the plan's rows may not match, so
        // a failure that names no plan step goes on a position derived from the plan's order, not
        // on the server's word: the first step the answer does not list, or the last when it
        // lists all. It assumes the server goes in plan order.
        let failure = outcome.failed.as_ref().map(|f| {
            let at = plan_step(&f.step, f.app.as_ref())
                .or_else(|| range.clone().find(|step| !listed.contains(step)))
                .unwrap_or(range.end - 1);
            (at, f.message.clone())
        });
        for step in range.clone() {
            if step != range.start {
                c.emit(Event::StepStarted { step });
            }
            if let Some((_, message)) = failure.as_ref().filter(|(at, _)| *at == step) {
                c.fail(step, message.clone());
                break;
            }
            c.emit(Event::StepDone { step });
        }
        if matches!(built.planned, Planned::NotInstalled) {
            c.note_the_server(outcome, job.server, range.start);
        }
    }
}
