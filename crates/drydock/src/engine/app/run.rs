//! The run of `AddApp`, `SwitchApp` and `RemoveApp`: the plan's steps in order, each its events,
//! and the record row at the end, also after a step failed or the run was stopped.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::paths::APP_USER_PREFIX;
use drydock_core::request::{Did, Outcome, WireToken};
use drydock_core::types::{ServerName, ServiceName};

use super::rows::{Built, request_for, target_of};
use super::switch::on_the_way;
use super::{Change, Job};
use crate::engine::event::{Ending, Event};
use crate::engine::plan::Plan;
use crate::engine::{Action, Engine, Prepared, Service, service};
use crate::model::App;
use crate::op::server::login_key_title;
use crate::remote::Remote;
use crate::store::Write;
use crate::tofu::Tofu;

// The run's events, and how it ends.
pub(in crate::engine) struct Course<'r> {
    out: &'r mut dyn FnMut(Event),
    stop: &'r dyn Fn() -> bool,
    ending: Ending,
    // The step whose start was sent last.
    started: Option<usize>,
}

impl<'r> Course<'r> {
    pub(in crate::engine) fn new(
        out: &'r mut dyn FnMut(Event),
        stop: &'r dyn Fn() -> bool,
    ) -> Course<'r> {
        Course {
            out,
            stop,
            ending: Ending::Done,
            started: None,
        }
    }

    pub(in crate::engine) fn emit(&mut self, event: Event) {
        (self.out)(event);
    }

    pub(in crate::engine) fn fail(&mut self, step: usize, message: String) {
        self.emit(Event::StepFailed { step, message });
        self.ending = Ending::Failed;
    }

    // Asks `stop` at the top of a step; true while the run goes on, false once it failed or was
    // stopped. A stop heard while the last step ran is never asked, so it ends done.
    pub(in crate::engine) fn asked(&mut self) -> bool {
        if self.ending == Ending::Done && (self.stop)() {
            self.ending = Ending::Stopped;
        }
        self.ending == Ending::Done
    }

    /// Whether a stop was asked for, of a run that goes on after a step that failed: such a run
    /// still ends as failed.
    pub(in crate::engine) fn stopped(&mut self) -> bool {
        let stopped = self.ending == Ending::Stopped || (self.stop)();
        if stopped && self.ending == Ending::Done {
            self.ending = Ending::Stopped;
        }
        stopped
    }

    /// Takes over how rows ended that told their own events.
    pub(in crate::engine) fn ended(&mut self, ending: Ending) {
        self.ending = ending;
    }

    pub(super) fn go_on(&self) -> bool {
        self.ending == Ending::Done
    }

    // Sends the start of `step`, unless the entry write already sent it.
    pub(in crate::engine) fn start(&mut self, step: usize) {
        if self.started != Some(step) {
            self.started = Some(step);
            self.emit(Event::StepStarted { step });
        }
    }

    // One plan step of one piece of work; whether the run goes on.
    pub(in crate::engine) fn step(&mut self, at: usize, work: impl FnOnce() -> Result<()>) -> bool {
        self.did(at, work);
        self.go_on()
    }

    // The same; whether this step was done, for a run that goes on after one that failed.
    pub(in crate::engine) fn did(&mut self, at: usize, work: impl FnOnce() -> Result<()>) -> bool {
        self.start(at);
        match work() {
            Ok(()) => {
                self.emit(Event::StepDone { step: at });
                true
            }
            Err(e) => {
                self.fail(at, e.message);
                false
            }
        }
    }

    // What the server did: its steps are the output of the server's row, and one note counts
    // them.
    pub(in crate::engine) fn tell_the_server(
        &mut self,
        outcome: &Outcome,
        server: &ServerName,
        step: usize,
    ) {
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
                message: match outcome.steps.len() {
                    1 => format!("{server} ran 1 step"),
                    n => format!("{server} ran {n} steps"),
                },
            });
        }
        for message in &outcome.notes {
            self.emit(Event::Note {
                message: message.clone(),
            });
        }
    }

    pub(in crate::engine) fn finish(&mut self) -> Ending {
        self.emit(Event::Finished {
            ending: self.ending,
        });
        self.ending
    }
}

// A plan made again under the lock the run holds is run only when it is the plan shown and no
// earlier run has left something to store first; `None` when no such plan is made any more.
pub(in crate::engine) fn refuse_unless_shown(
    held: &Prepared,
    planned: Option<&Plan>,
    shown: &Plan,
) -> Result<()> {
    if held.left.is_none() && planned == Some(shown) {
        return Ok(());
    }
    Err(Error::failure(
        "the plan changed since it was shown; nothing was done: open it again",
    ))
}

