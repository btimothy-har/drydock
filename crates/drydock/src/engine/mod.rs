//! The order of one action: the lock of the work folder, what the store holds and, for a server
//! action, what a killed run left in the server's folder (settled before anything is touched),
//! then the steps, then the record, which also runs after a step failed. An app action takes the
//! lock and reads the store and the server's login only (see `app`), and so does a toolchain
//! action (see `toolchain`). `plan` changes nothing in the store or the accounts; `run` reads
//! again and refuses a plan that is not the one shown.

mod app;
mod destroy;
mod git;
mod install;
mod join;
mod mac;
mod new_volume;
mod record;
mod server_volume;
mod service;
mod storage;
pub(crate) mod toolchain;
mod volume;
mod vultr;

pub mod event;
pub mod plan;

use std::collections::{BTreeMap, BTreeSet};
use std::time::Duration;

use drydock_core::error::{Error, Result};
use drydock_core::process::{Runner, Secret};
use drydock_core::request::RequestStorage;
use drydock_core::types::{
    AppName, Hostname, Package, Port, Profile, ServerName, ServiceName, VendorWord,
};

use crate::cloudflare::{self, Credential, Zones};
use crate::model::{App, ServerFile, ServerLists, Settings};
use crate::op::{Item, OpClient};
use crate::server_request::storage_of;
use crate::store::{ServerRow, StateFile, Store, Want, Write};
use crate::tofu::address::{Addresses, describe, first_address};
use crate::tofu::machine::{Machine, inputs};
use crate::tofu::{self, Inputs, Mode, SERVER_OWN, Summary, Tofu};
use crate::toolchain_pin::MainPin;
use crate::vendor::Vendors;
use crate::workdir::{ASIDE, Lock, ServerDir, Workdir};
pub use app::free_port;
use destroy::{Removal, address_rows, any_public, connector_row, explain_the_refusal, machine_of};
use event::{Ending, Event};
use git::GitIdentity;
pub(crate) use mac::local_time;
pub use mac::{Installed, Mac, ThisMac, read_mac};
use new_volume::{Chosen, chosen_volume};
use plan::{ADMIN_LOGIN, Account, MACHINE, Plan, SERVER_INSTALL, SSH_KEY, Step, Verb};
use record::{Left, record_of, settle, unreadable};
use server_volume::ServerVolume;
pub use service::Service;
pub use volume::VolumeAction;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// `region` and `size` are what a person asked for. `None` takes the server's row, or the
    /// settings' default for a new server; a value that differs from a row is refused.
    /// `profiles` and `packages` are the lists a new server's first toolchain switch is given; a
    /// server that already holds a switched toolchain keeps its own.
    New {
        name: ServerName,
        region: Option<VendorWord>,
        size: Option<VendorWord>,
        storage: Option<plan::StorageChoice>,
        profiles: Option<Vec<Profile>>,
        packages: Option<Vec<Package>>,
    },
    /// An app on a server drydock already made. `port` `None` takes the entry's port, or a free
    /// one (`free_port`); `private` and `public` are the names a person gave. An entry already in
    /// the record must hold the same values.
    AddApp {
        server: ServerName,
        app: AppName,
        port: Option<Port>,
        private: Option<ServiceName>,
        public: Option<Hostname>,
    },
    /// Takes an app off a server: its addresses first (its Service, its public route and DNS
    /// record, and the tunnel with its connector when it was the last public app), then the
    /// server's part and the record's entry. With `purge` the server also
    /// deletes the app's home and its id, and the app's login key item goes: an app the record
    /// no longer holds can still be purged, of what 1Password holds.
    RemoveApp {
        server: ServerName,
        app: AppName,
        purge: bool,
    },
    /// Takes the machine down and the server's row out of the store; with `purge`, its volume too.
    Destroy { name: ServerName, purge: bool },
    /// Brings a server drydock made up to date with this drydock's recipe, in place: OpenTofu
    /// applies what differs in the server's own resources, never the apps' addresses, and a plan
    /// that would make or replace the machine is refused.
    Update { name: ServerName },
    /// Switches the toolchain of a server drydock already made; `profiles` and `packages`, when
    /// given, replace the lists kept on the server.
    Toolchain {
        server: ServerName,
        profiles: Option<Vec<Profile>>,
        packages: Option<Vec<Package>>,
    },
}

