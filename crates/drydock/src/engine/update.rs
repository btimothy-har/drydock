//! `Update`: one plan and one run for all that a made server is brought up to date with. In the
//! order of the run: drydock's own program and setup on the server, Ubuntu's packages and
//! Tailscale, the toolchain, and what differs from the recipe, which goes last because Vultr may
//! restart the machine for it. What drydock never does, such as replacing the machine or removing
//! a package somebody installed, is a row left to a person, and the run says it again at its end. So
//! is a part that cannot be planned. A part that fails does not keep the others from running.
//!
//! The server updates its packages and Tailscale by itself, and its connection drops on the way.
//! drydock looks at it over a new login each time, and once the server waits for it, sends the
//! word that keeps the new Tailscale: the login the word goes over is what proves that somebody
//! can still get in. An update already under way is followed, never started again.

use std::thread;
use std::time::Instant;

use drydock_core::error::{Error, Result};
use drydock_core::request::{Did, Request, WireToken};
use drydock_core::system::{PackageList, Stage, SystemStatus, TailscaleStep, UbuntuStage};
use drydock_core::types::{AppName, DeployKey, ServerName, TailscaleVersion};

use super::app::rows::{PLACEHOLDER_KEY, target_of};
use super::app::run::{Course, refuse_unless_shown};
use super::destroy::any_public;
use super::event::{Ending, Event};
use super::move_volume::refuse_in_a_move;
use super::plan::{
    Account, OLD_SSH_KEY, PACKAGES, Plan, SERVER_INSTALL, SSH_KEY, Step, TAILSCALE, TOOLCHAIN,
    UNDER_WAY, Verb,
};
use super::toolchain::{Switch, row};
use super::{Action, Engine, Prepared, server_counts};
use crate::op::server::login_key_title;
use crate::remote::{Planned, Remote};
use crate::server_request::request_of;
use crate::tailscale_pin::TailscalePin;
use crate::tofu::address::{describe, first_address, outside};
use crate::tofu::{Mode, SERVER_OWN, Tofu};
use crate::workdir::Lock;

fn noted(step: Step, footnote: impl Into<String>) -> Step {
    Step {
        footnote: Some(footnote.into()),
        ..step
    }
}

fn server_row(verb: Verb, target: String) -> Step {
    row(Account::Server, verb, target)
}

/// What a run is made from, beside the rows.
struct Built<'a> {
    plan: Plan,
    tofu: Tofu<'a>,
    request: Request,
    pin: TailscalePin,
    // None when the toolchain is left to a person.
    switch: Option<Switch>,
    status: Option<SystemStatus>,
    // Where each part's rows begin; a part without a row has none.
    follow: Option<usize>,
    server: Option<usize>,
    new_keys: Vec<NewKey>,
    // The packages' row; Tailscale's is the one after it.
    system: Option<usize>,
    // None when the whole server is left to a person, on the first row.
    toolchain: Option<usize>,
    recipe: Option<usize>,
}

/// An app whose login key is still in a note of an older drydock, and gets a new pair.
struct NewKey {
    app: AppName,
    // Whether the record already has the new key, from a run that was cut.
    recorded: bool,
    // The row that makes it; none when it is recorded.
    make: Option<usize>,
    // The row that removes the note, once the server has the new key.
    remove: usize,
}

/// The rows an update of the system is told on.
#[derive(Clone, Copy)]
struct Rows {
    // The row of the packages; none when they are left to a person, or have no row of their own.
    packages: Option<usize>,
    tailscale: usize,
    // Whether the row of Tailscale stands for the packages too: an update already under way.
    whole: bool,
}

/// What the server has after its setup.
struct Setup {
    // The current program: a setup that fails leaves it there, and what needs only that goes on.
    current: bool,
    // All of the request.
    done: bool,
}

impl<'a> Engine<'a> {
    pub(super) fn update_plan(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        shown: Option<&[Step]>,
    ) -> Result<Plan> {
        Ok(self.build_update(lock, p, action, shown, false)?.plan)
    }

