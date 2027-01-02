//! The app page: Enter on an app's row of Cloud opens it, with what the record holds of the app
//! and its secrets, which are set up there.

use crossterm::event::KeyCode;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::engine::{Action, EnvironmentChoice};
use drydock::op::environments::Environment;
use drydock::screen::{AppRead, AppRow, Home, Msg, Screen, Selected, ServerLogin, Step};
use drydock_core::error::Error;
use drydock_core::types::{AppName, EnvironmentId, Hostname, Port, ServerName, VolumeKind};

use super::home::{server, shown, volume};
use super::new_server::plan_step;
use super::*;

const NONE_BAR: &str = "Esc back   a addresses   s set up secrets   x remove app   q quit";
const NEEDS_BAR: &str =
    "Esc back   a addresses   t token   o 1password.com   e Environment   q quit";
const KEPT_BAR: &str =
    "Esc back   a addresses   r load   t token   e Environment   x remove   q quit";
const TOKEN_BAR: &str = "Enter continue   Esc back";

/// What every state of web's page begins with.
const APP: [&str; 10] = [
    " drydock ─ cloud app                                                test1 · web",
    "────────────────────────────────────────────────────────────────────────────────",
    "  APP               web on test1",
    "  private address   web.example-tailnet.ts.net",
    "  public address    none",
    "  port              18080",
    "  login             ssh app-web@test1",
    "  login key         \"login key test1 web\" in 1Password",
    "  data              none: test1 has no volume",
    "",
];

fn web() -> AppName {
    AppName::try_from("web".to_owned()).unwrap()
}

fn test1() -> ServerName {
    ServerName::try_from("test1".to_owned()).unwrap()
}

fn id(id: &str) -> EnvironmentId {
    EnvironmentId::try_from(id.to_owned()).unwrap()
}

/// Home with the app web on test1: its Environment in the record, and the one its kept token is
/// for.
fn home_with(environment: Option<&str>, token_for: Option<&str>) -> Home {
    let web = AppRow {
        name: "web".to_owned(),
        address: "private  web.example-tailnet.ts.net".to_owned(),
        private: Some("web.example-tailnet.ts.net".to_owned()),
        public: None,
        port: Port::try_from(18080).unwrap(),
        services: Vec::new(),
        environment: environment.map(id),
        token_for: token_for.map(id),
        old_key: false,
    };
    Home {
        servers: vec![server("test1", vec![web])],
        tailnet: Some(Hostname::try_from("example-tailnet.ts.net".to_owned()).unwrap()),
        ..Home::default()
    }
}

/// web's page, right after Enter on its row.
fn opened(home: Home) -> Screen {
    let mut screen = shown(home);
    screen.key(key(KeyCode::Down));
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    screen
}

fn without_secrets() -> Screen {
    opened(home_with(None, None))
}

/// The page of an app that has the Environment env1 and no token, its name read.
fn needs_a_token() -> Screen {
    let mut screen = opened(home_with(Some("env1"), None));
    answer(&mut screen, &[("env1", "drydock test1 web")]);
    screen
}

/// The page of an app whose token is kept, once the server named `names`.
fn loaded(names: &[&str]) -> Screen {
    let mut screen = opened(home_with(Some("env1"), Some("env1")));
    let read = answer(&mut screen, &[("env1", "drydock test1 web")]);
    let names = names.iter().map(|name| (*name).to_owned()).collect();
    screen.on(Msg::SecretNames(read, Ok(names)));
    screen
}

/// Answers the read the page asked for with the Environments (id, name), and gives its number.
fn answer(screen: &mut Screen, environments: &[(&str, &str)]) -> u64 {
    let read = screen
        .take_app_read()
        .expect("the page asked for a read")
        .read;
    let environments = (environments.iter())
        .map(|(it, name)| Environment {
            id: id(it),
            name: (*name).to_owned(),
        })
        .collect();
    screen.on(Msg::Environments(read, Ok(environments)));
    read
}

