//! The screen an owner works in, in two tabs. Cloud: unlock, first start, Home in its sections,
//! and a new server, an app added or removed, or a destroy, with its plan and run. Local: this
//! Mac's toolchain, and its plan and run. `Screen` is the state of the pages and what a key does
//! to it; `run` is the terminal around it.

mod address_form;
mod address_page;
mod addresses;
mod agent;
mod app_page;
mod check;
mod choice_list;
mod cloudflare_page;
mod draw;
mod draw_plan_run;
mod draw_server;
mod form;
mod load;
mod local;
mod new_app;
mod new_server;
mod pick;
mod plan_run;
mod run;
mod scroll;
mod select;
mod server;
mod sign_in;
mod volume_form;
mod work;
mod workers;

use std::collections::HashMap;
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::error::Result;
use drydock_core::process::Secret;
use drydock_core::types::{
    AppName, DeployKey, EnvironmentId, Hostname, Port, ServerName, ServiceLabel, VolumeKind, Zone,
};
use ratatui::Frame;

use crate::agent_file::Change;
use crate::cloudflare::Outcome;
use crate::engine::event::Event;
use crate::engine::plan::Plan;
use crate::engine::{Action, EnvironmentChoice, Mac, ThisMac, VolumeAction};
use crate::model::Defaults;
use crate::op::environments::Environment;
use crate::operator::FirstStart;
use crate::vendor::{Check, Listed};
use address_page::AddressPage;
use agent::Agent;
use app_page::AppPage;
pub use app_page::{AppRead, SERVICE_ACCOUNT_LINK};
pub use check::Toolchain;
use choice_list::ChoiceList;
use cloudflare_page::{CloudflarePage, Heard};
use form::Form;
pub use load::{HeldItem, read_home};
use local::{Profiles, Purpose};
use new_app::NewApp;
use new_server::{NewServer, STORAGE};
use pick::{Behind, Pick};
use plan_run::{Asked, Kept, Over, Review, Run, Said, Shown};
pub use run::run;
pub use select::Selected;
use server::ServerPage;
pub use server::{ServerAnswer, ServerLogin};
pub use sign_in::{Door, SignInRequest};
use volume_form::VolumeForm;
pub use work::{
    check_server_action, choose_environment_action, create_action, create_worker, engine_worker,
    keep_action, keep_token_action, list_action, list_first_action, open_link_action, plan_action,
    plan_server, read_app_action, read_cloudflare_action, read_server_action, run_action,
    run_server, unlock_action,
};
pub use workers::Workers;

/// What Home shows: the servers the store holds.
#[derive(Debug, Default)]
pub struct Home {
    /// The vault the servers are read from, which the headers name.
    pub vault: String,
    pub servers: Vec<ServerRow>,
    /// The block-storage volumes, listed under the servers.
    pub volumes: Vec<VolumeRow>,
    /// A line shown under the table.
    pub note: Option<String>,
    /// The region and size a new server gets when the form leaves them empty: the settings'.
    pub defaults: Option<Defaults>,
    /// The description of the private network a server joins: the settings'.
    pub network: Option<String>,
    /// The tailnet the apps' private addresses are under, when the settings are known.
    pub tailnet: Option<Hostname>,
    /// The vault holds the Cloudflare item: as the store's listing showed, or since the Cloudflare
    /// page kept it. No call of its own.
    pub cloudflare_item: bool,
}

/// What Cloudflare says of the token the 1Password item holds: never the token, only what the
/// Cloudflare page and the add form show.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cloudflare {
    NotSet,
    Domains(Vec<Zone>),
    /// The item is there and cannot be used; why.
    Unreadable(String),
    /// The item is there and Cloudflare gave no domains: it did not answer, refused the token, or
    /// the token sees none or two accounts; why, in the engine's words.
    Refused(String),
}

#[derive(Debug, Default)]
pub struct ServerRow {
    pub name: String,
    pub address: String,
    pub state: String,
    /// What the last check of the server read of its toolchain: `None` before an answer and when
    /// the check failed. The screen knows a server's lists from this alone.
    pub toolchain: Option<Toolchain>,
    pub apps: Vec<AppRow>,
    /// The region and the plan the server was made with.
    pub region: String,
    pub size: String,
    /// The host key the record holds, which a login to the server trusts.
    pub host_key: Option<DeployKey>,
}