    // `shown` is the plan a person said yes to, when this one is made again for its run. The rows
    // of the packages and of an update under way are taken from it: the server installs what is
    // current when it gets there, and an update may have ended since. OpenTofu's plan is kept to
    // apply when `save`.
    fn build_update(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        shown: Option<&[Step]>,
        save: bool,
    ) -> Result<Built<'a>> {
        let name = action.name();
        let (tofu, recipe_rows) = self.recipe_rows(lock, p, action, save)?;
        let mut request = request_of(&p.record, p.storage.clone());
        if any_public(&p.record.apps) {
            request.tunnel_token = (tofu.run_token()?.as_ref())
                .map(WireToken::from_secret)
                .transpose()?;
        }
        let mut new_keys = self.new_keys(p, name, &mut request)?;
        let login = self.admin_login(p, name)?;
        let remote = Remote::new(&login);
        let pin = self.main_pin.tailscale(self.runner)?;
        let title = format!(
            "Update server {name} ({}, {})",
            p.record.region, p.record.size
        );
        refuse_in_a_move(&remote, p.storage.as_ref(), p.beside.as_ref())?;
        let looked = (remote.system_status())
            .and_then(|status| remote.plan(&request).map(|planned| (status, planned)));
        let (status, planned) = match looked {
            Ok(looked) => looked,
            // What differs at Vultr needs no login to the server.
            Err(e) if recipe_rows.iter().any(|step| step.verb == Verb::Change) => {
                let left = noted(
                    server_row(Verb::ByHand, "the server itself: left as it is".to_owned()),
                    format!(
                        "drydock could not look at {name}, so its setup, its packages, Tailscale and its toolchain are left out: {}",
                        e.message
                    ),
                );
                let steps = [vec![left], recipe_rows].concat();
                return Ok(Built {
                    plan: Plan { title, steps },
                    tofu,
                    request,
                    pin,
                    switch: None,
                    status: None,
                    follow: None,
                    server: None,
                    new_keys: Vec::new(),
                    system: None,
                    toolchain: None,
                    recipe: Some(1),
                });
            }
            Err(e) => return Err(e),
        };
        let shown_row = |target: &str| {
            (shown.into_iter().flatten())
                .find(|step| step.account == Account::Server && step.target.starts_with(target))
                .cloned()
        };