/// web's page with these rows under what every state begins with.
fn web_page(rows: &[&str], bar: &str) -> String {
    page(&[&APP, rows].concat(), bar)
}

// A page that has only its header in common with the app's.
fn part_page(rows: &[&str], bar: &str) -> String {
    page(&[&APP[..2], rows].concat(), bar)
}

/// A token as 1Password makes them, `length` characters long: `ops_` and an object of JSON in
/// base64.
fn token_of(length: usize) -> String {
    const LETTERS: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    assert!(length.is_multiple_of(4));
    let bytes = (length - 4) / 4 * 3;
    let json = format!("{{\"k\":\"{}\"}}", "x".repeat(bytes - 8));
    let mut token = "ops_".to_owned();
    for three in json.as_bytes().chunks(3) {
        let bits = three.iter().fold(0, |bits, b| bits << 8 | usize::from(*b));
        for shift in [18, 12, 6, 0] {
            token.push(char::from(LETTERS[bits >> shift & 63]));
        }
    }
    token
}

/// The token field with `text` typed.
fn typed(text: &str) -> Screen {
    let mut screen = needs_a_token();
    screen.key(press('t'));
    type_text(&mut screen, text);
    screen
}

fn kept_token(step: &Step) -> Option<String> {
    match step {
        Step::KeepToken { server, app, token } if *server == test1() && *app == web() => {
            Some(reveal(token))
        }
        _ => None,
    }
}

#[test]
fn an_app_without_secrets_says_how_to_set_them_up_and_its_page_reads_nothing() {
    let mut screen = without_secrets();

    assert_eq!(screen.take_app_read(), None);
    assert_eq!(screen.selected(), None);
    assert_eq!(
        text(&screen),
        web_page(
            &[
                "  SECRETS           none",
                "",
                "  With a 1Password Environment, the server loads its secrets into a file that",
                "  only this app can read. Press s to set it up.",
            ],
            NONE_BAR
        )
    );
}

#[test]
fn esc_goes_back_to_cloud_with_the_mark_on_the_app() {
    let mut cloud = shown(home_with(None, None));
    cloud.key(key(KeyCode::Down));
    let mut screen = without_secrets();

    assert!(is_stay(screen.key(key(KeyCode::Esc))));

    assert_eq!(text(&screen), text(&cloud));
    assert_eq!(screen.selected(), Some(Selected::App(test1(), web())));
}

#[test]
fn s_lists_the_environments_by_name_and_enter_takes_a_new_one_or_the_marked_one() {
    let question = "  Which 1Password Environment holds the secrets of web?";
    let after = "  web gets everything that is in the Environment.";
    let mut screen = without_secrets();
    screen.key(press('s'));
    assert_eq!(
        text(&screen),
        part_page(
            &[question, "", "  Reading your Environments from 1Password …"],
            "Esc back"
        )
    );
    answer(&mut screen, &[("e2", "shop"), ("e1", "blog")]);
    let new = "a new one, named \"drydock test1 web\"";
    assert_eq!(
        text(&screen),
        part_page(
            &[
                question,
                "",
                &format!("> {new}"),
                "  blog",
                "  shop",
                "",
                after
            ],
            "Up/Down choose   Enter use it   Esc back"
        )
    );
    // (the Downs, what Enter takes, what the page says then)
    let table = [
        (
            0,
            EnvironmentChoice::Own,
            "  Making the Environment \"drydock test1 web\" in 1Password and recording it …",
        ),
        (
            2,
            EnvironmentChoice::Existing(id("e2")),
            "  Recording the Environment in 1Password …",
        ),
    ];
    for (downs, wanted, says) in table {
        let mut screen = without_secrets();
        screen.key(press('s'));
        answer(&mut screen, &[("e2", "shop"), ("e1", "blog")]);
        for _ in 0..downs {
            screen.key(key(KeyCode::Down));
        }

        let step = screen.key(key(KeyCode::Enter));

        let Step::ChooseEnvironment {
            server,
            app,
            choice,
        } = step
        else {
            panic!("{step:?}")
        };
        assert_eq!((server, app, choice), (test1(), web(), wanted));
        assert_eq!(
            text(&screen),
            part_page(&[says, "", "  1Password may ask once more."], "Ctrl-c quit")
        );
    }
}