/// A block-storage volume as Home lists it: what the store holds of it, with no call.
#[derive(Debug, Clone)]
pub struct VolumeRow {
    pub name: String,
    pub region: String,
    pub size_gb: u32,
    pub kind: VolumeKind,
    /// The server it is on, `instance <id>` when its record names no server, none when it is
    /// free: as `drydock storage list` says it.
    pub server: Option<String>,
    /// The server a free volume was on before, when 1Password says so: it is not empty.
    pub was_on: Option<String>,
}

#[derive(Debug)]
pub struct AppRow {
    pub name: String,
    /// The address the list has room for, led by whether it is public or private.
    pub address: String,
    pub private: Option<String>,
    pub public: Option<String>,
    pub port: Port,
    /// Its further addresses, by name.
    pub services: Vec<ServiceRow>,
    /// The 1Password Environment the record gives the app.
    pub environment: Option<EnvironmentId>,
    /// The Environment that 1Password keeps the app's token for; none when it keeps no token.
    pub token_for: Option<EnvironmentId>,
    /// Whether its login key is still in a note of an older drydock, which no ssh is offered.
    pub old_key: bool,
}

/// A service of an app as Home and the app's page show it, like the app's own address.
#[derive(Debug, Clone)]
pub struct ServiceRow {
    pub name: ServiceLabel,
    pub address: String,
    pub private: Option<String>,
    pub public: Option<String>,
    pub port: Port,
}

/// What the workers (unlock, first start, plan, run and pick list) tell the screen.
pub enum Msg {
    /// The time left before `op` is asked again.
    Waiting(Duration),
    /// How the read of the operator item and the store ended; `None` when there is no item.
    Unlocked(Result<Option<Home>>),
    /// What the worker found in 1Password's SSH agent file after an unlock or a first start: the
    /// change it needs, nothing, or why the file could not be read. Heard once, on Home.
    AgentFile(Result<Option<Change>>),
    /// How the first start ended after its checks: the Home read from the first settings, or why
    /// it stopped.
    Created(Result<Home>),
    /// The read-only checks of the first start, as lines.
    Checked(Vec<Check>),
    /// The engine's plan for the server's or the volume's action asked for, or why no plan could
    /// be made.
    Planned(Result<Plan>),
    /// One event of the run in progress, Cloud's or this Mac's (only one runs at a time), as the
    /// engine reports it.
    Progress(Event),
    /// What the worker of the Cloudflare page found when it checked the token: its line, once.
    CloudflareChecked(Check),
    /// How the keeping ended, heard once per submission and last: the check failed (its line was
    /// sent before), the item was made or was there, or why it could not be made.
    CloudflareKept(Result<Outcome>),
    /// What Cloudflare says of the token, asked for when Enter opened the page or `r` read again
    /// on the Cloudflare row (`fresh`, of Cloudflare itself) or `a` opened the add form (what it
    /// said lately is enough): once, for each of those keys.
    CloudflareRead { fresh: bool, answer: Cloudflare },
    /// How the run ended: the Home read again from the store, or why the run was refused before
    /// any step started (at most the preparing event came before it) or why the store could not
    /// be read back (after `Finished`).
    Ran(Result<Home>),
    /// Home read again after an action: it replaces what Home shows, and is ignored on any
    /// other page.
    Reloaded(Home),
    /// How the read of a pick list ended: the rows, or why they could not be read.
    Listed(Wanted, Result<Vec<Listed>>),
    /// Time that passed since the last tick; a run that is not over counts it.
    Tick(Duration),
    /// What this Mac holds, read when Local opened.
    MacRead(Result<ThisMac>),
    /// The engine's plan for this Mac's toolchain, or why no plan could be made.
    MacPlanned(Result<Plan>),
    /// How the run of this Mac's plan ended: this Mac read again, or why the run was refused
    /// before any step started, or why this Mac could not be read back (after `Finished`).
    MacRan(Result<ThisMac>),
    /// What a read of a server found, with the read's number (`ServerLogin::read`).
    ServerRead(u64, Result<ServerAnswer>),
    /// What the check of a server's row read of its toolchain, with the
    /// check's number (`ServerLogin::read`) and the server it was for; a read that failed is an
    /// offline server.
    ServerChecked(u64, ServerName, Result<Toolchain>),
    /// The person's 1Password Environments, with the read's number (`AppRead::read`).
    Environments(u64, Result<Vec<Environment>>),
    /// The names of the secrets the server has loaded for the app, with the read's number.
    SecretNames(u64, Result<Vec<String>>),
    /// How the choice of an app's Environment ended: its id, once the record holds it.
    EnvironmentChosen(Result<EnvironmentId>),
    /// Whether 1Password keeps the token that was given for an app.
    TokenKept(Result<()>),
    /// Whether the browser was asked to open the link.
    LinkOpened(Result<()>),
}