        let mut steps = Vec::new();
        let follow = shown_row(UNDER_WAY)
            .or_else(|| under_way(status.as_ref()).map(|step| under_way_row(name, step)));
        steps.extend(follow.clone());
        for key in new_keys.iter_mut().filter(|key| !key.recorded) {
            key.make = Some(steps.len());
            steps.push(noted(
                row(
                    Account::OnePassword,
                    Verb::Create,
                    format!("{SSH_KEY}{}", key.app),
                ),
                format!(
                    "a new key for {}, which your ssh is offered; whatever uses the old one elsewhere, such as GitHub, needs the new one",
                    key.app
                ),
            ));
        }
        let server = setup_row(&planned);
        let server_at = server.is_some().then_some(steps.len());
        steps.extend(server);
        for key in &mut new_keys {
            key.remove = steps.len();
            steps.push(row(
                Account::OnePassword,
                Verb::Remove,
                format!("{OLD_SSH_KEY}{}", key.app),
            ));
        }
        let system_at = follow.is_none().then_some(steps.len());
        if follow.is_none() {
            let packages = match (shown_row(PACKAGES), &planned) {
                (Some(shown), _) => shown,
                (None, Planned::NotInstalled) => noted(
                    server_row(Verb::Change, format!("{PACKAGES}all of Ubuntu's")),
                    "which ones is known only once the server has the current drydock-server; the next plan names them",
                ),
                (None, Planned::Steps(_)) => match remote.system_packages() {
                    Ok(list) => packages_row(name, &list, status.as_ref()),
                    Err(e) => noted(
                        server_row(Verb::Change, format!("{PACKAGES}all of Ubuntu's")),
                        e.message,
                    ),
                },
            };
            steps.push(packages);
            let installed =
                (status.as_ref()).and_then(|status| status.tailscale_version.as_deref());
            steps.push(tailscale_row(name, installed, &pin));
        }
        let toolchain = steps.len();
        let switch = match self.toolchain_plan(p, action) {
            Ok((plan, _, switch)) => {
                steps.extend(plan.steps);
                Some(switch)
            }
            Err(e) => {
                steps.push(noted(
                    server_row(Verb::ByHand, format!("{TOOLCHAIN}left as it is")),
                    format!(
                        "the toolchain could not be planned, so this part is left out: {}; put that right, then run this again",
                        e.message
                    ),
                ));
                None
            }
        };
        let recipe = (!recipe_rows.is_empty()).then_some(steps.len());
        steps.extend(recipe_rows);
        Ok(Built {
            plan: Plan { title, steps },
            tofu,
            request,
            pin,
            switch,
            status,
            follow: follow.map(|_| 0),
            server: server_at,
            new_keys,
            system: system_at,
            toolchain: Some(toolchain),
            recipe,
        })
    }

    // The apps of the record whose login key is still in a note. `request` is given the new key of
    // each: the one a cut run made, else a placeholder, so that the server's plan lists it.
    fn new_keys(
        &self,
        p: &Prepared,
        name: &ServerName,
        request: &mut Request,
    ) -> Result<Vec<NewKey>> {
        let mut found = Vec::new();
        for app in &p.login_notes {
            let Some(wanted) = request.apps.get_mut(app) else {
                continue;
            };
            let op = self.op_for_apps()?;
            let made = (op.login_key_items(name, app)?.ssh_key)
                .map(|id| op.public_key_of(&id, &login_key_title(name, app)))
                .transpose()?;
            let recorded = made.as_ref() == Some(&wanted.login_key);
            wanted.login_key = match made {
                Some(key) => key,
                None => DeployKey::try_from(PLACEHOLDER_KEY.to_owned()).expect("a valid key"),
            };
            found.push(NewKey {
                app: app.clone(),
                recorded,
                make: None,
                remove: 0,
            });
        }
        Ok(found)
    }

    // What differs from the recipe: the server's own part, applied in place and followed by the
    // record of it; or a row left to a person, when the recipe would make the machine anew or when
    // only an app's address differs.
    fn recipe_rows(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        save: bool,
    ) -> Result<(Tofu<'a>, Vec<Step>)> {
        let name = action.name();
        let tofu = self.tofu(lock, p, action)?;
        tofu.init()?;
        let changes = if save {
            tofu.plan_to_apply(Mode::Apply)?
        } else {
            tofu.plan(Mode::Apply)?
        };
        let target = server_counts(name, &changes);
        if changes.machine_made {
            let left = noted(
                row(Account::Vultr, Verb::ByHand, target),
                format!(
                    "{name} differs from this drydock's recipe in what only a new machine can change: an update never replaces the machine, so this part is left out; to have it, run drydock server destroy {name}, then drydock server new {name}"
                ),
            );
            return Ok((tofu, vec![left]));
        }
        // An object that is neither an app's address nor the server's own part is one this drydock
        // does not know: skipping it would leave a drift no command applies.
        let everything = tofu.plan_everything()?;
        if let Some(other) = outside(&everything, &SERVER_OWN) {
            return Err(Error::failure(format!(
                "OpenTofu's plan for {name} also changes {}, which is neither the server's own part nor an app's address: nothing was done; server update does not know that object of the recipe, which is a bug of this drydock: report it with this message",
                other.addr
            )));
        }
        let address = first_address(&everything).map(|r| describe(&r.addr));
        if changes.is_empty() {
            let left = address.map(|addr| {
                noted(
                    row(Account::Vultr, Verb::ByHand, format!("address: {addr}")),
                    format!(
                        "{addr}, an app's address, differs from the recipe: server update leaves it; run the add or the remove of the app it belongs to again"
                    ),
                )
            });
            return Ok((tofu, left.into_iter().collect()));
        }
        let mut notes = Vec::new();
        // OpenTofu's summary does not say which setting of the machine changes, and for its size,
        // its networks and its addresses Vultr may restart it.
        if changes.resources.iter().any(|r| r.addr == SERVER_OWN[0]) {
            notes.push(format!(
                "Vultr may restart {name} for this: its apps then go down for a moment"
            ));
        }
        notes.extend(address.map(|addr| {
            format!(
                "{addr}, an app's address, differs too: server update leaves it; run the add or the remove of the app it belongs to again"
            )
        }));
        let mut change = row(Account::Vultr, Verb::Change, target);
        change.footnote = (!notes.is_empty()).then(|| notes.join("; "));
        let record = row(
            Account::OnePassword,
            Verb::Record,
            format!("server: {name}"),
        );
        Ok((tofu, vec![change, record]))
    }

    pub(super) fn run_update(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let lock = self.workdir.lock()?;
        let mut p = self.prepare(&lock, action)?;
        let mut built = self.build_update(&lock, &p, action, Some(&shown.steps), true)?;
        refuse_unless_shown(&p, Some(&built.plan), shown)?;
        let mut c = Course::new(emit, stop);
        self.update_parts(&mut p, action, &mut built, &mut c);
        for step in &built.plan.steps {
            if let (Verb::ByHand, Some(message)) = (step.verb, step.footnote.clone()) {
                c.emit(Event::Note { message });
            }
        }
        if let Some(message) = (built.status.as_ref()).and_then(|s| restart_due(action.name(), s)) {
            c.emit(Event::Note { message });
        }
        Ok(c.finish())
    }

    // Each part in turn, until a stop is asked for. `built.status` is left as the server's last
    // answer.
    fn update_parts(
        &self,
        p: &mut Prepared,
        action: &Action,
        built: &mut Built<'a>,
        c: &mut Course,
    ) {
        let name = action.name();
        // Whether the server is known to answer: a part is not begun on one that does not.
        let mut answers = true;
        if let Some(at) = built.follow {
            if c.stopped() {
                return;
            }
            let rows = Rows {
                packages: None,
                tailscale: at,
                whole: true,
            };
            match self.follow(p, name, rows, None, c) {
                Some(status) => built.status = Some(status),
                None => answers = false,
            }
        }
        for key in &mut built.new_keys {
            if let Some(at) = key.make {
                if c.stopped() {
                    return;
                }
                if answers {
                    key.recorded = c.did(at, || self.replace_login_key(p, name, &key.app));
                } else {
                    c.start(at);
                    c.fail(at, not_answering(name));
                }
            }
            // The server is sent the key the record holds, which has its item in either case.
            let recorded = p.record.apps.get(&key.app);
            if let (Some(wanted), Some(login_key)) = (
                built.request.apps.get_mut(&key.app),
                recorded.and_then(|app| app.login_key.clone()),
            ) {
                wanted.login_key = login_key;
            }
        }
        let mut setup = Setup {
            current: true,
            done: answers,
        };
        if let Some(at) = built.server {
            if c.stopped() {
                return;
            }
            if answers {
                setup = self.set_the_server_up(p, name, &mut built.request, at, c);
            } else {
                c.start(at);
                c.fail(at, not_answering(name));
            }
        }
        let current = setup.current;
        for NewKey {
            app,
            recorded,
            remove,
            ..
        } in &built.new_keys
        {
            if c.stopped() {
                return;
            }
            if !(*recorded && setup.done) {
                c.start(*remove);
                c.fail(
                    *remove,
                    format!("kept: {name} does not have the new key of {app} yet; run this again"),
                );
            } else if c.did(*remove, || self.op_for_apps()?.delete_login_note(name, app)) {
                c.emit(Event::Note {
                    message: format!(
                        "{app} has a new login key, in the 1Password item \"{}\": give it to whatever used the old one, such as GitHub",
                        login_key_title(name, app)
                    ),
                });
            }
        }
        if let Some(at) = built.system {
            if c.stopped() {
                return;
            }
            let changes = [at, at + 1].map(|at| built.plan.steps[at].verb == Verb::Change);
            if changes == [false, false] {
                for at in [at, at + 1] {
                    self.leave(&built.plan, at, c);
                }
            } else if !current {
                for (at, changes) in [at, at + 1].into_iter().zip(changes) {
                    if changes {
                        c.start(at);
                        c.fail(
                            at,
                            "not done: it needs the current drydock-server, which the server does not have".to_owned(),
                        );
                    } else {
                        self.leave(&built.plan, at, c);
                    }
                }
            } else {
                let by_hand = built.plan.steps[at].verb == Verb::ByHand;
                if by_hand {
                    c.emit(Event::StepByHand { step: at });
                }
                let rows = Rows {
                    packages: (!by_hand).then_some(at),
                    tailscale: at + 1,
                    whole: false,
                };
                match self.follow(p, name, rows, Some(&built.pin.version), c) {
                    Some(status) => built.status = Some(status),
                    None => answers = false,
                }
            }
        }
        if c.stopped() {
            return;
        }
        let end = built.recipe.unwrap_or(built.plan.steps.len());
        match (built.toolchain, &built.switch) {
            (None, _) => self.leave(&built.plan, 0, c),
            (Some(at), None) => self.leave(&built.plan, at, c),
            (Some(at), Some(_)) if !answers => {
                c.start(at);
                c.fail(at, not_answering(name));
            }
            // The login of the plan may be older than its key's time in the agent.
            (Some(at), Some(switch)) => match self.admin_login(p, name) {
                Ok(login) => {
                    let steps = &built.plan.steps[at..end];
                    self.switch_the_toolchain(name, &login, switch, steps, at, c);
                }
                Err(e) => {
                    c.start(at);
                    c.fail(at, e.message);
                }
            },
        }
        let Some(at) = built.recipe else {
            return;
        };
        if c.stopped() {
            return;
        }
        if built.plan.steps[at].verb == Verb::ByHand {
            c.emit(Event::StepByHand { step: at });
        } else if !answers {
            // The server may be in the middle of its update, and Vultr may restart it for this.
            c.start(at);
            c.fail(at, not_answering(name));
        } else {
            c.start(at);
            match self.apply(p, &built.tofu, action, false, at, &mut |event| {
                c.emit(event)
            }) {
                Ok(()) => c.emit(Event::StepDone { step: at }),
                Err(e) => c.fail(at, e.message),
            }
            // The state is stored, whether or not the apply ended well; the folder goes.
            let folder = p.dir.take();
            c.step(at + 1, || folder.map_or(Ok(()), |dir| dir.release()));
        }
    }

    // A row that asks nothing of the server.
    fn leave(&self, plan: &Plan, at: usize, c: &mut Course) {
        if plan.steps[at].verb == Verb::ByHand {
            c.emit(Event::StepByHand { step: at });
        } else {
            c.step(at, || Ok(()));
        }
    }

    // drydock's own program and setup.
    fn set_the_server_up(
        &self,
        p: &Prepared,
        name: &ServerName,
        request: &mut Request,
        at: usize,
        c: &mut Course,
    ) -> Setup {
        c.start(at);
        let mut done = false;
        let login = match self.admin_login(p, name) {
            Ok(login) => login,
            Err(e) => {
                c.fail(at, e.message);
                return Setup {
                    current: false,
                    done,
                };
            }
        };
        let remote = Remote::new(&login);
        match (remote.install_if_missing()).and_then(|()| self.apply_whole(&remote, name, request))
        {
            Ok(outcome) => {
                c.tell_the_server(&outcome, name, at);
                match outcome.failed {
                    Some(failure) => {
                        let what = target_of(&failure.step, failure.app.as_ref());
                        c.fail(at, format!("{what}: {}", failure.message));
                    }
                    None => {
                        done = true;
                        c.emit(Event::StepDone { step: at });
                    }
                }
            }
            Err(e) => c.fail(at, e.message),
        }
        Setup {
            current: remote.is_current().unwrap_or(false),
            done,
        }
    }

    // Follows the server through its update to the end, after starting it when `start` names the
    // Tailscale to move to. `None` when that end was not seen: the row says why.
    fn follow(
        &self,
        p: &Prepared,
        name: &ServerName,
        rows: Rows,
        mut start: Option<&TailscaleVersion>,
        c: &mut Course,
    ) -> Option<SystemStatus> {
        // The row that is told on now.
        let mut at = rows.packages.unwrap_or(rows.tailscale);
        c.start(at);
        let mut login = None;
        let mut heard = Instant::now();
        let mut silent = false;
        let mut told = (None, None);
        loop {
            // The key stays in the agent for `app_window` only, and an update may take longer.
            let (current, _) = match login.take() {
                Some((held, since)) if Instant::now() - since < self.app_window / 2 => {
                    login.insert((held, since))
                }
                _ => match self.admin_login(p, name) {
                    Ok(new) => login.insert((new, Instant::now())),
                    Err(e) => {
                        c.fail(at, e.message);
                        return None;
                    }
                },
            };
            let remote = Remote::new(current);
            if let Some(to) = start {
                match remote.start_update(to) {
                    Ok(true) => start = None,
                    // Whether the server heard it is open, and asking again is safe.
                    Ok(false) => {}
                    Err(e) => {
                        c.fail(at, e.message);
                        if at != rows.tailscale {
                            c.start(rows.tailscale);
                            c.fail(
                                rows.tailscale,
                                "not done: the update did not start".to_owned(),
                            );
                        }
                        // It answered, so the parts after this one can run.
                        return remote.system_status().ok().flatten();
                    }
                }
            }
            let answer = match start {
                Some(_) => Err(Error::failure(not_answering(name))),
                None => remote.system_status(),
            };
            match answer {
                Ok(status) => {
                    (heard, silent) = (Instant::now(), false);
                    let Some((status, tailscale)) =
                        status.and_then(|s| s.tailscale.clone().map(|step| (s, step)))
                    else {
                        c.fail(at, format!("{name} does not say how its update goes: it runs another drydock-server; run the same command again"));
                        return None;
                    };
                    let ubuntu = status.ubuntu.as_ref();
                    if told != (ubuntu.map(|step| step.stage), Some(tailscale.stage)) {
                        told = (ubuntu.map(|step| step.stage), Some(tailscale.stage));
                        let lines = said_of(ubuntu.map(|step| step.stage), &tailscale);
                        lines
                            .into_iter()
                            .for_each(|line| c.emit(Event::Output { step: at, line }));
                    }
                    if at != rows.tailscale
                        && let Some(step) = ubuntu.filter(|step| step.stage.ended())
                    {
                        match (step.stage, &step.why) {
                            (UbuntuStage::Failed, why) => {
                                c.fail(at, why.clone().unwrap_or_default())
                            }
                            _ => c.emit(Event::StepDone { step: at }),
                        }
                        at = rows.tailscale;
                        c.start(at);
                    }
                    if tailscale.stage == Stage::Waiting
                        // A word that is not taken is no failure yet: the next look says why.
                        && let Ok(line) = remote.keep_tailscale(&tailscale.to)
                    {
                        c.emit(Event::Output { step: at, line });
                    }
                    if tailscale.stage.ended() {
                        let packages = ubuntu
                            .filter(|step| rows.whole && step.stage == UbuntuStage::Failed)
                            .and_then(|step| step.why.clone());
                        tell_the_end(name, at, &tailscale, packages, c);
                        return Some(status);
                    }
                }
                Err(e) => {
                    if !silent {
                        silent = true;
                        c.emit(Event::Output {
                            step: at,
                            line: format!("{name} does not answer: it goes on by itself, and drydock logs in again"),
                        });
                    }
                    if heard.elapsed() >= self.update_window {
                        c.fail(at, format!(
                            "{}\n{name} did not answer again in time. It goes on by itself, and puts the old Tailscale back when nobody logs in: run the same command again",
                            e.message
                        ));
                        return None;
                    }
                }
            }
            if c.stopped() {
                c.emit(Event::StepFailed {
                    step: at,
                    message: format!(
                        "stopped while {name} updates itself: it goes on, and the same command follows it; without a login of drydock within 10 minutes of the change it puts the old Tailscale back"
                    ),
                });
                return None;
            }
            thread::sleep(self.update_pause);
        }
    }
}