#[test]
fn an_environment_of_the_apps_own_name_is_offered_in_place_of_a_new_one_and_marked() {
    // (case, the Environments, the rows of the list)
    let table = [
        (
            "one",
            vec![("e1", "blog"), ("e2", "drydock test1 web")],
            vec!["  blog", "> drydock test1 web"],
        ),
        (
            "a blank name before it",
            vec![("e1", " "), ("e2", "drydock test1 web")],
            vec!["  without a name, e1", "> drydock test1 web"],
        ),
        (
            "two of the name",
            vec![("e1", "drydock test1 web"), ("e2", "drydock test1 web")],
            vec!["> drydock test1 web (e1)", "  drydock test1 web (e2)"],
        ),
    ];
    for (case, environments, wanted) in table {
        let mut screen = without_secrets();
        screen.key(press('s'));

        answer(&mut screen, &environments);

        assert_eq!(rows(&screen, 80, 24)[4..6], wanted, "{case}");
    }
}

#[test]
fn a_long_list_of_environments_keeps_the_mark_the_question_and_the_key_bar_in_view() {
    let names: Vec<String> = (10..60).map(|n| format!("project {n}")).collect();
    let environments: Vec<(&str, &str)> = names.iter().map(|n| (&n[8..], n.as_str())).collect();
    let mut screen = without_secrets();
    screen.key(press('s'));
    answer(&mut screen, &environments);

    for _ in 0..50 {
        screen.key(key(KeyCode::Down));
    }

    let drawn = rows(&screen, 80, 24);
    assert!(drawn.contains(&"> project 59".to_owned()), "{drawn:?}");
    assert_eq!(
        drawn[2],
        "  Which 1Password Environment holds the secrets of web?"
    );
    assert_eq!(
        drawn[21],
        "  web gets everything that is in the Environment."
    );
}

#[test]
fn long_names_in_the_list_wrap_and_the_marked_one_is_whole_in_view() {
    let name = "drydock production-server-in-frankfurt1 orchard-shop-frontend";
    let ids: Vec<String> = (10..30)
        .map(|n| format!("abcdefghijklmnopqrstuvwx{n}"))
        .collect();
    let environments: Vec<(&str, &str)> = ids.iter().map(|id| (id.as_str(), name)).collect();
    let mut screen = without_secrets();
    screen.key(press('s'));
    answer(&mut screen, &environments);

    for id in &ids {
        screen.key(key(KeyCode::Down));

        let drawn = rows(&screen, 80, 24);
        let marked = drawn.iter().position(|row| row.starts_with("> ")).unwrap();
        assert_eq!(drawn[marked], format!("> {name}"));
        assert_eq!(drawn[marked + 1], format!("  ({id})"));
    }
}

/// Every word drawn under the header while Down is pressed to the end.
fn scrolled_through(screen: &mut Screen) -> String {
    let mut seen = rows(screen, 80, 24)[2..21].to_vec();
    while rows(screen, 80, 24)[21].contains("more below") {
        screen.key(key(KeyCode::Down));
        seen.push(rows(screen, 80, 24)[20].clone());
    }
    let words: Vec<String> = (seen.join(" ").split_whitespace())
        .map(str::to_owned)
        .collect();
    words.join(" ")
}