// Every address row is done: by the one apply, or because nothing was left for it.
pub(super) fn end_the_address_rows(built: &Built, c: &mut Course) {
    for step in built.apply.clone() {
        c.start(step);
        c.emit(Event::StepDone { step });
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
            refuse_unless_shown(&held, Some(&left), shown)?;
            return self.finish_removal(&job, &left, emit, stop);
        }
        let (login, tofu, built) = self.build_app(&lock, &held, &job, true)?;
        refuse_unless_shown(&held, Some(&built.plan), shown)?;
        let remote = Remote::new(&login);
        let mut c = Course::new(emit, stop);
        // A stop heard before the first step leaves nothing written.
        if !c.asked() {
            return Ok(c.finish());
        }
        // The first thing an add writes is the app's entry, so a half-added app is in the
        // record and a rerun finishes it; a switch writes there what it turns on. The first step
        // starts before it, so a stop heard while the entry is written is told that the run stops
        // after this step.
        let entry = held.record.apps.get(job.app);
        let first = match &job.change {
            Change::Add(wanted) => entry.is_none().then(|| wanted.clone()),
            Change::Switch(wanted) => entry
                .map(|entry| on_the_way(entry, wanted))
                .filter(|on_the_way| entry != Some(on_the_way)),
            Change::Remove { .. } => None,
        };
        if let Some(entry) = first {
            c.start(0);
            if let Err(e) = self.write_entry(&mut held, &job, Some(entry)) {
                c.fail(0, e.message.clone());
                return Err(e);
            }
        }
        let record_written = match &job.change {
            Change::Add(wanted) => {
                // The stop is asked after the key and after the addresses, each only when its
                // step ran.
                let key_done = !built.makes_key
                    || (c.step(0, || self.key_pair(&mut held, &job, wanted)) && c.asked());
                if key_done
                    && (built.apply.is_empty()
                        || (self.apply_address(&mut held, &tofu, action, &built, &mut c)
                            && c.asked()))
                {
                    self.call_server(&mut held, &job, &remote, &built, &mut c);
                }
                self.wait_if_private(&held, &job, &remote, &built, &mut c);
                Ok(())
            }
            Change::Switch(wanted) => {
                if self.move_addresses(
                    &lock, &mut held, &job, tofu, action, &remote, &built, &mut c,
                ) {
                    self.call_server(&mut held, &job, &remote, &built, &mut c);
                }
                let written = self.record_the_switch(&mut held, &job, wanted, &c);
                if written.is_ok() {
                    self.wait_if_private(&held, &job, &remote, &built, &mut c);
                }
                written
            }
            Change::Remove { .. } => {
                if self.move_addresses(
                    &lock, &mut held, &job, tofu, action, &remote, &built, &mut c,
                ) {
                    self.remove(&mut held, &job, &remote, &built, &mut c)
                } else {
                    Ok(())
                }
            }
        };
        // Nothing is written here: the steps before did it. A remove's entry that could not be
        // taken out, or what a switch turned off, is this row's failure. The row closes the
        // run, so what was done is told.
        let record = built.plan.steps.len() - 1;
        c.step(record, || record_written);
        if matches!(job.change, Change::Add(_)) && c.go_on() {
            c.emit(Event::Note {
                message: format!(
                    "To log in: ssh {APP_USER_PREFIX}{app}@{server}   key: 1Password item \"{title}\"",
                    app = job.app,
                    server = job.server,
                    title = login_key_title(job.server, job.app),
                ),
            });
        }
        Ok(c.finish())
    }

    // The one before the last row waits for a private name's Service to answer, which is asked
    // after the server's call.
    fn wait_if_private(
        &self,
        held: &Prepared,
        job: &Job,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) {
        let name = job.wanted().and_then(|wanted| wanted.private.as_ref());
        if let Some((at, name)) = built.wait.zip(name).filter(|_| c.asked()) {
            self.wait_for_service(held, job, remote, name, at, c);
        }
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
            ..held.record.apps.get(job.app).unwrap_or(wanted).clone()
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
            Ok(()) => end_the_address_rows(built, c),
            Err(e) => c.fail(rows.start, e.message),
        }
        c.go_on()
    }

    // The server's row is started and the call made; the row is done, or fails with what the
    // server's program says, and the server's own steps are told as its output.
    pub(super) fn call_server(
        &self,
        held: &mut Prepared,
        job: &Job,
        remote: &Remote,
        built: &Built,
        c: &mut Course,
    ) {
        let Some(at) = built.server_rows.clone().next() else {
            return;
        };
        c.emit(Event::StepStarted { step: at });
        let applied = request_for(&held.record, job, false, held.storage.clone()).and_then(|mut request| {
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
            if built.needs_tokens {
                self.add_kept_tokens(job.server, &mut request)?;
            }
            remote.apply(&request)
        });
        let outcome = match applied {
            Ok(outcome) => outcome,
            Err(e) => {
                c.fail(at, e.message);
                return;
            }
        };
        c.tell_the_server(&outcome, job.server, at);
        match outcome.failed {
            Some(failure) => {
                // The step that broke is not among the steps the server lists as done.
                c.emit(Event::Output {
                    step: at,
                    line: format!("{} failed", target_of(&failure.step, failure.app.as_ref())),
                });
                c.fail(at, failure.message);
            }
            None => c.emit(Event::StepDone { step: at }),
        }
    }
}