fn not_answering(name: &ServerName) -> String {
    format!("not done: {name} did not answer to the end of its update")
}

fn under_way(status: Option<&SystemStatus>) -> Option<&TailscaleStep> {
    status?
        .tailscale
        .as_ref()
        .filter(|step| !step.stage.ended())
}

fn under_way_row(name: &ServerName, step: &TailscaleStep) -> Step {
    noted(
        server_row(
            Verb::Wait,
            format!("{UNDER_WAY} (Ubuntu's packages, tailscale {})", step.to),
        ),
        format!(
            "{name} updates itself since an earlier run: this one follows it to its end and sends the word that keeps the new Tailscale"
        ),
    )
}

// The row of drydock's own part on the server; none when nothing of it differs.
fn setup_row(planned: &Planned) -> Option<Step> {
    let outcome = match planned {
        Planned::NotInstalled => {
            return Some(noted(
                server_row(Verb::Install, SERVER_INSTALL.to_owned()),
                "with what differs in drydock's setup on the server",
            ));
        }
        Planned::Steps(outcome) => outcome,
    };
    let setup = "drydock's setup";
    if let Some(failed) = &outcome.failed {
        return Some(noted(
            server_row(Verb::Change, setup.to_owned()),
            format!("the server could not plan it: {}", failed.message),
        ));
    }
    let mut parts: Vec<String> = Vec::new();
    for step in outcome
        .steps
        .iter()
        .filter(|step| step.did != Did::Unchanged)
    {
        let part = target_of(&step.step, step.app.as_ref());
        if !parts.contains(&part) {
            parts.push(part);
        }
    }
    (!parts.is_empty()).then(|| server_row(Verb::Change, format!("{setup} ({})", parts.join(", "))))
}