impl Action {
    /// The server the action is about.
    pub fn name(&self) -> &ServerName {
        match self {
            Action::New { name, .. } | Action::Destroy { name, .. } | Action::Update { name } => {
                name
            }
            Action::AddApp { server, .. }
            | Action::RemoveApp { server, .. }
            | Action::Toolchain { server, .. } => server,
        }
    }

    // The actions that change an app of a server's record, not the server.
    fn is_app(&self) -> bool {
        matches!(self, Action::AddApp { .. } | Action::RemoveApp { .. })
    }
}

pub struct Engine<'a> {
    runner: &'a Runner,
    store: &'a dyn Store,
    workdir: &'a Workdir,
    item: &'a Item,
    op: Option<&'a OpClient>,
    /// What Cloudflare said of the token lately, which a public address's plan asks of it.
    zones: Zones,
    /// How long each join step (the machine appears on the tailnet, it answers a login) waits, and the pause between tries.
    pub join_window: Duration,
    pub join_pause: Duration,
    /// How long the one login of an app action, or of a new server's install, keeps the admin
    /// key in its agent.
    pub app_window: Duration,
    /// How long a destroy, or the remove of the last public app, waits for the server to stop the
    /// tunnel connector.
    pub connector_window: Duration,
    /// How long an add waits for its Service to answer, the pause between looks, and the look.
    pub service_window: Duration,
    pub service_pause: Duration,
    /// The pause between the reads of Vultr while a destroyed server's volume is freed.
    pub volume_pause: Duration,
    // A test's look at the name; none: the request to it with curl.
    service_check: Option<&'a dyn Fn(&str) -> Service>,
    /// The read of main's toolchain pin that the plans and runs of one run of the program share.
    main_pin: MainPin,
}

// Everything one action holds from its start to its record. The folder is held until the first
// write that carries its state through to the store.
struct Prepared<'l> {
    settings: Settings,
    row: Option<ServerRow>,
    dir: Option<ServerDir<'l>>,
    record: ServerFile,
    left: Option<Left>,
    // The other servers' records, which an app's names are checked against.
    others: BTreeMap<ServerName, ServerFile>,
    // The volume attached to the server's machine, which an app action's requests carry.
    storage: Option<RequestStorage>,
    // The token that runs the tunnel an add's apply made, read from OpenTofu's state before the
    // state is stored and the folder with it goes.
    run_token: Option<Secret>,
    volume: Option<ServerVolume>,
    // The volume a new server is given.
    chosen: Option<Chosen>,
}

impl Prepared<'_> {
    fn dir(&self) -> &ServerDir<'_> {
        self.dir
            .as_ref()
            .expect("the folder is held until its first write")
    }
}

// The record step: started, the server's end done by `end` (the rule of the folder's drop, a
// destroy's forget, or a new server's mark cleared after the folder ends), and ended `StepDone`
// or `StepFailed`.
// Whether the step failed.
fn finish_record(
    p: Prepared,
    step: usize,
    emit: &mut dyn FnMut(Event),
    end: impl FnOnce(Prepared) -> Result<()>,
) -> bool {
    emit(Event::StepStarted { step });
    match end(p) {
        Ok(()) => {
            emit(Event::StepDone { step });
            false
        }
        Err(e) => {
            emit(Event::StepFailed {
                step,
                message: e.message,
            });
            true
        }
    }
}

// Past step 0 of a plan that leads with what a killed run left the run has done something, so
// what stops it is the failure of step 1, not an `Err`, which says nothing was done.
fn step_one_failed(emit: &mut dyn FnMut(Event), message: String) -> Result<Ending> {
    emit(Event::StepStarted { step: 1 });
    emit(Event::StepFailed { step: 1, message });
    emit(Event::Finished {
        ending: Ending::Failed,
    });
    Ok(Ending::Failed)
}

// What the plan counts for the server, as its step words it.
fn server_counts(name: &ServerName, own: &Summary) -> String {
    format!("server: {name} ({})", own.counts())
}

const NO_SETTINGS: &str = "1Password holds no settings yet: set drydock up first";