#[test]
fn a_long_reason_in_the_list_or_the_token_field_scrolls_to_its_end() {
    let long = format!("{}end", "word ".repeat(400));
    let mut list = without_secrets();
    list.key(press('s'));
    let read = list.take_app_read().unwrap().read;
    list.on(Msg::Environments(read, Err(Error::failure(&*long))));
    let mut field = typed(&token_of(400));
    field.key(key(KeyCode::Enter));
    field.on(Msg::TokenKept(Err(Error::failure(&*long))));

    for mut screen in [list, field] {
        let words = scrolled_through(&mut screen);

        assert!(words.ends_with(&long), "{words}");
    }
}

#[test]
fn the_page_opens_at_its_top_after_the_token_field_was_scrolled() {
    let mut screen = typed(&token_of(400));
    screen.key(key(KeyCode::Enter));
    let long = "word ".repeat(400);
    screen.on(Msg::TokenKept(Err(Error::failure(long))));
    screen.key(key(KeyCode::PageDown));
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::TokenKept(Ok(())));
    screen.on(Msg::Planned(Err(Error::failure("test1 is offline"))));

    let read = answer(&mut screen, &[("env1", "drydock test1 web")]);
    let names = (0..200).map(|n| format!("SECRET_NAME_{n}")).collect();
    screen.on(Msg::SecretNames(read, Ok(names)));

    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  The plan could not be made: test1 is offline"
    );
}

#[test]
fn a_list_that_could_not_be_read_says_why_and_offers_nothing() {
    let mut screen = without_secrets();
    screen.key(press('s'));
    let read = screen.take_app_read().unwrap().read;

    screen.on(Msg::Environments(
        read,
        Err(Error::failure("1Password is locked")),
    ));

    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert_eq!(
        text(&screen),
        part_page(
            &[
                "  Which 1Password Environment holds the secrets of web?",
                "",
                "  The Environments could not be read: 1Password is locked",
            ],
            "Esc back"
        )
    );
}

const STEPS: [&str; 12] = [
    "  SECRETS           needs a token",
    "  Environment       drydock test1 web",
    "",
    "  1  In the 1Password app, open this Environment and type the secrets in.",
    "  2  On 1password.com, choose Create a Service Account (o opens it):",
    "     https://start.1password.com/developer-tools/infrastructure-secrets/",
    "     serviceaccount/?source=dev-portal",
    "     Set up your service account  name it \"drydock test1 web\"",
    "     Vault access                 choose none",
    "     Environment access           Choose environments: only \"drydock test1 web\"",
    "     Save service account token   save it in 1Password, then copy it",
    "  3  Press t here and paste the token.",
];

#[test]
fn a_chosen_environment_is_shown_with_the_steps_to_its_token() {
    let mut screen = without_secrets();
    screen.key(press('s'));
    answer(&mut screen, &[]);
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::EnvironmentChosen(Ok(id("env1"))));

    // Its name is read: the list from before it was made does not hold it.
    assert_eq!(rows(&screen, 80, 24)[11], "  Environment       reading …");
    answer(&mut screen, &[("env1", "drydock test1 web")]);
    assert_eq!(text(&screen), web_page(&STEPS, NEEDS_BAR));
}

#[test]
fn the_data_folder_of_an_app_is_shown_when_its_own_server_holds_a_volume() {
    let rows_with = |held_by: Option<&str>| {
        let home = Home {
            volumes: vec![volume("data1", 40, VolumeKind::Performance, held_by)],
            ..home_with(None, None)
        };
        rows(&opened(home), 80, 24)[8].clone()
    };

    assert_eq!(rows_with(Some("test1")), "  data              /data/web");
    for elsewhere in [None, Some("test2")] {
        assert_eq!(rows_with(elsewhere), APP[8], "{elsewhere:?}");
    }
}

#[test]
fn an_app_whose_key_is_still_in_an_old_note_says_that_its_login_works_after_an_update() {
    let mut home = home_with(None, None);
    home.servers[0].apps[0].old_key = true;

    let drawn = rows(&opened(home), 80, 24);

    assert_eq!(
        drawn[6..9],
        [
            APP[6],
            "                    works after an update: press u on test1's page",
            APP[7],
        ]
    );
}