// The row of Ubuntu's packages. A package whose dependencies are not met stops Ubuntu's own
// security updates too. The update puts that right when apt has something to install for it and
// nothing to remove; else the package blocks this update as well, and is named with what to do. One
// that apt would have to remove for another reason blocks only this update.
fn packages_row(name: &ServerName, list: &PackageList, status: Option<&SystemStatus>) -> Step {
    let unmet = status.map_or(&[][..], |status| &status.unmet);
    let repaired = list.blocked_by.is_empty() && !list.packages.is_empty();
    let others: Vec<&str> = (list.blocked_by.iter())
        .filter(|blocking| !unmet.contains(blocking))
        .map(String::as_str)
        .collect();
    if !unmet.is_empty() && !repaired {
        let names = unmet.join(", ");
        let mut said = format!(
            "what {names} depends on is not installed, so no package of Ubuntu's is updated on {name}, not by its daily security updates either: on {name}, install what is missing (sudo apt-get check names it) or remove it with sudo apt-get remove {}, then run this again",
            unmet.join(" ")
        );
        let mut blocking = names;
        if !others.is_empty() {
            let others = others.join(", ");
            said = format!(
                "{said}; apt could only do it by removing {others} too, which drydock never does"
            );
            blocking = format!("{blocking}, {others}");
        }
        return noted(
            server_row(Verb::ByHand, format!("{PACKAGES}blocked by {blocking}")),
            said,
        );
    }
    if !others.is_empty() {
        let names = others.join(", ");
        return noted(
            server_row(Verb::ByHand, format!("{PACKAGES}blocked by {names}")),
            format!(
                "apt could only do it by removing {names}, which drydock never does, so no package of Ubuntu's is updated on {name}: on {name}, look at what sudo apt-get dist-upgrade would do and settle it there, then run this again"
            ),
        );
    }
    let mut notes: Vec<String> = Vec::new();
    if !unmet.is_empty() {
        notes.push(format!(
            "what {} lacks is installed first",
            unmet.join(", ")
        ));
    } else if list.unfinished {
        notes.push("an install that was cut off is repaired first".to_owned());
    }
    let changes: Vec<String> = (list.packages.iter())
        .map(|change| match &change.from {
            Some(from) => format!("{} {from} → {}", change.name, change.to),
            None => format!("{} {} (new)", change.name, change.to),
        })
        .collect();
    if !changes.is_empty() {
        notes.push(changes.join(", "));
    }
    notes.extend((list.stale.as_ref()).map(|why| format!("the list may be old: {why}")));
    let mut step = match (list.packages.len(), list.unfinished) {
        (0, false) => server_row(Verb::Check, format!("{PACKAGES}up to date")),
        (0, true) => server_row(Verb::Change, format!("{PACKAGES}repair")),
        (count, _) => server_row(Verb::Change, format!("{PACKAGES}{count} to update")),
    };
    step.footnote = (!notes.is_empty()).then(|| notes.join("; "));
    step
}