/// What a pick list of the new-server or first-start form is read from Vultr for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Wanted {
    /// `network` is the description of the settings' network, when known: each region is read
    /// with whether it has one.
    Regions { network: Option<String> },
    /// The regions for the first start's form; `list` counts the form's asks.
    FirstRegions { list: u64 },
    /// The sizes sold in `region`, which is the Region field's text as it stood.
    Sizes { region: String },
}

/// What the caller does after a key.
#[derive(Debug)]
pub enum Step {
    Stay,
    Retry,
    Quit,
    Create(FirstStart),
    /// The caller asks the engine to plan the server: the form was filled in.
    PlanServer(Action),
    /// The caller asks the engine to plan the volume's action, and answers with exactly one
    /// `Msg::Planned`.
    PlanVolume(VolumeAction),
    /// The caller starts the run of this plan, the one the page showed.
    Run(Action, Plan),
    /// The caller starts the run of the volume's plan, the one the page showed.
    RunVolume(VolumeAction, Plan),
    /// The caller tells the run to stop after the step it is on.
    Stop,
    /// The caller reads this list from Vultr and answers with exactly one `Msg::Listed`.
    List(Wanted),
    /// As `List`, with the key typed in the first start's form, since there is no operator item
    /// yet: the caller answers with exactly one `Msg::Listed` for `wanted`.
    ListFirst {
        wanted: Wanted,
        key: Secret,
    },
    /// The caller checks and keeps the Cloudflare credential, and answers with at most one
    /// `Msg::CloudflareChecked` and then exactly one `Msg::CloudflareKept`.
    KeepCloudflare(Secret),
    /// The caller asks Cloudflare what the token sees, `fresh` of Cloudflare itself and else of
    /// what it said lately, and answers with exactly one `Msg::CloudflareRead`.
    ReadCloudflare {
        fresh: bool,
    },
    /// The caller reads this Mac, with no 1Password and no network call, and answers with exactly
    /// one `Msg::MacRead`.
    ReadMac,
    /// The caller asks the engine to plan this Mac's toolchain, and answers with exactly one
    /// `Msg::MacPlanned`.
    PlanMac(Mac),
    /// The caller runs this plan of this Mac, the one the page showed: `Msg::Progress` events,
    /// then exactly one `Msg::MacRan`.
    RunMac(Mac, Plan),
    /// The caller reads this server over its admin login, and answers with
    /// exactly one `Msg::ServerRead` for it.
    ReadServer(ServerLogin),
    /// The caller has the engine give the app this Environment, and answers with exactly one
    /// `Msg::EnvironmentChosen`.
    ChooseEnvironment {
        server: ServerName,
        app: AppName,
        choice: EnvironmentChoice,
    },
    /// The caller has the engine keep the token of the app's service account, and answers with
    /// exactly one `Msg::TokenKept`; when it is kept, it then plans `Action::Secrets` for the app
    /// and answers with exactly one `Msg::Planned`.
    KeepToken {
        server: ServerName,
        app: AppName,
        token: Secret,
    },
    /// The caller opens `SERVICE_ACCOUNT_LINK` in the browser, and answers with exactly one
    /// `Msg::LinkOpened`.
    OpenLink,
}

/// The tab shown: Cloud's page and Local's page are each kept while the other is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Cloud,
    Local,
}

enum Unlock {
    /// The whole seconds left, once the worker has said.
    Waiting(Option<u64>),
    Failed(String),
}