#[test]
fn an_environment_that_could_not_be_set_says_why_and_leaves_the_app_without_one() {
    let mut screen = without_secrets();
    screen.key(press('s'));
    answer(&mut screen, &[]);
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::EnvironmentChosen(Err(Error::failure("boom"))));

    let drawn = rows(&screen, 80, 24);
    assert_eq!(drawn[2], "  The Environment was not set: boom");
    assert_eq!(drawn[12], "  SECRETS           none");
    // The next try starts without it.
    screen.key(press('s'));
    screen.key(key(KeyCode::Esc));
    assert_eq!(rows(&screen, 80, 24)[2], APP[2]);
}

#[test]
fn long_names_wrap_and_every_row_can_be_scrolled_to() {
    let name = "the secrets of the shop that sells apples pears and plums, all of its stages";
    let mut screen = opened(home_with(Some("env1"), None));
    answer(&mut screen, &[("env1", name)]);
    let words = scrolled_through(&mut screen);
    assert!(
        words.contains(&format!("Choose environments: only \"{name}\"")),
        "{words}"
    );
    assert!(
        words.ends_with("3 Press t here and paste the token."),
        "{words}"
    );
}

#[test]
fn o_opens_the_link_only_where_the_page_shows_it() {
    assert!(matches!(needs_a_token().key(press('o')), Step::OpenLink));
    assert!(is_stay(without_secrets().key(press('o'))));

    let mut screen = needs_a_token();
    screen.on(Msg::LinkOpened(Err(Error::failure("boom"))));
    assert_eq!(rows(&screen, 80, 24)[2], "  The browser did not open: boom");
}

#[test]
fn a_token_is_drawn_as_dots_and_a_whole_one_is_handed_on_at_enter() {
    let token = token_of(1200);
    let mut screen = typed(&token);
    let field = |last: &[&str], bar: &str| {
        let dots = format!("  token             {}_", "•".repeat(49));
        let mut rows = vec![
            "  Paste the token of the 1Password service account that reads web's secrets.",
            "",
            &dots,
            "                    1200 characters",
            "",
        ];
        rows.extend(last);
        part_page(&rows, bar)
    };
    assert_eq!(
        text(&screen),
        field(
            &["  drydock keeps it in 1Password, in vault \"ops\", and gives it to test1."],
            TOKEN_BAR
        )
    );

    let step = screen.key(key(KeyCode::Enter));

    assert_eq!(kept_token(&step), Some(token.clone()));
    assert!(!format!("{step:?}").contains(&token[4..20]));
    assert_eq!(
        text(&screen),
        field(
            &[
                "  Keeping it in 1Password, in vault \"ops\" …",
                "",
                "  1Password may ask once more.",
            ],
            "Ctrl-c quit"
        )
    );
    assert_eq!(
        screen.working(),
        Some("the writing of the token to 1Password")
    );
}

#[test]
fn a_token_that_does_not_look_whole_is_asked_for_again_and_used_at_the_second_enter() {
    let whole = token_of(400);
    let cut = &whole[..300];
    let warning = [
        "  This does not look like a whole token: the end may be missing. Paste it",
        "  again, or press Enter to use it as it is.",
    ];
    let mut screen = typed(cut);

    assert!(is_stay(screen.key(key(KeyCode::Enter))));

    assert_eq!(rows(&screen, 80, 24)[9..11], warning);
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(kept_token(&step), Some(cut.to_owned()));

    // A line break in the middle of a paste is that first Enter: the rest still goes in.
    let mut screen = typed(cut);
    screen.key(key(KeyCode::Enter));
    type_text(&mut screen, &format!(" {}", &whole[300..]));
    assert_eq!(rows(&screen, 80, 24)[9..11], ["", ""]);
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(kept_token(&step), Some(whole));
}