fn numbers(version: &str) -> Option<Vec<u32>> {
    version.split('.').map(|part| part.parse().ok()).collect()
}

// Tailscale's version now and next; the server itself decides, by the same rule, when it gets there.
fn tailscale_row(name: &ServerName, installed: Option<&str>, pin: &TailscalePin) -> Step {
    let next = &pin.version;
    let mut said = Vec::new();
    let (verb, target) = match installed {
        Some(now) if now == next.as_str() => {
            said.push("unchanged".to_owned());
            (Verb::Check, format!("{TAILSCALE}{now}"))
        }
        Some(now)
            if numbers(now)
                .zip(numbers(next.as_str()))
                .is_some_and(|(now, next)| now > next) =>
        {
            said.push(format!("newer than drydock's {next}, left as it is"));
            (Verb::Check, format!("{TAILSCALE}{now}"))
        }
        Some(now) => (Verb::Change, format!("{TAILSCALE}{now} → {next}")),
        None => {
            said.push("which version runs now is not known".to_owned());
            (Verb::Change, format!("{TAILSCALE}{next}"))
        }
    };
    said.extend(pin.note.clone());
    let target = match said.as_slice() {
        [] => target,
        _ => format!("{target} ({})", said.join("; ")),
    };
    let step = server_row(verb, target);
    if verb != Verb::Change {
        return step;
    }
    noted(
        step,
        format!(
            "the connection to {name} drops for a moment; {name} keeps the new version only once drydock has logged in again, and else puts the old one back by itself"
        ),
    )
}