impl<'a> Engine<'a> {
    pub fn new(
        runner: &'a Runner,
        store: &'a dyn Store,
        workdir: &'a Workdir,
        item: &'a Item,
    ) -> Engine<'a> {
        Engine {
            runner,
            store,
            workdir,
            item,
            op: None,
            zones: Zones::default(),
            join_window: Duration::from_secs(600),
            join_pause: Duration::from_secs(10),
            app_window: Duration::from_secs(30 * 60),
            connector_window: Duration::from_secs(45),
            service_window: Duration::from_secs(300),
            service_pause: Duration::from_secs(5),
            volume_pause: Duration::from_secs(5),
            service_check: None,
            main_pin: MainPin::default(),
        }
    }

    /// The 1Password client a destroy and an app purge delete login keys through, and an app's
    /// login key pair is made and read through.
    pub fn with_op(mut self, op: &'a OpClient) -> Engine<'a> {
        self.op = Some(op);
        self
    }

    /// The answers of Cloudflare that other actions of the same run of the program share.
    pub fn with_zones(mut self, zones: Zones) -> Engine<'a> {
        self.zones = zones;
        self
    }

    /// The read of main's toolchain pin that other actions of the same run of the program share.
    pub fn with_main_pin(mut self, main_pin: MainPin) -> Engine<'a> {
        self.main_pin = main_pin;
        self
    }

    /// The look an add's wait takes at a Service's name, in place of a request to it.
    pub fn with_service_check(mut self, check: &'a dyn Fn(&str) -> Service) -> Engine<'a> {
        self.service_check = Some(check);
        self
    }

    /// What the action would do, read from the store, the accounts and the recipe; nothing is
    /// held when it returns.
    pub fn plan(&self, action: &Action) -> Result<Plan> {
        tofu::require_installed(self.runner)?;
        let lock = self.workdir.lock()?;
        let p = self.prepare(&lock, action)?;
        let mut plan = match action {
            _ if action.is_app() => self.plan_app(&lock, &p, action)?,
            Action::Toolchain { .. } => self.toolchain_plan(&p, action)?.0,
            _ => {
                let tofu = self.tofu(&lock, &p, action)?;
                self.build(&lock, &p, &tofu, action, false)?.0
            }
        };
        if let Some(left) = &p.left {
            plan.steps.insert(
                0,
                Step::left_behind(std::slice::from_ref(action.name()), left.repairs),
            );
        }
        Ok(plan)
    }

    /// Does the plan, one event per step. An `Err` means the plan was refused or nothing could
    /// start, and nothing was done. A step that fails, or a `stop` answered after a step, ends
    /// the run after the record. A `stop` answered before the first step ends it `Stopped` with
    /// nothing stored, except in a plan that starts with what a killed run left, whose step
    /// runs first.
    ///
    /// A plan that starts with what a killed run left has that stored first, as its step 0. The
    /// rest must be what a plan made after it shows; when it is not, or cannot start, that is
    /// the failure of step 1 and not an `Err`, for something was done.
    pub fn run(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        let Some((_, rest)) = shown
            .steps
            .split_first()
            .filter(|(s, _)| s.is_left_behind())
        else {
            return self.go(action, shown, emit, stop);
        };
        match self.store_what_was_left(action, emit)? {
            Err(message) => {
                emit(Event::StepFailed { step: 0, message });
                emit(Event::Finished {
                    ending: Ending::Failed,
                });
                return Ok(Ending::Failed);
            }
            Ok(()) => emit(Event::StepDone { step: 0 }),
        }
        if stop() {
            emit(Event::Finished {
                ending: Ending::Stopped,
            });
            return Ok(Ending::Stopped);
        }
        let now = match self.plan(action) {
            Ok(now) if now.steps == rest => now,
            Ok(_) => {
                let message = "the plan changed since it was shown; only what an earlier run left was stored: run the same command again";
                return step_one_failed(emit, message.to_owned());
            }
            Err(e) => return step_one_failed(emit, e.message),
        };
        let shift = |event: Event| match event {
            Event::StepStarted { step } => Event::StepStarted { step: step + 1 },
            Event::StepDone { step } => Event::StepDone { step: step + 1 },
            Event::StepByHand { step } => Event::StepByHand { step: step + 1 },
            Event::StepFailed { step, message } => Event::StepFailed {
                step: step + 1,
                message,
            },
            Event::Output { step, line } => Event::Output {
                step: step + 1,
                line,
            },
            other => other,
        };
        let ended = self.go(action, &now, &mut |event| emit(shift(event)), stop);
        ended.or_else(|e| step_one_failed(emit, e.message))
    }

    fn go(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        match action {
            _ if action.is_app() => self.run_app(action, shown, emit, stop),
            Action::Toolchain { .. } => self.run_toolchain(action, shown, emit, stop),
            // An update with nothing to change has a plan of no steps and nothing to run;
            // run_steps needs a record row last and must not see an empty plan.
            Action::Update { .. } if shown.steps.is_empty() => {
                emit(Event::Finished {
                    ending: Ending::Done,
                });
                Ok(Ending::Done)
            }
            _ => self.run_steps(action, shown, emit, stop),
        }
    }

    // Stores what a killed run left: the folder's state and its record, in the store. The inner
    // error is the store's; the outer one, that nothing could start.
    fn store_what_was_left(
        &self,
        action: &Action,
        emit: &mut dyn FnMut(Event),
    ) -> Result<std::result::Result<(), String>> {
        let lock = self.workdir.lock()?;
        let mut p = self.prepare(&lock, action)?;
        emit(Event::StepStarted { step: 0 });
        Ok(self
            .store_folder(&mut p, action.name())
            .map_err(|e| e.message))
    }

    fn run_steps(
        &self,
        action: &Action,
        shown: &Plan,
        emit: &mut dyn FnMut(Event),
        stop: &dyn Fn() -> bool,
    ) -> Result<Ending> {
        emit(Event::Preparing);
        let name = action.name();
        let lock = self.workdir.lock()?;
        let mut p = self.prepare(&lock, action)?;
        let (tofu, renewed, git) = self.start(&lock, &p, action, shown)?;

        let record = shown.steps.len() - 1;
        let mut ending = Ending::Done;
        let destroy = matches!(action, Action::Destroy { .. });
        // OpenTofu's one apply does what every row it shows says; the rows after the first
        // have nothing left to do.
        let mut applied = false;
        // The rows of a volume's group after its first, which the group ran.
        let mut through = 0;
        let mut installed = false;
        let mut mounted = false;
        // What a person must know, said after the record.
        let mut notes = Vec::new();
        for (step, s) in shown.steps[..record].iter().enumerate() {
            if step < through {
                continue;
            }
            let by_the_apply = match s.account {
                _ if s.is_volume() => false,
                Account::Vultr | Account::Cloudflare => true,
                Account::Tailscale => s.verb == Verb::Remove && !s.removes_the_machine(),
                _ => false,
            };
            if by_the_apply && applied {
                emit(Event::StepStarted { step });
                emit(Event::StepDone { step });
                continue;
            }
            // A volume group asks for a stop before each of its rows, and says what it left.
            if s.is_volume() && s.account != Account::Server {
                let rows = &shown.steps[step..record];
                let (end, n) = match &p.chosen {
                    Some(chosen) => self.chosen_group(&lock, chosen, rows, step, emit, stop),
                    None => {
                        self.volume_group(&lock, &p, action, rows, step, &mut notes, emit, stop)
                    }
                };
                through = step + n;
                if end == Ending::Done {
                    continue;
                }
                ending = end;
                break;
            }
            // Asked at the top, so a stop that came while the last step ran leaves nothing to stop.
            if stop() {
                if step == 0 {
                    // Nothing is stored yet: the folder ends with `p`.
                    emit(Event::Finished {
                        ending: Ending::Stopped,
                    });
                    return Ok(Ending::Stopped);
                }
                ending = Ending::Stopped;
                break;
            }
            emit(Event::StepStarted { step });
            let done = match s.account {
                _ if by_the_apply => {
                    applied = true;
                    self.apply(&mut p, &tofu, action, renewed, step, emit)
                        .map_err(|e| {
                            let e = if destroy && any_public(&p.record.apps) {
                                explain_the_refusal(&tofu, name, &p.record.apps, e)
                            } else {
                                e
                            };
                            self.after_release(&p, e)
                        })
                }
                Account::Server if s.verb == Verb::Release => {
                    notes.extend(self.release_volume(&p, name));
                    Ok(())
                }
                Account::Server if s.mounts_a_volume() => self.mount_held(&p, name, &mut notes),
                Account::Server if s.stops_the_connector() => {
                    notes.extend(self.stop_connector(&p, name));
                    Ok(())
                }
                Account::Tailscale if s.removes_the_machine() => {
                    let tag = p.settings.tags.server.as_str();
                    match self.remove_machine(name, tag, p.record.device_id.as_ref()) {
                        Removal::Removed => Ok(()),
                        Removal::Absent(note) => {
                            notes.push(note);
                            Ok(())
                        }
                        Removal::ByHand(note) => {
                            notes.push(note);
                            emit(Event::StepByHand { step });
                            continue;
                        }
                    }
                }
                Account::Tailscale => {
                    self.appear(name, p.settings.tags.server.as_str())
                        .map(|joined| {
                            notes.extend(joined.note);
                            // Written with the host key once the login has shown the machine is this
                            // server's, not a machine of the name that is another's.
                            if let Some(device) = joined.device {
                                p.record.device_id = Some(device);
                            }
                        })
                }
                Account::OnePassword => self.remove_login_key(name, s),
                Account::Server if s.installs_the_server() => self.install_server(&p, name),
                Account::Server if s.applies_the_toolchain() => self
                    .switch_new_server(&p, action)
                    .map(|warnings| notes.extend(warnings)),
                Account::Server if s.records_git() => git
                    .as_ref()
                    .map_or(Ok(()), |git| self.record_git_on_new_server(&p, name, git)),
                _ => self.log_in_and_record(&mut p, name),
            };
            if let Err(e) = done {
                emit(Event::StepFailed {
                    step,
                    message: e.message,
                });
                ending = Ending::Failed;
                break;
            }
            installed |= s.installs_the_server();
            mounted |= s.mounts_a_volume();
            emit(Event::StepDone { step });
        }
        if installed && !mounted && ending != Ending::Done {
            notes.extend(p.chosen.as_ref().map(Chosen::unfinished));
        }
        notes.extend(self.volume_note(&p, action));
        let destroyed = destroy && ending == Ending::Done;
        // The server is made once its first run ended done: the mark that lets a rerun finish it
        // goes in a write of its own, for the apply took the folder that could have carried it. It
        // goes last: a folder that cannot end fails the run, and the rerun that asks for must
        // still be allowed.
        let made =
            matches!(action, Action::New { .. }) && ending == Ending::Done && p.record.making;
        if finish_record(p, record, emit, |p| {
            match p.dir {
                Some(dir) if destroyed => self.forget(dir, name)?,
                Some(dir) => dir.release()?,
                None => {}
            }
            if made {
                self.store.write(Write {
                    server: name.clone(),
                    record: ServerFile {
                        making: false,
                        ..p.record.clone()
                    },
                    state: None,
                })?;
            }
            Ok(())
        }) {
            ending = Ending::Failed;
        }
        for message in notes {
            emit(Event::Note { message });
        }
        if matches!(action, Action::New { .. }) && ending == Ending::Done {
            emit(Event::Note {
                message: format!("to log in, run ssh admin@{name}"),
            });
        }
        emit(Event::Finished { ending });
        Ok(ending)
    }

    // Reads the store and the server's folder, and settles what is in the folder. Nothing is
    // changed but the folder: no OpenTofu run may be going on in it, and the state the store holds
    // is put in it when the plan needs it.
    fn prepare<'l>(&self, lock: &'l Lock, action: &Action) -> Result<Prepared<'l>> {
        let name = action.name();
        let mut snapshot = self.store.load(&Want {
            states: BTreeSet::from([name.clone()]),
            ..Want::default()
        })?;
        let settings = snapshot
            .settings
            .ok_or_else(|| Error::failure(NO_SETTINGS))?;
        let row = snapshot.servers.remove(name);
        // Before the folder is taken: a made server is refused with nothing on disk changed.
        if matches!(action, Action::New { .. }) && row.as_ref().is_some_and(|r| !r.record.making) {
            return Err(Error::failure(format!(
                "server {name} already exists: bring it up to date with drydock server update {name}, change its toolchain with drydock toolchain {name}, or run drydock server destroy {name} to start over"
            )));
        }
        if matches!(action, Action::Update { .. }) {
            match &row {
                None => {
                    return Err(Error::failure(format!(
                        "1Password holds no server named {name}: drydock server new {name} makes it"
                    )));
                }
                Some(row) if row.record.making => {
                    return Err(Error::failure(format!(
                        "server {name} is not finished: run the same drydock server new {name} again, with the same flags, to finish it"
                    )));
                }
                Some(_) => {}
            }
        }
        let others = snapshot
            .servers
            .into_iter()
            .map(|(server, row)| (server, row.record))
            .collect();
        let vault_id = self.item.vault_id()?;
        let mut dir = self.workdir.server(lock, name, row.as_ref())?;
        dir.claim(vault_id)?;
        if tofu::still_running(&dir.state_path()) {
            return Err(Error::failure(format!(
                "an OpenTofu run for {name} from an earlier drydock is still going on: wait for it to end, then run this again"
            )));
        }
        let left = settle(&dir, name, row.as_ref())?;
        // The record the action starts from: the folder's when a leftover is stored first (the
        // killed run put it beside its state), else the row's.
        let known = match left {
            Some(_) => dir
                .record()
                .map_err(|e| unreadable(&dir, e))?
                .or_else(|| row.as_ref().map(|r| r.record.clone())),
            None => row.as_ref().map(|r| r.record.clone()),
        };
        if left.is_some() && known.is_none() {
            return Err(Error::failure(format!(
                "{} holds a state of {name} that neither 1Password nor the folder has a record for: {ASIDE}",
                dir.folder().display()
            )));
        }
        let mut record = record_of(known.as_ref(), &settings, action)?;
        let state = dir.state().map_err(|e| unreadable(&dir, e))?;
        let volume =
            self.held_volume(lock, &snapshot.volumes, state.as_ref(), &mut record, action)?;
        let volumes = snapshot
            .volumes
            .into_iter()
            .map(|(volume, row)| (volume, row.record))
            .collect();
        let chosen = chosen_volume(
            &volumes,
            volume.as_ref(),
            action,
            &settings.defaults.region,
            &record.region,
        )?;
        // A volume left off the machine is taken again when it is the one asked for, and not
        // told of as left behind.
        let volume = volume.filter(|v| chosen.as_ref().is_none_or(|c| !c.is(&v.name)));
        // The volume the server holds, read before the first write ends the folder; only an
        // app action sends it.
        let storage = match action.is_app() {
            true => storage_of(
                state.as_ref().and_then(|s| s.output("instance_id")),
                &volumes,
            ),
            false => None,
        };
        Ok(Prepared {
            settings,
            row,
            dir: Some(dir),
            record,
            left,
            others,
            storage,
            run_token: None,
            volume,
            chosen,
        })
    }

    // OpenTofu over the server's folder and the unpacked recipe. The machine's inputs are read
    // first, so a missing admin key is told before a missing credential.
    fn tofu(&self, lock: &Lock, p: &Prepared, action: &Action) -> Result<Tofu<'a>> {
        let inputs = self.machine_inputs(p, action.name())?;
        // The apps' addresses are in every plan, for OpenTofu would plan to destroy what an
        // earlier run made if a run left them out.
        let credential = self.credential_of(&p.record.apps)?;
        let tofu = self.tofu_over(lock, p, inputs, &p.record.apps, credential)?;
        // An update applies the server's own part and leaves the addresses to the app actions.
        Ok(match action {
            Action::Update { .. } => tofu.only(&SERVER_OWN),
            _ => tofu,
        })
    }

    fn machine_inputs(&self, p: &Prepared, name: &ServerName) -> Result<Inputs<'a>> {
        let machine = Machine {
            name,
            region: p.record.region.as_str(),
            size: p.record.size.as_str(),
            image: p.record.image.as_str(),
            network: p.settings.vultr.network.as_str(),
            tag: p.settings.tags.server.as_str(),
        };
        inputs(&machine, self.item)
    }

    // OpenTofu over `apps` as its addresses.
    fn tofu_over(
        &self,
        lock: &Lock,
        p: &Prepared,
        mut inputs: Inputs<'a>,
        apps: &BTreeMap<AppName, App>,
        credential: Option<Credential>,
    ) -> Result<Tofu<'a>> {
        Addresses::new(&p.settings, apps, credential)?.add_to(&mut inputs);
        let recipe = self.workdir.unpack_recipe(lock)?;
        Ok(Tofu::new(self.runner, recipe, p.dir().state_path(), inputs))
    }

    // The token and what Cloudflare says it sees, asked when one of the apps is public.
    fn credential_of(&self, apps: &BTreeMap<AppName, App>) -> Result<Option<Credential>> {
        any_public(apps)
            .then(|| {
                cloudflare::credential(self.need_op()?, &Vendors::new(self.runner), &self.zones)
            })
            .transpose()
    }

    // Reads the plan again, keeping OpenTofu's plan for the apply and git's name and email for
    // the git row. It must be the one shown, and no leftover may have come since.
    fn start(
        &self,
        lock: &Lock,
        p: &Prepared,
        action: &Action,
        shown: &Plan,
    ) -> Result<(Tofu<'a>, bool, Option<GitIdentity>)> {
        let tofu = self.tofu(lock, p, action)?;
        let (plan, renewed, git) = self.build(lock, p, &tofu, action, true)?;
        if p.left.is_some() || &plan != shown {
            return Err(Error::failure(
                "the plan changed since it was shown: run the same command again",
            ));
        }
        Ok((tofu, renewed, git))
    }

    fn build(
        &self,
        lock: &Lock,
        p: &Prepared,
        tofu: &Tofu,
        action: &Action,
        save: bool,
    ) -> Result<(Plan, bool, Option<GitIdentity>)> {
        let name = action.name();
        let destroy = matches!(action, Action::Destroy { .. });
        let update = matches!(action, Action::Update { .. });
        // A destroy lists the vault for the server's login keys, whatever its record holds.
        let keys = if destroy {
            self.need_op()?.login_keys_of(name)?
        } else {
            BTreeSet::new()
        };
        let held = p.dir().state()?.is_some_and(|s| s.holds_the_machine());
        if !held {
            self.refuse_a_server_vultr_holds(name, destroy, &keys)?;
            if !destroy {
                self.refuse_a_device_the_tailnet_holds(name, p.settings.tags.server.as_str())?;
            }
        }
        if p.row.is_none() {
            self.refuse_an_id_vultr_lacks(action, &p.record)?;
        }
        tofu.init()?;
        let mode = if destroy { Mode::Destroy } else { Mode::Apply };
        let changes = if save {
            tofu.plan_to_apply(mode)?
        } else {
            tofu.plan(mode)?
        };
        // Straight after the plan, for server new's message below is not for an update.
        if update && changes.machine_made {
            return Err(Error::failure(format!(
                "the plan would make or replace the machine of {name}: server update never does; run drydock server destroy {name}, then drydock server new {name}"
            )));
        }
        // The apps' addresses are not applied by an update, so it only says when one differs.
        let address = if update {
            first_address(&tofu.plan_everything()?).map(|r| describe(&r.addr))
        } else {
            None
        };
        if changes.is_empty()
            && let Some(addr) = &address
        {
            return Err(Error::failure(format!(
                "nothing of server {name} itself differs; {addr}, an app's address, does: run the add or the remove of the app it belongs to again"
            )));
        }
        if !destroy && held && changes.machine_made {
            // A machine that answered a login is the server's: `server new` never replaces it.
            if p.record.host_key.is_some() {
                return Err(Error::failure(format!(
                    "the plan would replace the machine of {name}, which already answered a login: a server new never replaces one; run drydock server destroy {name}, then drydock server new {name}"
                )));
            }
            self.refuse_a_device_the_tailnet_holds(name, p.settings.tags.server.as_str())?;
        }
        let what = match action {
            Action::Destroy { .. } => "Remove",
            Action::Update { .. } => "Update",
            _ => "New",
        };
        let title = format!(
            "{what} server {name} ({}, {})",
            p.record.region, p.record.size
        );
        if update && changes.is_empty() {
            let steps = Vec::new();
            return Ok((Plan { title, steps }, false, None));
        }
        let step = |account, verb, target: String, undo| Step {
            account,
            verb,
            target,
            undo,
            server: None,
            footnote: None,
        };
        let volume = self.volume_rows(lock, p, action)?;
        let (made, attached) = self.chosen_rows(lock, p)?;
        let mut steps: Vec<Step> = volume.before;
        steps.extend(made);
        let known = p.record.host_key.is_some() && !changes.machine_made;
        let machine;
        let own: &Summary = if destroy {
            steps.extend(connector_row(&changes));
            steps.extend(address_rows(name, &changes, &p.record.apps));
            machine = machine_of(&changes);
            &machine
        } else {
            &changes
        };
        if !own.is_empty() {
            let verb = match (destroy, update) {
                (true, _) => Verb::Remove,
                (_, true) => Verb::Change,
                _ => own.verb(),
            };
            // A server the store holds before this step is not undone by destroying it; a
            // leftover is stored first, so the plan after it words this step as the one before.
            let undo = (!destroy && p.row.is_none() && p.left.is_none())
                .then(|| format!("drydock server destroy {name}"));
            let target = server_counts(name, own);
            let mut row = step(Account::Vultr, verb, target, undo);
            row.footnote = address.map(|addr| {
                format!(
                    "{addr}, an app's address, differs too: server update leaves it; run the add or the remove of the app it belongs to again"
                )
            });
            steps.push(row);
        }
        if destroy {
            let machine = format!("{MACHINE}{name}");
            steps.push(step(Account::Tailscale, Verb::Remove, machine, None));
            for app in &keys {
                let key = format!("{SSH_KEY}{app}");
                steps.push(step(Account::OnePassword, Verb::Remove, key, None));
            }
        } else if !update {
            let log_in = if known {
                format!("{ADMIN_LOGIN} (host key known)")
            } else {
                ADMIN_LOGIN.to_owned()
            };
            steps.push(step(
                Account::Tailscale,
                Verb::Wait,
                format!("{name} joins tailnet"),
                None,
            ));
            steps.push(step(Account::Server, Verb::Check, log_in, None));
            steps.push(step(
                Account::Server,
                Verb::Install,
                SERVER_INSTALL.to_owned(),
                None,
            ));
        }
        steps.extend(attached);
        steps.extend(volume.last);
        let mut git = None;
        if !destroy && !update {
            let lists = toolchain::listed(&ServerLists::default(), action);
            git = GitIdentity::of(self.runner, &toolchain::switched_profiles(&lists))?;
            steps.extend(git.as_ref().map(|git| git.row(Account::Server)));
            steps.push(self.toolchain_row(&lists)?);
        }
        let last = if destroy { Verb::Remove } else { Verb::Record };
        steps.push(step(
            Account::OnePassword,
            last,
            format!("server: {name}"),
            None,
        ));
        Ok((Plan { title, steps }, changes.machine_made, git))
    }

    // Stores the folder's state with the record, and removes the folder once the store holds it.
    // When the store refuses the write, the folder stays, and the error says so.
    fn store_folder(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let dir = p
            .dir
            .take()
            .expect("the folder is held until its first write");
        let folder = dir.folder().to_owned();
        let write = Write {
            server: name.clone(),
            record: p.record.clone(),
            state: dir.state()?,
        };
        dir.write_through(self.store, write).map_err(|e| {
            Error::failure(format!(
                "{}; the state stays in {}: run the same command again",
                e.message,
                folder.display()
            ))
        })
    }

    // A plan that makes a machine voids the key and the device the record holds, for they belong
    // to a machine the state no longer holds: the record in the folder is cleared of them before
    // the apply, so a crash after the apply leaves no old key to refuse the new machine with, nor
    // the id of a machine already removed. A plan that leaves the machine as it is keeps them.
    fn apply(
        &self,
        p: &mut Prepared,
        tofu: &Tofu,
        action: &Action,
        renewed: bool,
        step: usize,
        emit: &mut dyn FnMut(Event),
    ) -> Result<()> {
        if renewed {
            p.record.host_key = None;
            p.record.device_id = None;
        }
        p.dir().put_record(&p.record)?;
        let mut said = Vec::new();
        let applied = tofu.apply(&mut said);
        // `tofu` has ended, so its lines come now, together, not while it ran.
        for event in Event::output(step, said) {
            emit(event);
        }
        // A failed read is no token: the run then says there is none.
        if applied.is_ok() && matches!(action, Action::AddApp { .. }) && any_public(&p.record.apps)
        {
            p.run_token = tofu.run_token().ok().flatten();
        }
        // The state OpenTofu wrote is stored, whether or not it succeeded; but a destroy that
        // succeeded has nothing worth storing, for its end forgets the server.
        let destroyed = matches!(action, Action::Destroy { .. }) && applied.is_ok();
        let stored = if destroyed {
            Ok(())
        } else {
            self.store_applied(p, action.name())
        };
        match (applied, stored) {
            (Ok(_), stored) => stored,
            (Err(e), Ok(())) => Err(e),
            (Err(e), Err(more)) => Err(Error::failure(format!("{}; {}", e.message, more.message))),
        }
    }

    // Stores the folder's state when the store does not hold those bytes: a new server's, or one
    // the apply moved on or rewrote. A failed apply that wrote no state stores nothing.
    fn store_applied(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let held = p
            .row
            .as_ref()
            .and_then(|row| row.state.as_ref())
            .map(StateFile::bytes);
        let newer = p
            .dir()
            .state()?
            .is_some_and(|state| held != Some(state.bytes()));
        if newer {
            self.store_folder(p, name)
        } else {
            Ok(())
        }
    }

    // The machine answers a login; the host key it was trusted by and the device the wait found
    // are recorded once it has, for only then is the machine known to be this server's.
    fn log_in_and_record(&self, p: &mut Prepared, name: &ServerName) -> Result<()> {
        let host = format!("{name}.{}", p.settings.tailnet);
        let pinned = p.record.host_key.clone();
        let seen = self.wait_for_login(name, &host, pinned.as_ref())?;
        let stored = p.row.as_ref().and_then(|row| row.record.device_id.as_ref());
        let device_changed = p.record.device_id.as_ref() != stored;
        if pinned.as_ref() != Some(&seen) || device_changed {
            p.record.host_key = Some(seen);
            self.store.write(Write {
                server: name.clone(),
                record: p.record.clone(),
                state: None,
            })?;
        }
        Ok(())
    }
}