#[test]
fn a_token_that_was_not_kept_stays_in_the_field_with_the_reason() {
    let token = token_of(400);
    let mut screen = typed(&token);
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::TokenKept(Err(Error::failure("boom"))));

    assert_eq!(rows(&screen, 80, 24)[9], "  The token was not kept: boom");
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(kept_token(&step), Some(token));
}

#[test]
fn a_kept_token_leads_to_the_plan_that_loads_the_secrets_and_back_to_the_page() {
    let mut screen = typed(&token_of(400));
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::TokenKept(Ok(())));
    screen.on(Msg::Planned(Ok(Plan {
        title: "Load the secrets of web on test1 from 1Password".to_owned(),
        steps: vec![plan_step(
            Account::Server,
            Verb::Write,
            "secrets: web",
            None,
        )],
    })));

    let head = header(" drydock ─ load secrets ─ plan, 1 step", "web");
    assert_eq!(rows(&screen, 80, 24)[0], head);
    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  Load the secrets of web on test1 from 1Password"
    );
    // Back on the page, the token counts as kept and the server is asked.
    assert!(is_stay(screen.key(key(KeyCode::Esc))));
    assert!(screen.take_app_read().unwrap().login.is_some());
    assert!(text(&screen).ends_with(KEPT_BAR));
}

#[test]
fn a_plan_that_could_not_be_made_says_so_on_the_page_which_reads_again() {
    let mut screen = typed(&token_of(400));
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::TokenKept(Ok(())));

    screen.on(Msg::Planned(Err(Error::failure("test1 is offline"))));

    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  The plan could not be made: test1 is offline"
    );
    assert!(screen.take_app_read().is_some());
}

#[test]
fn an_app_with_a_kept_token_shows_the_names_the_server_has_loaded() {
    let mut screen = opened(home_with(Some("env1"), Some("env1")));
    let file = "  file              /run/drydock/secrets/app-web/secrets.env";
    let after = [
        "",
        "  After a change in 1Password, press r, then restart the app: until then it",
        "  keeps the old values.",
    ];
    let state = |head: &str, environment: &str, names: &str| {
        let mut rows = vec![
            format!("  SECRETS           {head}"),
            format!("  Environment       {environment}"),
            "  token             kept in 1Password".to_owned(),
            format!("  names             {names}"),
            file.to_owned(),
        ];
        rows.extend(after.map(str::to_owned));
        let rows: Vec<&str> = rows.iter().map(String::as_str).collect();
        web_page(&rows, KEPT_BAR)
    };
    assert_eq!(text(&screen), state("reading …", "reading …", "reading …"));

    let asked = screen.take_app_read().unwrap();

    let login = ServerLogin {
        read: asked.read,
        server: test1(),
        host: "test1.example-tailnet.ts.net".to_owned(),
        host_key: None,
    };
    let wanted = AppRead {
        read: 1,
        app: web(),
        login: Some(login),
    };
    assert_eq!(asked, wanted);
    let env1 = Environment {
        id: id("env1"),
        name: "drydock test1 web".to_owned(),
    };
    screen.on(Msg::Environments(1, Ok(vec![env1])));
    let names = ["API_KEY", "DB_URL", "TOKEN"].map(str::to_owned).to_vec();
    screen.on(Msg::SecretNames(1, Ok(names)));
    assert_eq!(
        text(&screen),
        state("3 loaded", "drydock test1 web", "API_KEY, DB_URL, TOKEN")
    );
}

