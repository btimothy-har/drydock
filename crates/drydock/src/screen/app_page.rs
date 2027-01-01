//! The page of one app, opened with Enter on its row of Cloud: what the record holds of it, and its
//! addresses and its secrets, which are set here. Like the server page it is a view over Cloud's
//! Home, so a plan and a run asked for here come back to it. A token given here is never drawn.

use std::collections::BTreeMap;

use crossterm::event::KeyCode;
use drydock_core::error::Result;
use drydock_core::paths::{APP_USER_PREFIX, DATA_DIR, SECRETS_DIR};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, EnvironmentId, ServerName, Zone};

use crate::engine::{Action, At, EnvironmentChoice};
use crate::op::environments::{Environment, environment_name};
use crate::op::server::login_key_title;

use super::addresses::{Addresses, LABEL_WIDTH, Switch};
use super::draw::{TEXT_WIDTH, broken, chars, right_aligned, rule, windowed_to};
use super::draw_plan_run::indented;
use super::local::row;
use super::plan_run::{Asked, Kept};
use super::scroll::{BODY, Scroll};
use super::{AppRow, Cloudflare, Msg, Page, Screen, ServerLogin, Step, Tab};

/// Where a person makes a service account.
pub const SERVICE_ACCOUNT_LINK: &str = "https://start.1password.com/developer-tools/infrastructure-secrets/serviceaccount/?source=dev-portal";

/// What an app's page needs that Home does not hold: the names of the person's Environments, and
/// the names of the secrets on the server when `login` is given.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AppRead {
    /// The number of this read, which its answers carry: only the last one asked is heard.
    pub read: u64,
    pub app: AppName,
    pub login: Option<ServerLogin>,
}

/// What the page is at.
enum Part {
    Seen,
    /// The list of Environments to choose from, with the mark on one of its rows.
    Choosing {
        at: usize,
    },
    /// The worker records the Environment that was chosen, and makes it when it is a new one.
    Recording(EnvironmentChoice),
    Token(TokenField),
    Addresses(AddressForm),
}

/// The switches of the app's two addresses, set as the app has them at first.
struct AddressForm {
    addresses: Addresses,
    at: Switch,
    /// Why the last Enter was refused, until the next key.
    error: Option<String>,
}

#[derive(Default)]
struct TokenField {
    text: String,
    /// The token does not look whole, and the page said so: the next Enter uses it as it is.
    warned: bool,
    /// Why the token was refused or not kept, until the next key.
    error: Option<String>,
    /// The worker is keeping it.
    keeping: bool,
}

// What a worker answered: nothing yet, what was read, or why it could not be.
type Read<T> = Option<std::result::Result<T, String>>;

pub(super) struct AppPage {
    server: ServerName,
    app: AppName,
    part: Part,
    environments: Read<Vec<Environment>>,
    /// The names of the secrets the server has loaded.
    names: Read<Vec<String>>,
    /// The number of the last read asked for the page; 0 before any.
    asked: u64,
    /// The page was read since it last came into view.
    fresh: bool,
    scroll: Scroll,
}