enum Page {
    Unlock(Unlock),
    First(Form),
    /// The form, kept for the failure that sends the owner back to it. Its check lines are empty
    /// while the checks run and all ok while the item is made.
    Creating(Form),
    Home,
    New(NewServer),
    /// The form of an app to add; the plan and run pages come after it as for a server.
    NewApp(NewApp),
    /// The form of a volume's action; the plan and run pages come after it.
    Volume(VolumeForm),
    /// Vultr's list for a field of the form, which is kept behind it.
    Pick(Box<Pick>),
    /// The plan of the form's action: being made, then shown.
    Review(Box<Review>),
    /// The run of the plan that was shown, and what it came to.
    Run(Box<Run>),
    /// The offer to add the vault drydock to 1Password's SSH agent file, shown once.
    Agent(Agent),
    /// The Cloudflare credential: what Cloudflare says of the token, or the ask for the token.
    Cloudflare(Box<CloudflarePage>),
    /// Local's rows: this Mac's toolchain.
    Local,
    /// The profiles of this Mac, of a server or of the new-server form, picked from a list.
    Profiles(Profiles),
    /// What the ssh server of this Mac listens on: a choice, and the address typed.
    Address(AddressPage),
    /// The choice of the address page, which is kept behind the list.
    AddressList(Box<ChoiceList<AddressPage>>),
    /// The Storage choices of the new-server form, which is kept behind the list.
    Storage(Box<ChoiceList<NewServer>>),
}

impl Page {
    // The Home a person comes back to from the new-server pages.
    fn home() -> Page {
        Page::Home
    }
}

pub struct Screen {
    home: Home,
    /// Cloud's page, which hears its workers whichever tab is shown.
    page: Page,
    /// Local's page: its rows, the profile list, or this Mac's plan and run.
    local: Page,
    tab: Tab,
    /// What the last read of this Mac found, or why it failed; none before the first.
    this_mac: Option<std::result::Result<ThisMac, String>>,
    /// Why the last plan of this Mac could not be made, under Local's rows until the next.
    mac_note: Option<String>,
    /// The page's keys are on screen over the page; any key closes them.
    help: bool,
    mark: select::Mark,
    /// What Cloudflare said last of the token, heard on any page: the Cloudflare row shows it.
    /// Kept here, not in `home`, which a reload replaces.
    cloudflare: Option<Cloudflare>,
    /// `r` on the Cloudflare row asked again and no answer came yet.
    cloudflare_reading: bool,
    /// The server page open over Cloud's Home, which shows it in place of the list.
    opened: Option<ServerPage>,
    /// How many reads of a server were asked; the last one's number is the open page's.
    server_reads: u64,
    /// The number of the newest check of each server of Home, by name.
    checks: HashMap<String, u64>,
    /// How many checks of a server were asked; the number of the last is the newest.
    server_checks: u64,
    /// The logins of the checks `take_checks` has not handed out.
    due: Vec<ServerLogin>,
    /// The app page open over Cloud's Home, which shows it in place of the list.
    opened_app: Option<AppPage>,
    /// How many reads for an app's page were asked; the last one's number is the open page's.
    app_reads: u64,
    /// The read `take_app_read` has not handed out.
    due_app: Option<AppRead>,
}

impl Screen {
    /// Starts on the Cloud tab's unlock page, waiting.
    pub fn new(home: Home) -> Screen {
        Screen {
            home,
            page: Page::Unlock(Unlock::Waiting(None)),
            local: Page::Local,
            tab: Tab::Cloud,
            this_mac: None,
            mac_note: None,
            help: false,
            mark: select::Mark::default(),
            cloudflare: None,
            cloudflare_reading: false,
            opened: None,
            server_reads: 0,
            checks: HashMap::new(),
            server_checks: 0,
            due: Vec::new(),
            opened_app: None,
            app_reads: 0,
            due_app: None,
        }
    }