// What the server does, as lines of the row's output.
fn said_of(ubuntu: Option<UbuntuStage>, tailscale: &TailscaleStep) -> Vec<String> {
    let to = &tailscale.to;
    if let Some(stage) = ubuntu.filter(|stage| !stage.ended()) {
        return vec![
            match stage {
                UbuntuStage::Preparing => "Ubuntu's packages: preparing",
                _ => "Ubuntu's packages: updating",
            }
            .to_owned(),
        ];
    }
    let line = match tailscale.stage {
        Stage::Preparing => format!("tailscale {to}: preparing"),
        Stage::Installing => format!("tailscale {to}: installing"),
        Stage::Checking => format!("tailscale {to}: waits to be back on the tailnet"),
        Stage::Waiting => format!("tailscale {to}: waits for a login of drydock"),
        Stage::Kept => return Vec::new(),
        Stage::Restoring => "tailscale: the old version is put back".to_owned(),
        _ => return Vec::new(),
    };
    vec![line]
}

// How the update ended, on Tailscale's row: which version runs, or why the old one does.
fn tell_the_end(
    name: &ServerName,
    at: usize,
    step: &TailscaleStep,
    packages: Option<String>,
    c: &mut Course,
) {
    let why = step.why.clone().unwrap_or_default();
    let failed = match step.stage {
        Stage::Restored => Some(format!(
            "Tailscale {} was put back in place of {}: {why}",
            step.from.as_deref().unwrap_or("as it was"),
            step.to
        )),
        Stage::Failed => Some(format!("Tailscale was left as it was: {why}")),
        _ => None,
    };
    let failures: Vec<String> = packages.into_iter().chain(failed).collect();
    if step.stage == Stage::Updated {
        c.emit(Event::Note {
            message: format!("{name} runs Tailscale {}", step.to),
        });
    }
    if failures.is_empty() {
        c.emit(Event::StepDone { step: at });
    } else {
        c.fail(at, failures.join("\n"));
    }
}

/// What to say of a restart that is due; `None` when none is.
pub(super) fn restart_due(name: &ServerName, status: &SystemStatus) -> Option<String> {
    let asked = match status.restart.packages.as_slice() {
        [] => String::new(),
        packages => format!(" ({})", packages.join(", ")),
    };
    status
        .restart
        .due
        .then(|| format!("{name} needs a restart{asked}: drydock server restart {name} does it"))
}

/// Refuses while the server updates itself: a restart would cut it off, and it would put
/// the old Tailscale back or begin again.
pub(super) fn refuse_while_updating(
    name: &ServerName,
    status: Option<&SystemStatus>,
) -> Result<()> {
    match under_way(status) {
        None => Ok(()),
        Some(_) => Err(Error::failure(format!(
            "{name} is updating itself: drydock server update {name} follows that to its end; restart it then"
        ))),
    }
}