/// Where the app's secrets stand, by what 1Password holds.
enum Stand<'a> {
    None,
    /// The record has no Environment, and 1Password keeps a token for one: the server was made
    /// again, or the app was.
    TokenOnly(&'a EnvironmentId),
    NeedsToken(&'a EnvironmentId),
    Kept(&'a EnvironmentId),
}

fn stand(row: &AppRow) -> Stand<'_> {
    match (&row.environment, &row.token_for) {
        (None, None) => Stand::None,
        (None, Some(id)) => Stand::TokenOnly(id),
        (Some(id), Some(kept)) if id == kept => Stand::Kept(id),
        (Some(id), _) => Stand::NeedsToken(id),
    }
}

// The name a person knows an Environment by; one whose name is blank, by its id.
fn name_words(environment: &Environment) -> String {
    match environment.name.trim() {
        "" => format!("without a name, {}", environment.id),
        name => name.to_owned(),
    }
}

impl AppPage {
    // The Environments to choose from, and the words of each. The app's own comes first while
    // there is none of its name; one that is there is a row like the others.
    fn choices(&self) -> Vec<(EnvironmentChoice, String)> {
        let Some(Ok(environments)) = &self.environments else {
            return Vec::new();
        };
        let own = environment_name(&self.server, &self.app);
        let named = |name: &str| environments.iter().filter(|e| e.name == name).count();
        let new = (named(&own) == 0).then(|| {
            (
                EnvironmentChoice::Own,
                format!("a new one, named \"{own}\""),
            )
        });
        new.into_iter()
            .chain(environments.iter().map(|environment| {
                let words = match named(&environment.name) {
                    1 => name_words(environment),
                    _ => format!("{} ({})", name_words(environment), environment.id),
                };
                (EnvironmentChoice::Existing(environment.id.clone()), words)
            }))
            .collect()
    }

    // The name of the Environment `id`, once the list of them was read and holds it.
    fn name_of(&self, id: &EnvironmentId) -> Option<String> {
        let Some(Ok(environments)) = &self.environments else {
            return None;
        };
        (environments.iter())
            .find(|environment| environment.id == *id)
            .map(name_words)
    }

    // What the page's Environment row says. One the person cannot open is shown by its id.
    fn environment_words(&self, id: &EnvironmentId) -> String {
        match (&self.environments, self.name_of(id)) {
            (None, _) => "reading …".to_owned(),
            (_, Some(name)) => name,
            _ => format!("{id}, which is not among those 1Password lists for you"),
        }
    }
}

impl TokenField {
    fn edited(&mut self) {
        self.warned = false;
        self.error = None;
    }

    // The token to keep, once the text is one and looks whole or was said not to before.
    fn submit(&mut self) -> Option<Secret> {
        match Secret::token(self.text.clone()) {
            Ok(token) if self.warned || token.is_whole_service_account_token() => {
                self.edited();
                self.keeping = true;
                Some(token)
            }
            Ok(_) => {
                self.warned = true;
                None
            }
            Err(error) => {
                self.error = Some(error.message);
                None
            }
        }
    }

    fn rows(&self, page: &AppPage, vault: &str) -> Vec<String> {
        // As many dots as the row has room for, and the count under them.
        let count = chars(&self.text);
        let mut rows = indented(&format!(
            "Paste the token of the service account that reads the secrets of {}.",
            page.app
        ));
        rows.push(String::new());
        rows.push(format!("  {:<18}{}_", "token", "•".repeat(count.min(49))));
        rows.extend(row("", &format!("{count} characters")));
        rows.push(String::new());
        if self.keeping {
            rows.extend(indented(&format!(
                "Keeping it in 1Password, in vault \"{vault}\" …"
            )));
            rows.push(String::new());
            rows.extend(indented("1Password may ask once more."));
            return rows;
        }
        rows.extend(indented(&format!(
            "drydock keeps it in 1Password, in vault \"{vault}\", and gives it to {}.",
            page.server
        )));
        let said = match &self.error {
            Some(error) => Some(error.as_str()),
            None if self.warned => Some(
                "This does not look like a whole token: the end may be missing. Paste it again, or press Enter to use it as it is.",
            ),
            None => None,
        };
        if let Some(said) = said {
            rows.push(String::new());
            rows.extend(indented(said));
        }
        rows
    }
}

impl AddressForm {
    fn rows(&self, page: &AppPage) -> Vec<String> {
        let app = page.app.as_str();
        let mut rows = indented(&format!("The addresses of {app} on {}:", page.server));
        rows.push(String::new());
        for (switch, label, shown) in [
            (
                Switch::Private,
                "Private",
                self.addresses.private_shown(app),
            ),
            (Switch::Public, "Public", self.addresses.public_shown(app)),
        ] {
            let mark = if switch == self.at { ">" } else { " " };
            rows.push(format!("{mark} {label:<LABEL_WIDTH$}{shown}"));
        }
        rows.push(String::new());
        rows.extend(indented("Private is for the devices your tailnet's policy lets in. Public is for anyone on the Internet: drydock puts no login in front of it."));
        rows.push(String::new());
        rows.extend(indented(&format!(
            "{app} keeps running, with its port, data, login key and secrets."
        )));
        for said in (self.error.as_deref().into_iter()).chain(self.addresses.why_no_domains()) {
            rows.push(String::new());
            rows.extend(indented(said));
        }
        rows
    }
}

impl Screen {
    /// Whether Cloud shows an app's page.
    pub(super) fn app_shown(&self) -> bool {
        self.tab == Tab::Cloud && matches!(self.page, Page::Home) && self.opened_app.is_some()
    }

    /// Opens the page of the marked app; the mark is held on it while the page is open.
    pub(super) fn open_app(&mut self, server: ServerName, app: AppName) {
        self.hold_mark();
        self.opened_app = Some(AppPage {
            server,
            app,
            part: Part::Seen,
            environments: None,
            names: None,
            asked: 0,
            fresh: false,
            scroll: Scroll::default(),
        });
    }

    // Home's row of the app whose page is open.
    fn app_row(&self) -> Option<&AppRow> {
        let page = self.opened_app.as_ref()?;
        let server = (self.home.servers.iter()).find(|s| s.name == page.server.as_str())?;
        server.apps.iter().find(|a| a.name == page.app.as_str())
    }

    fn app_row_mut(&mut self) -> Option<&mut AppRow> {
        let page = self.opened_app.as_ref()?;
        let server = (self.home.servers.iter_mut()).find(|s| s.name == page.server.as_str())?;
        (server.apps.iter_mut()).find(|a| a.name == page.app.as_str())
    }

    /// After every key and message: the page closes once Home holds no app of its name, and is
    /// read each time it comes into view.
    pub(super) fn follow_app(&mut self) {
        if self.app_row().is_none() {
            self.opened_app = None;
        }
        let shown = self.app_shown();
        let Some(page) = &mut self.opened_app else {
            return;
        };
        if !shown {
            page.fresh = false;
        } else if matches!(page.part, Part::Seen) && !page.fresh {
            page.fresh = true;
            self.read_app();
        }
    }

    // Queues what the page shows and Home does not hold: nothing for an app without secrets.
    fn read_app(&mut self) {
        let Some(row) = self.app_row() else { return };
        let on_server = match stand(row) {
            Stand::None => return,
            Stand::TokenOnly(_) | Stand::NeedsToken(_) => false,
            Stand::Kept(_) => true,
        };
        let Some(page) = &self.opened_app else { return };
        let row = (self.home.servers.iter()).find(|s| s.name == page.server.as_str());
        self.app_reads += 1;
        let login = row
            .zip(self.home.tailnet.as_ref())
            .filter(|_| on_server)
            .map(|(row, tailnet)| ServerLogin {
                read: self.app_reads,
                server: page.server.clone(),
                host: format!("{}.{tailnet}", page.server),
                host_key: row.host_key.clone(),
            });
        // With no tailnet known there is nothing to log in to.
        let names = (on_server && login.is_none()).then(|| Err(String::new()));
        self.ask_app(login, names);
    }

    // A read numbered `app_reads`.
    fn ask_app(&mut self, login: Option<ServerLogin>, names: Read<Vec<String>>) {
        let Some(page) = &mut self.opened_app else {
            return;
        };
        page.asked = self.app_reads;
        page.environments = None;
        page.names = names;
        self.due_app = Some(AppRead {
            read: page.asked,
            app: page.app.clone(),
            login,
        });
    }

    /// The read the app's page waits for, once: the caller answers it with exactly one
    /// `Msg::Environments` and, when it has a login, exactly one `Msg::SecretNames`.
    pub fn take_app_read(&mut self) -> Option<AppRead> {
        self.due_app.take()
    }

    /// The answers to the open page are heard; any other message goes on.
    pub(super) fn app_on(&mut self, msg: Msg) -> Option<Msg> {
        let current = self.app_row().and_then(|row| row.environment.clone());
        let Some(page) = &mut self.opened_app else {
            return match msg {
                Msg::Environments(..)
                | Msg::SecretNames(..)
                | Msg::EnvironmentChosen(_)
                | Msg::TokenKept(_)
                | Msg::LinkOpened(_) => None,
                msg => Some(msg),
            };
        };
        match msg {
            Msg::Environments(asked, read) => {
                if page.asked == asked {
                    page.environments = Some(read.map_err(|error| error.message).map(|mut all| {
                        all.sort_by(|a, b| (&a.name, &a.id).cmp(&(&b.name, &b.id)));
                        all
                    }));
                    // The mark starts on the Environment the app has, else on the one of its name.
                    let own = environment_name(&page.server, &page.app);
                    let choices = page.choices();
                    let at_first = (choices.iter())
                        .position(|(choice, _)| {
                            matches!(choice, EnvironmentChoice::Existing(id) if Some(id) == current.as_ref())
                        })
                        .or_else(|| choices.iter().position(|(_, words)| words.starts_with(&own)))
                        .unwrap_or(0);
                    if let Part::Choosing { at } = &mut page.part {
                        *at = at_first;
                    }
                }
            }
            Msg::SecretNames(asked, read) => {
                if page.asked == asked {
                    page.names = Some(read.map_err(|error| error.message));
                }
            }
            Msg::EnvironmentChosen(chosen) => {
                if matches!(page.part, Part::Recording(_)) {
                    page.fresh = false;
                    self.app_part(Part::Seen);
                    match chosen {
                        Ok(id) => {
                            if let Some(row) = self.app_row_mut() {
                                row.environment = Some(id);
                            }
                        }
                        Err(error) => {
                            self.home.note =
                                Some(format!("The Environment was not set: {}", error.message));
                        }
                    }
                }
            }
            Msg::TokenKept(kept) => self.token_kept(kept),
            Msg::LinkOpened(opened) => {
                if let Err(error) = opened {
                    self.home.note = Some(format!("The browser did not open: {}", error.message));
                }
            }
            msg => return Some(msg),
        }
        None
    }

    // A kept token is followed by the plan that has the server load the secrets with it, which
    // the same worker makes.
    fn token_kept(&mut self, kept: Result<()>) {
        let Some(page) = &mut self.opened_app else {
            return;
        };
        let Part::Token(field) = &mut page.part else {
            return;
        };
        if !field.keeping {
            return;
        }
        if let Err(error) = kept {
            field.keeping = false;
            field.error = Some(format!("The token was not kept: {}", error.message));
            return;
        }
        let asked = Asked::Server(Action::Secrets {
            server: page.server.clone(),
            app: page.app.clone(),
        });
        self.app_part(Part::Seen);
        if let Some(row) = self.app_row_mut() {
            row.token_for = row.environment.clone();
        }
        self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
    }

    /// The keys of the bar; `x` is the app row's, on which the mark is held.
    pub(super) fn app_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let Some((page, row)) = self.opened_app.as_ref().zip(self.app_row()) else {
            return Step::Stay;
        };
        match &page.part {
            Part::Seen => {}
            Part::Choosing { at } => {
                let at = *at;
                return self.choosing_key(at, code, letter);
            }
            Part::Recording(_) => return Step::Stay,
            Part::Token(_) => return self.token_key(code, letter),
            Part::Addresses(_) => return self.addresses_key(code),
        }
        // Whether the bar names each of these keys where the secrets stand.
        let (set_up, load, token, other, remove) = match stand(row) {
            Stand::None => (true, false, false, false, true),
            Stand::TokenOnly(_) => (false, true, false, true, true),
            Stand::NeedsToken(_) => (false, false, true, true, false),
            Stand::Kept(_) => (false, true, true, true, true),
        };
        let link = matches!(stand(row), Stand::NeedsToken(_));
        let (server, app) = (page.server.clone(), page.app.clone());
        match (code, letter) {
            (KeyCode::Esc, _) => {
                self.opened_app = None;
                Step::Stay
            }
            (_, Some('q')) => Step::Quit,
            (_, Some('a')) => self.open_addresses(),
            (_, Some('s')) if set_up => self.choose(),
            (_, Some('e')) if other => self.choose(),
            (_, Some('t')) if token => {
                self.home.note = None;
                self.app_part(Part::Token(TokenField::default()));
                Step::Stay
            }
            (_, Some('o')) if link => {
                self.home.note = None;
                Step::OpenLink
            }
            (_, Some('r')) if load => {
                self.home.note = None;
                let asked = Asked::Server(Action::Secrets { server, app });
                let step = asked.plan_step();
                self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                step
            }
            (_, Some('x')) if remove => {
                self.home.note = None;
                self.home_key(code, letter)
            }
            _ => self.scroll_app(code, letter),
        }
    }

    fn scroll_app(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let total = self.app_body().len();
        if let Some(page) = &mut self.opened_app {
            page.scroll.key(code, letter, total);
        }
        Step::Stay
    }

    fn app_part(&mut self, part: Part) {
        if let Some(page) = &mut self.opened_app {
            // A list and its answers replace what the page had read: it is read again after.
            if matches!(part, Part::Seen) && matches!(page.part, Part::Choosing { .. }) {
                page.fresh = false;
            }
            page.part = part;
            page.scroll = Scroll::default();
        }
    }

    // The list of Environments, read anew.
    fn choose(&mut self) -> Step {
        self.home.note = None;
        self.app_part(Part::Choosing { at: 0 });
        self.app_reads += 1;
        self.ask_app(None, None);
        Step::Stay
    }

    fn choosing_key(&mut self, at: usize, code: KeyCode, letter: Option<char>) -> Step {
        let Some(page) = &self.opened_app else {
            return Step::Stay;
        };
        let mut choices = page.choices();
        if choices.is_empty() && code != KeyCode::Esc {
            return self.scroll_app(code, letter);
        }
        let last = choices.len().saturating_sub(1);
        let part = match (code, letter) {
            (KeyCode::Up, _) | (_, Some('k')) => Part::Choosing {
                at: at.saturating_sub(1),
            },
            (KeyCode::Down, _) | (_, Some('j')) => Part::Choosing {
                at: (at + 1).min(last),
            },
            (KeyCode::Esc, _) => Part::Seen,
            (KeyCode::Enter, _) if at < choices.len() => {
                let (choice, _) = choices.swap_remove(at);
                let step = Step::ChooseEnvironment {
                    server: page.server.clone(),
                    app: page.app.clone(),
                    choice: choice.clone(),
                };
                self.app_part(Part::Recording(choice));
                return step;
            }
            _ => return Step::Stay,
        };
        self.app_part(part);
        Step::Stay
    }

    // Every letter goes into the field. What a paste holds beside the token (a space, a line
    // break in its middle) does not: a token has none.
    fn token_key(&mut self, code: KeyCode, letter: Option<char>) -> Step {
        let Some(page) = &mut self.opened_app else {
            return Step::Stay;
        };
        let Part::Token(field) = &mut page.part else {
            return Step::Stay;
        };
        match (code, letter) {
            _ if field.keeping => {}
            (KeyCode::Esc, _) => self.app_part(Part::Seen),
            (KeyCode::Backspace, _) => {
                field.edited();
                field.text.pop();
            }
            (KeyCode::Enter, _) => {
                if let Some(token) = field.submit() {
                    return Step::KeepToken {
                        server: page.server.clone(),
                        app: page.app.clone(),
                        token,
                    };
                }
            }
            (_, Some(c)) if !c.is_control() && !c.is_whitespace() => {
                field.edited();
                field.text.push(c);
            }
            // The letters are the token's: only the other keys scroll.
            _ => return self.scroll_app(code, None),
        }
        Step::Stay
    }

    // The app's addresses as switches; the domains are asked for while they are looked at.
    fn open_addresses(&mut self) -> Step {
        self.home.note = None;
        let Some((page, row)) = self.opened_app.as_ref().zip(self.app_row()) else {
            return Step::Stay;
        };
        let domain = (row.public.as_ref())
            .and_then(|host| host.strip_prefix(&format!("{}.", page.app)))
            .and_then(|domain| Zone::try_from(domain.to_owned()).ok());
        let tailnet = self.home.tailnet.clone();
        let form = AddressForm {
            addresses: Addresses::held(row.private.is_some(), domain, tailnet),
            at: Switch::Private,
            error: None,
        };
        self.app_part(Part::Addresses(form));
        Step::ReadCloudflare { fresh: false }
    }

    /// The switches hear what Cloudflare said of the token, when they are open.
    pub(super) fn addresses_hear(&mut self, answer: &Cloudflare) {
        if let Some(page) = &mut self.opened_app
            && let Part::Addresses(form) = &mut page.part
        {
            form.addresses.hears(answer.clone());
        }
    }

    fn addresses_key(&mut self, code: KeyCode) -> Step {
        let Some(page) = &mut self.opened_app else {
            return Step::Stay;
        };
        let Part::Addresses(form) = &mut page.part else {
            return Step::Stay;
        };
        form.error = None;
        match code {
            KeyCode::Esc => self.app_part(Part::Seen),
            KeyCode::Tab | KeyCode::BackTab | KeyCode::Up | KeyCode::Down => {
                form.at = match form.at {
                    Switch::Private => Switch::Public,
                    Switch::Public => Switch::Private,
                };
            }
            KeyCode::Enter if form.addresses.none() => {
                form.error = Some(format!(
                    "{0} needs an address: turn Private or Public on. To take {0} off {1}, go back and press x.",
                    page.app, page.server
                ));
            }
            KeyCode::Enter => match form.addresses.host(&page.app) {
                Ok(public) => {
                    let asked = Asked::Server(Action::SwitchApp {
                        server: page.server.clone(),
                        app: page.app.clone(),
                        own: Some(At {
                            private: form.addresses.private,
                            public,
                        }),
                        services: BTreeMap::new(),
                    });
                    self.app_part(Part::Seen);
                    let step = asked.plan_step();
                    self.page = Page::Review(Box::new(self.review_of(Kept::Home, asked)));
                    return step;
                }
                Err(why) => form.error = Some(why),
            },
            code => form.addresses.key(form.at, code),
        }
        Step::Stay
    }

    /// What the page's worker is at, when it is: a quit then waits for it.
    pub(super) fn app_working(&self) -> Option<&'static str> {
        match &self.opened_app.as_ref()?.part {
            Part::Recording(_) => Some("the recording of the Environment in 1Password"),
            Part::Token(field) if field.keeping => Some("the writing of the token to 1Password"),
            _ => None,
        }
    }

    /// The header, the rows and the bar of the open page.
    pub(super) fn app_page(&self) -> Option<(String, Vec<String>, String)> {
        let page = self.opened_app.as_ref()?;
        let header = right_aligned(
            " drydock ─ cloud app",
            &format!("{} · {}", page.server, page.app),
        );
        let mut rows = vec![rule()];
        let letters = !matches!(page.part, Part::Token(_));
        rows.extend(page.scroll.window(self.app_body(), letters));
        let bar = match (&page.part, stand(self.app_row()?)) {
            (Part::Seen, Stand::None) => {
                "Esc back   a addresses   s set up secrets   x remove app   q quit"
            }
            (Part::Seen, Stand::TokenOnly(_)) => {
                "Esc back   a addresses   r load again   e Environment   x remove app   q quit"
            }
            (Part::Seen, Stand::NeedsToken(_)) => {
                "Esc back   a addresses   t token   o 1password.com   e Environment   q quit"
            }
            (Part::Seen, Stand::Kept(_)) => {
                "Esc back   a addresses   r load   t token   e Environment   x remove   q quit"
            }
            (Part::Choosing { .. }, _) if page.choices().is_empty() => "Esc back",
            (Part::Choosing { .. }, _) => "Up/Down choose   Enter use it   Esc back",
            (Part::Token(field), _) if !field.keeping => "Enter continue   Esc back",
            (Part::Recording(_) | Part::Token(_), _) => "Ctrl-c quit",
            (Part::Addresses(form), _) => match form.addresses.keys_named(form.at) {
                (false, _) => "Tab next   Enter review   Esc back",
                (true, false) => "Tab next   Space on/off   Enter review   Esc back",
                (true, true) => "Tab next   Space on/off   ←/→ domain   Enter review   Esc back",
            },
        };
        Some((header, rows, bar.to_owned()))
    }

    // What the page holds under its rule, before it is scrolled.
    fn app_body(&self) -> Vec<String> {
        let Some((page, row)) = self.opened_app.as_ref().zip(self.app_row()) else {
            return Vec::new();
        };
        match &page.part {
            Part::Seen => self.seen_rows(page, row),
            Part::Choosing { at } => choosing_rows(page, *at),
            Part::Recording(choice) => {
                let what = match choice {
                    EnvironmentChoice::Own => format!(
                        "Making the Environment \"{}\" in 1Password and recording it …",
                        environment_name(&page.server, &page.app)
                    ),
                    EnvironmentChoice::Existing(_) => {
                        "Recording the Environment in 1Password …".to_owned()
                    }
                };
                let mut rows = indented(&what);
                rows.push(String::new());
                rows.extend(indented("1Password may ask once more."));
                rows
            }
            Part::Token(field) => field.rows(page, &self.home.vault),
            Part::Addresses(form) => form.rows(page),
        }
    }

    fn seen_rows(&self, page: &AppPage, app: &AppRow) -> Vec<String> {
        let (server, name) = (&page.server, &page.app);
        let or_none = |address: &Option<String>| address.clone().unwrap_or("none".to_owned());
        // A note comes first: under the rest it could be out of sight.
        let mut rows = Vec::new();
        if let Some(note) = &self.home.note {
            rows.extend(indented(note));
            rows.push(String::new());
        }
        rows.extend(row("APP", &format!("{name} on {server}")));
        rows.extend(row("private address", &or_none(&app.private)));
        rows.extend(row("public address", &or_none(&app.public)));
        rows.extend(row("port", &app.port.to_string()));
        rows.extend(row(
            "login",
            &format!("ssh {APP_USER_PREFIX}{name}@{server}"),
        ));
        if app.old_key {
            rows.extend(row(
                "",
                &format!("works after an update: press u on {server}'s page"),
            ));
        }
        rows.extend(row(
            "login key",
            &format!("\"{}\" in 1Password", login_key_title(server, name)),
        ));
        let on_a_volume = (self.home.volumes.iter())
            .any(|volume| volume.server.as_deref() == Some(server.as_str()));
        rows.extend(row(
            "data",
            &if on_a_volume {
                format!("{DATA_DIR}/{name}")
            } else {
                format!("none: {server} has no volume")
            },
        ));
        rows.push(String::new());
        match stand(app) {
            Stand::None => {
                rows.extend(row("SECRETS", "none"));
                rows.push(String::new());
                rows.extend(indented("With a 1Password Environment, the server loads its secrets into a file that only this app can read. Press s to set it up."));
            }
            Stand::TokenOnly(id) => {
                rows.extend(row("SECRETS", "none on this server yet"));
                rows.extend(row("Environment", &page.environment_words(id)));
                rows.extend(row("token", "kept in 1Password"));
                rows.push(String::new());
                rows.extend(indented(&format!("1Password still keeps what {name} had here before. Press r, and {server} loads its secrets again.")));
            }
            Stand::NeedsToken(id) => {
                rows.extend(row("SECRETS", "needs a token"));
                rows.extend(row("Environment", &page.environment_words(id)));
                rows.push(String::new());
                rows.extend(token_steps(page, id));
            }
            Stand::Kept(id) => rows.extend(kept_rows(page, id)),
        }
        rows
    }
}