    /// Each page hears only its own worker: an answer the page is not waiting for leaves the page
    /// as it is. The Cloudflare row hears every Cloudflare answer, on any page, and Local and
    /// Cloud each hear theirs whichever tab is shown.
    pub fn on(&mut self, msg: Msg) {
        // What the Cloudflare row says follows every answer, on whichever page it is heard.
        match &msg {
            Msg::CloudflareRead { answer, .. } => {
                self.cloudflare = Some(answer.clone());
                self.cloudflare_reading = false;
                self.addresses_hear(answer);
            }
            Msg::CloudflareKept(Ok(Outcome::Made | Outcome::AlreadyThere)) => {
                self.cloudflare = None;
                self.home.cloudflare_item = true;
            }
            _ => {}
        }
        let Some(msg) = (self.local_on(msg))
            .and_then(|msg| self.server_on(msg))
            .and_then(|msg| self.check_on(msg))
            .and_then(|msg| self.app_on(msg))
        else {
            self.follow_app();
            return;
        };
        match (&mut self.page, msg) {
            (Page::Unlock(Unlock::Waiting(seconds)), Msg::Waiting(left)) => {
                *seconds = Some(left.as_secs_f64().ceil() as u64);
            }
            (Page::Unlock(_), Msg::Unlocked(Ok(Some(home)))) => {
                self.set_home(home);
                self.page = Page::Home;
            }
            (Page::Creating(_), Msg::Created(Ok(home))) => {
                self.set_home(home);
                self.page = Page::Home;
            }
            (Page::Unlock(_), Msg::Unlocked(Ok(None))) => {
                self.page = Page::First(Form::default());
            }
            (Page::Unlock(unlock), Msg::Unlocked(Err(error))) => {
                *unlock = Unlock::Failed(error.message);
            }
            (Page::Creating(form), Msg::Created(Err(error))) => {
                let mut form = std::mem::take(form);
                form.checks.clear();
                form.failure = Some(error.message);
                self.page = Page::First(form);
            }
            (Page::Creating(form), Msg::Checked(lines)) => {
                form.checks = lines;
                if form.checks.iter().any(|line| line.outcome.is_err()) {
                    self.page = Page::First(std::mem::take(form));
                }
            }
            (Page::Home, Msg::AgentFile(result)) => match result {
                Ok(Some(change)) => self.page = Page::Agent(Agent { change }),
                Ok(None) => {}
                Err(error) => agent::unreadable(&mut self.home, error),
            },
            (Page::Home, Msg::Reloaded(home)) => self.set_home(home),
            (Page::Pick(pick), Msg::Listed(wanted, listed)) if pick.waits_for(&wanted) => {
                if let Err(message) = pick.show(listed) {
                    self.leave_pick(Some(message));
                }
            }
            (Page::Review(review), Msg::Planned(planned)) if review.shown.is_none() => {
                match planned {
                    Ok(plan) => review.shown = Some(Shown { plan }),
                    Err(error) => {
                        let kept = std::mem::take(&mut review.kept);
                        self.page = kept.back(
                            format!("The plan could not be made: {}", error.message),
                            &mut self.home,
                        );
                        self.addresses_refused();
                    }
                }
            }
            // The page waits for the answer of its own ask, never for one a form asked for.
            (
                Page::Cloudflare(page),
                Msg::CloudflareRead {
                    fresh: true,
                    answer,
                },
            ) if page.is_reading() => {
                **page = CloudflarePage::opened(answer);
            }
            (Page::NewApp(form), Msg::CloudflareRead { answer, .. }) => {
                form.fields.addresses.hears(answer);
            }
            // The form is held behind the plan it was sent for, and is what a refusal returns to.
            (Page::Review(review), Msg::CloudflareRead { answer, .. }) => {
                if let Kept::App(form) = &mut review.kept {
                    form.fields.addresses.hears(answer);
                }
            }
            (Page::Cloudflare(page), Msg::CloudflareChecked(check)) => page.checked(check),
            (Page::Cloudflare(page), Msg::CloudflareKept(outcome)) => page.ended(outcome),
            (Page::Run(run), Msg::Progress(event)) if run.over.is_none() => run.event(event),
            (Page::Run(run), Msg::Tick(elapsed)) => run.tick(elapsed),
            (Page::Run(run), Msg::Ran(result)) if run.over.is_none() => {
                let switched = matches!(run.asked, Asked::Server(Action::SwitchApp { .. }));
                if let Some(home) = run.ran(result) {
                    self.set_home(home);
                } else if switched && !matches!(run.over, Some(Over::Refused(_))) {
                    // The app's page must not go on showing fewer addresses than there may be.
                    self.home.note = Some("The addresses shown are from before the change, and may not be all there are now: they could not be read again. Open drydock anew to see them.".to_owned());
                }
            }
            _ => {}
        }
        self.close_gone();
        self.follow_app();
    }