#[test]
fn a_server_that_loaded_none_or_does_not_answer_is_said() {
    let none = loaded(&[]);
    assert_eq!(
        text(&none),
        web_page(
            &[
                "  SECRETS           none loaded",
                "  Environment       drydock test1 web",
                "  token             kept in 1Password",
                "",
                "  test1 has loaded no secrets for web: the Environment held none, or the last",
                "  read failed. Press r: test1 reads it again, and says why when it cannot.",
            ],
            KEPT_BAR
        )
    );

    let mut offline = opened(home_with(Some("env1"), Some("env1")));
    let read = answer(&mut offline, &[]);
    offline.on(Msg::SecretNames(read, Err(Error::failure("no route"))));
    // With no tailnet known there is nothing to ask.
    let unknown = opened(Home {
        tailnet: None,
        ..home_with(Some("env1"), Some("env1"))
    });
    for screen in [&offline, &unknown] {
        let drawn = rows(screen, 80, 24);
        assert_eq!(drawn[10], "  SECRETS           could not be reached");
        assert_eq!(drawn[13], "  names             could not be reached");
    }
    assert_eq!(
        rows(&offline, 80, 24)[11],
        "  Environment       env1, which is not among those 1Password lists for you"
    );
}

#[test]
fn an_app_whose_token_1password_still_keeps_is_offered_its_secrets_again() {
    let mut screen = opened(home_with(None, Some("env1")));
    answer(&mut screen, &[("env1", "drydock test1 web")]);

    assert_eq!(
        text(&screen),
        web_page(
            &[
                "  SECRETS           none on this server yet",
                "  Environment       drydock test1 web",
                "  token             kept in 1Password",
                "",
                "  1Password still keeps what web had here before. Press r, and test1 loads its",
                "  secrets again.",
            ],
            "Esc back   a addresses   r load again   e Environment   x remove app   q quit"
        )
    );
    assert!(matches!(
        screen.key(press('r')),
        Step::PlanServer(Action::Secrets { .. })
    ));
}

#[test]
fn r_plans_the_load_t_takes_a_new_token_and_x_plans_the_removal() {
    let page = || loaded(&["API_KEY"]);

    let step = page().key(press('r'));
    let secrets = Action::Secrets {
        server: test1(),
        app: web(),
    };
    assert!(
        matches!(&step, Step::PlanServer(action) if *action == secrets),
        "{step:?}"
    );

    let step = page().key(press('x'));
    let remove = Action::RemoveApp {
        server: test1(),
        app: web(),
        purge: false,
    };
    assert!(
        matches!(&step, Step::PlanServer(action) if *action == remove),
        "{step:?}"
    );

    let mut screen = page();
    screen.key(press('t'));
    type_text(&mut screen, &token_of(400));
    assert!(kept_token(&screen.key(key(KeyCode::Enter))).is_some());
}

#[test]
fn e_marks_the_environment_the_app_has_and_another_one_needs_its_own_token() {
    let mut screen = loaded(&["API_KEY"]);
    let both = [("env1", "drydock test1 web"), ("e2", "shop")];
    screen.key(press('e'));
    answer(&mut screen, &both);
    assert_eq!(rows(&screen, 80, 24)[4], "> drydock test1 web");
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::EnvironmentChosen(Ok(id("e2"))));

    answer(&mut screen, &both);
    let drawn = rows(&screen, 80, 24);
    assert_eq!(drawn[10], "  SECRETS           needs a token");
    assert_eq!(drawn[11], "  Environment       shop");
}

#[test]
fn only_the_answers_to_the_last_read_fill_the_page() {
    let mut screen = opened(home_with(Some("env1"), Some("env1")));
    screen.key(press('e'));
    screen.key(key(KeyCode::Esc));

    screen.on(Msg::SecretNames(1, Ok(vec!["OLD".to_owned()])));
    assert_eq!(rows(&screen, 80, 24)[10], "  SECRETS           reading …");

    let read = screen.take_app_read().unwrap().read;
    screen.on(Msg::SecretNames(read, Ok(vec!["NEW".to_owned()])));
    assert_eq!(rows(&screen, 80, 24)[13], "  names             NEW");
}

#[test]
fn a_removed_app_closes_its_page() {
    let mut screen = loaded(&["API_KEY"]);

    screen.on(Msg::Reloaded(Home {
        servers: vec![server("test1", Vec::new())],
        ..home_with(None, None)
    }));

    assert!(rows(&screen, 80, 24)[0].contains("[Cloud]"));
}