fn choosing_rows(page: &AppPage, at: usize) -> Vec<String> {
    let mut rows = indented(&format!(
        "Which 1Password Environment holds the secrets of {}?",
        page.app
    ));
    rows.push(String::new());
    match &page.environments {
        None => rows.extend(indented("Reading your Environments from 1Password …")),
        Some(Err(why)) => rows.extend(indented(&format!(
            "The Environments could not be read: {why}"
        ))),
        Some(Ok(_)) => {
            let mut listed = Vec::new();
            // The last row of the marked one, whose name can be longer than a row.
            let mut last = None;
            for (i, (_, words)) in page.choices().iter().enumerate() {
                listed.extend(under(if i == at { "> " } else { "  " }, words));
                if i == at {
                    last = Some(listed.len() - 1);
                }
            }
            let after = indented(&format!(
                "{} gets everything that is in the Environment.",
                page.app
            ));
            // The question and what follows the list stay in view.
            let room = BODY - rows.len() - 1 - after.len();
            rows.extend(windowed_to(listed, room, last));
            rows.push(String::new());
            rows.extend(after);
        }
    }
    rows
}

// What a person does until there is a token, with the names 1password.com shows.
fn token_steps(page: &AppPage, id: &EnvironmentId) -> Vec<String> {
    let mut rows = numbered(
        1,
        "In the 1Password app, open this Environment and type the secrets in.",
    );
    rows.extend(numbered(
        2,
        "On 1password.com, choose Create a Service Account (o opens it):",
    ));
    let (first, rest) =
        SERVICE_ACCOUNT_LINK.split_at(SERVICE_ACCOUNT_LINK.find("serviceaccount/").unwrap_or(0));
    rows.extend([format!("     {first}"), format!("     {rest}")]);
    let only = page
        .name_of(id)
        .map_or("this one".to_owned(), |name| format!("\"{name}\""));
    let own = environment_name(&page.server, &page.app);
    for (at, what) in [
        ("Set up your service account", format!("name it \"{own}\"")),
        ("Vault access", "choose none".to_owned()),
        (
            "Environment access",
            format!("Choose environments: only {only}"),
        ),
        (
            "Save service account token",
            "save it in 1Password, then copy it".to_owned(),
        ),
    ] {
        rows.extend(under(&format!("     {at:<28}"), &what));
    }
    rows.extend(numbered(3, "Press t here and paste the token."));
    rows
}