    /// What a quit waits for, when a worker is at work: the first start, or the
    /// worker of the Cloudflare page or of an app's page.
    pub fn working(&self) -> Option<&'static str> {
        match &self.page {
            Page::Creating(_) => Some("the first start"),
            Page::Cloudflare(page) => page.working(),
            Page::Home => self.app_working(),
            _ => None,
        }
    }

    // Back to the form behind the pick list, with `error` on it.
    fn leave_pick(&mut self, error: Option<String>) {
        if let Page::Pick(pick) = self.swap_page(Page::home()) {
            self.page = match pick.form {
                Behind::New(mut form) => {
                    form.error = error;
                    Page::New(form)
                }
                Behind::First(mut form) => {
                    form.error = error;
                    Page::First(form)
                }
            };
        }
    }

    fn swap_page(&mut self, page: Page) -> Page {
        std::mem::replace(&mut self.page, page)
    }

    // The tab's page, the one drawn and keyed.
    fn shown(&self) -> &Page {
        match self.tab {
            Tab::Cloud => &self.page,
            Tab::Local => &self.local,
        }
    }

    fn shown_mut(&mut self) -> &mut Page {
        match self.tab {
            Tab::Cloud => &mut self.page,
            Tab::Local => &mut self.local,
        }
    }

    // The keys of the plan and run pages of either tab; leaving them goes back to the tab's list.
    fn plan_run_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let (page, back) = match self.tab {
            Tab::Cloud => (&mut self.page, Page::Home),
            Tab::Local => (&mut self.local, Page::Local),
        };
        let (kept, asked) = match &mut *page {
            Page::Review(review)
                if review.shown.is_some()
                    && (code == KeyCode::Esc || (letter == Some('n') && !review.asks_name())) =>
            {
                *page = back;
                return Step::Stay;
            }
            Page::Review(review) if review.shown.is_some() && letter == Some('?') => {
                self.help = true;
                return Step::Stay;
            }
            Page::Review(review) => {
                let Some(shown) = review.key(code, letter) else {
                    return Step::Stay;
                };
                let step = review.asked.run_step(shown.plan.clone());
                let run = Run::new(
                    std::mem::take(&mut review.kept),
                    review.asked.clone(),
                    shown.plan,
                );
                *page = Page::Run(Box::new(run));
                return step;
            }
            Page::Run(run) => match run.key(code, letter) {
                Said::Nothing => return Step::Stay,
                Said::Stop => return Step::Stop,
                Said::Help => {
                    self.help = true;
                    return Step::Stay;
                }
                Said::Back => {
                    *page = back;
                    return Step::Stay;
                }
                Said::Again => (std::mem::take(&mut run.kept), run.asked.clone()),
            },
            _ => return Step::Stay,
        };
        let step = asked.plan_step();
        let review = self.review_of(kept, asked);
        *self.shown_mut() = Page::Review(Box::new(review));
        step
    }

    // A key on Home acts on the marked row, as that row's bar says; elsewhere it does nothing.
    fn home_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        match (letter, self.marked()) {
            (Some('n'), Selected::Server(_) | Selected::App(..) | Selected::NoServer) => {
                let free = (self.home.volumes.iter())
                    .filter(|volume| volume.server.is_none())
                    .cloned()
                    .collect();
                self.page = Page::New(NewServer::new(
                    self.home.defaults.clone(),
                    self.home.network.clone(),
                    free,
                ));
                Step::Stay
            }
            (Some('a'), Selected::Server(server) | Selected::App(server, _)) => {
                let port = new_app::free_port_on(&self.home, &server, []);
                let tailnet = self.home.tailnet.clone();
                self.page = Page::NewApp(NewApp::new(server, port, tailnet));
                // The form opens at once: the domains are asked for while it is filled in.
                Step::ReadCloudflare { fresh: false }
            }
            (Some('u'), Selected::Server(server)) => {
                let action = Action::Update { name: server };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            (Some('D'), Selected::Server(name)) => {
                let action = Action::Destroy { name, purge: false };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            (Some('x'), Selected::App(server, app)) => {
                let action = Action::RemoveApp {
                    server,
                    app,
                    purge: false,
                };
                self.page = Page::Review(Box::new(Review::new(
                    Kept::Home,
                    Asked::Server(action.clone()),
                )));
                Step::PlanServer(action)
            }
            (Some('n'), Selected::Volume(_) | Selected::NoVolume) => {
                let region = (self.home.defaults.as_ref()).map(|set| set.region.to_string());
                self.page = Page::Volume(VolumeForm::new_volume(region));
                Step::Stay
            }
            (None, Selected::Server(name)) if code == KeyCode::Enter => {
                self.open_server(name);
                Step::Stay
            }
            (None, Selected::App(server, app)) if code == KeyCode::Enter => {
                self.open_app(server, app);
                Step::Stay
            }
            (Some('a'), Selected::Volume(name)) => {
                let servers = self.home.servers_without_volume();
                if let Some(volume) = self.home.unheld(&name)
                    && !servers.is_empty()
                {
                    self.page = Page::Volume(VolumeForm::attach(name, volume.clone(), servers));
                }
                Step::Stay
            }
            (Some('m'), Selected::Volume(name)) => {
                if let Some(volume) = self.home.held(&name) {
                    let targets = self.home.targets_of(volume);
                    self.page = Page::Volume(VolumeForm::move_to(name, volume.clone(), targets));
                }
                Step::Stay
            }
            (Some('g'), Selected::Volume(name)) => {
                if let Some(volume) = self.home.volumes.iter().find(|v| v.name == name.as_str()) {
                    self.page = Page::Volume(VolumeForm::grow(name, volume.clone()));
                }
                Step::Stay
            }
            (Some('D'), Selected::Volume(name)) if self.home.unheld(&name).is_some() => {
                let action = VolumeAction::Destroy { name };
                let asked = Asked::Volume(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanVolume(action)
            }
            (None, Selected::Cloudflare) if code == KeyCode::Enter => {
                self.page = Page::Cloudflare(Box::new(CloudflarePage::reading()));
                Step::ReadCloudflare { fresh: true }
            }
            (Some('r'), Selected::Cloudflare) if !self.cloudflare_reading => {
                self.cloudflare_reading = true;
                Step::ReadCloudflare { fresh: true }
            }
            _ => Step::Stay,
        }
    }

    /// A key that brings the server page into view also asks for a new read of its server.
    pub fn key(&mut self, key: KeyEvent) -> Step {
        let shown = self.server_shown();
        let step = self.page_key(key);
        self.close_gone();
        self.follow_app();
        match step {
            Step::Stay if !shown && self.server_shown() => self.read_server(),
            step => step,
        }
    }

    fn page_key(&mut self, key: KeyEvent) -> Step {
        let helped = std::mem::take(&mut self.help);
        if key.code == KeyCode::Char('c') && key.modifiers.contains(KeyModifiers::CONTROL) {
            return match self.shown_mut() {
                // A step of a run is never cut: the first press asks whether to stop after it and no
                // press quits until the run is over.
                Page::Run(run) if run.over.is_none() => {
                    run.ctrl_c();
                    Step::Stay
                }
                _ => Step::Quit,
            };
        }
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        if helped {
            return Step::Stay;
        }
        let letter = match key.code {
            KeyCode::Char(c) if plain => Some(c),
            _ => None,
        };
        if self.tab == Tab::Local {
            return self.local_key(key.code, letter);
        }
        if self.server_shown() {
            return self.server_key(key.code, letter);
        }
        if self.app_shown() {
            return self.app_key(key.code, letter);
        }
        // Tab leaves for Local only where the tabs are drawn; elsewhere it is the page's own key.
        if key.code == KeyCode::Tab && matches!(self.page, Page::Unlock(_) | Page::Home) {
            self.tab = Tab::Local;
            self.mac_note = None;
            return Step::ReadMac;
        }
        match (&mut self.page, letter) {
            (Page::First(form), _) => {
                let step = form.key(&key);
                match &step {
                    Step::Create(_) => self.page = Page::Creating(std::mem::take(form)),
                    Step::ListFirst { wanted, .. } => {
                        let form = Behind::First(std::mem::take(form));
                        self.page = Page::Pick(Box::new(Pick::new(form, wanted.clone())));
                    }
                    _ => {}
                }
                step
            }
            (Page::Unlock(_), Some('q')) | (Page::Home, Some('q')) => Step::Quit,
            (Page::Unlock(unlock @ Unlock::Failed(_)), Some('r')) => {
                *unlock = Unlock::Waiting(None);
                Step::Retry
            }
            (Page::Home, _)
                if (plain && matches!(key.code, KeyCode::Up | KeyCode::Down))
                    || matches!(letter, Some('j' | 'k')) =>
            {
                self.move_mark(matches!(key.code, KeyCode::Down) || letter == Some('j'));
                Step::Stay
            }
            (Page::Home, _) => self.home_key(key.code, letter),
            (Page::Cloudflare(page), _) => match page.key(key.code, letter) {
                Heard::Nothing => Step::Stay,
                Heard::Submit(token) => Step::KeepCloudflare(token),
                Heard::Home => {
                    self.page = Page::home();
                    Step::Stay
                }
            },
            (Page::Agent(agent), _) => {
                match (key.code, letter) {
                    (_, Some('y')) => {
                        agent.write(&mut self.home);
                        self.page = Page::home();
                    }
                    (KeyCode::Esc, _) | (_, Some('n')) => self.page = Page::home(),
                    (_, Some('?')) => self.help = true,
                    _ => {}
                }
                Step::Stay
            }
            (Page::New(_), _) if key.code == KeyCode::Esc => {
                self.page = Page::home();
                Step::Stay
            }
            (Page::New(form), _) if form.opens_list(&key) => {
                let form = std::mem::take(form);
                self.page = if form.focus == STORAGE {
                    Page::Storage(Box::new(ChoiceList::new(form)))
                } else {
                    let held = form.profiles.clone().unwrap_or_default();
                    Page::Profiles(Profiles::new(Purpose::New(Box::new(form)), &held))
                };
                Step::Stay
            }
            (Page::Profiles(_), _) => self.profiles_key(key.code, letter),
            (Page::Storage(list), _) => {
                if list.key(key.code, letter)
                    && let Page::Storage(list) = self.swap_page(Page::home())
                {
                    self.page = Page::New(list.form);
                }
                Step::Stay
            }
            (Page::New(form), _) => {
                let step = form.key(&key);
                match &step {
                    Step::PlanServer(action) => {
                        let kept = Kept::New(std::mem::take(form));
                        let asked = Asked::Server(action.clone());
                        self.page = Page::Review(Box::new(Review::new(kept, asked)));
                    }
                    Step::List(wanted) => {
                        let form = Behind::New(std::mem::take(form));
                        let pick = Pick::new(form, wanted.clone());
                        self.page = Page::Pick(Box::new(pick));
                    }
                    _ => {}
                }
                step
            }
            (Page::NewApp(_), _) if key.code == KeyCode::Esc => {
                self.page = Page::home();
                Step::Stay
            }
            (Page::NewApp(form), _) => {
                let step = form.key(&key);
                if let Step::PlanServer(action) = &step {
                    // The form goes with the page, to come back to if the plan is refused.
                    let blank = NewApp::new(form.server.clone(), None, None);
                    let kept = Kept::App(std::mem::replace(form, blank));
                    let asked = Asked::Server(action.clone());
                    self.page = Page::Review(Box::new(Review::new(kept, asked)));
                }
                step
            }
            (Page::Volume(_), _) if key.code == KeyCode::Esc => {
                self.page = Page::home();
                Step::Stay
            }
            (Page::Volume(form), _) => {
                let step = form.key(&key);
                if let Step::PlanVolume(action) = &step {
                    let asked = Asked::Volume(action.clone());
                    // The form goes with the page, to come back to if the plan is refused.
                    if let Page::Volume(form) = self.swap_page(Page::home()) {
                        self.page = Page::Review(Box::new(Review::new(Kept::Volume(form), asked)));
                    }
                }
                step
            }
            (Page::Pick(pick), _) => {
                if pick.key(key.code) {
                    self.leave_pick(None);
                }
                Step::Stay
            }
            (Page::Review(review), Some('P')) if review.offers_full_removal() => {
                let Asked::Server(Action::RemoveApp { server, app, .. }) = review.asked.clone()
                else {
                    return Step::Stay;
                };
                let action = Action::RemoveApp {
                    server,
                    app,
                    purge: true,
                };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(Review::new(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            (Page::Review(review), Some('P')) if review.offers_purge() => {
                let Asked::Server(Action::Destroy { name, purge }) = review.asked.clone() else {
                    return Step::Stay;
                };
                let action = Action::Destroy {
                    name,
                    purge: !purge,
                };
                let asked = Asked::Server(action.clone());
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                Step::PlanServer(action)
            }
            (Page::Review(_) | Page::Run(_), _) => {
                let step = self.plan_run_key(key.code, letter);
                if matches!(step, Step::Run(..)) {
                    self.close_addresses();
                }
                step
            }
            _ => Step::Stay,
        }
    }

    // The review of `asked`; a destroy's knows the volume's row, which its note names: the one of
    // the volume, or the one the destroyed server holds.
    fn review_of(&self, kept: Kept, asked: Asked) -> Review {
        let volume = match &asked {
            Asked::Server(Action::Destroy { name, .. }) => (self.home.volumes.iter())
                .find(|volume| volume.server.as_deref() == Some(name.as_str()))
                .cloned(),
            Asked::Volume(VolumeAction::Destroy { name }) => (self.home.volumes.iter())
                .find(|volume| volume.name == name.as_str())
                .cloned(),
            _ => None,
        };
        let mut review = Review::new(kept, asked);
        review.volume = volume;
        review
    }

    pub fn draw(&self, frame: &mut Frame) {
        draw::screen(self, frame);
    }
}