fn numbered(number: usize, what: &str) -> Vec<String> {
    under(&format!("  {number}  "), what)
}

// `what` beside `lead`, its further lines set under its first.
fn under(lead: &str, what: &str) -> Vec<String> {
    let width = TEXT_WIDTH + 2 - chars(lead);
    super::draw::wrapped(&broken(what, width), width)
        .iter()
        .enumerate()
        .map(|(i, line)| {
            let indent = " ".repeat(chars(lead));
            format!("{}{line}", if i == 0 { lead } else { &indent })
        })
        .collect()
}

fn kept_rows(page: &AppPage, id: &EnvironmentId) -> Vec<String> {
    let name = &page.app;
    let (loaded, names) = match &page.names {
        None => ("reading …".to_owned(), Some("reading …".to_owned())),
        Some(Err(_)) => {
            let said = "could not be reached".to_owned();
            (said.clone(), Some(said))
        }
        Some(Ok(names)) if names.is_empty() => ("none loaded".to_owned(), None),
        Some(Ok(names)) => (format!("{} loaded", names.len()), Some(names.join(", "))),
    };
    let mut rows = row("SECRETS", &loaded);
    rows.extend(row("Environment", &page.environment_words(id)));
    rows.extend(row("token", "kept in 1Password"));
    let Some(names) = names else {
        rows.push(String::new());
        rows.extend(indented(&format!("{} has loaded no secrets for {name}: the Environment held none, or the last read failed. Press r: {0} reads it again, and says why when it cannot.", page.server)));
        return rows;
    };
    rows.extend(row("names", &names));
    rows.extend(row(
        "file",
        &format!("{SECRETS_DIR}/{APP_USER_PREFIX}{name}/secrets.env"),
    ));
    rows.push(String::new());
    rows.extend(indented(
        "After a change in 1Password, press r, then restart the app: until then it keeps the old values.",
    ));
    rows
}
