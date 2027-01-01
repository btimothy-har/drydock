//! The addresses on an app's page: `a` opens the two switches as the app has them, and Enter plans
//! the change. `n` adds a service and `x` removes one, in the same change.

use crossterm::event::KeyCode;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::engine::{Action, At, ServiceAt};
use drydock::screen::{AppRow, Cloudflare, Home, Msg, Screen, ServiceRow, Step};
use drydock_core::error::Error;
use drydock_core::types::{AppName, Hostname, Port, ServerName, Zone};

use super::home::{server, shown};
use super::new_server::plan_step;
use super::*;

type Host = Option<&'static str>;

const PRIVATE: &str = "web.example-tailnet.ts.net";

fn home_at(private: bool, public: Host) -> Home {
    let web = AppRow {
        name: "web".to_owned(),
        address: String::new(),
        private: private.then(|| PRIVATE.to_owned()),
        public: public.map(str::to_owned),
        port: Port::try_from(18080).unwrap(),
        environment: None,
        services: Vec::new(),
        token_for: None,
        old_key: false,
    };
    Home {
        servers: vec![server("test1", vec![web])],
        tailnet: Some(Hostname::try_from("example-tailnet.ts.net".to_owned()).unwrap()),
        ..Home::default()
    }
}

/// The switches of web, which has these addresses, before Cloudflare said anything.
fn asking(private: bool, public: Host) -> Screen {
    let mut screen = shown(home_at(private, public));
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Enter));
    let step = screen.key(press('a'));
    assert!(
        matches!(step, Step::ReadCloudflare { fresh: false }),
        "{step:?}"
    );
    screen
}

fn hears(screen: &mut Screen, answer: Cloudflare) {
    screen.on(Msg::CloudflareRead {
        fresh: false,
        answer,
    });
}

fn switches(private: bool, public: Host) -> Screen {
    let mut screen = asking(private, public);
    let zone = |name: &str| Zone::try_from(name.to_owned()).unwrap();
    let domains = ["example.test", "other.test"].map(zone).to_vec();
    hears(&mut screen, Cloudflare::Domains(domains));
    screen
}

// The rows of the two switches.
fn drawn(screen: &Screen) -> [String; 2] {
    let rows = rows(screen, 80, 24);
    [rows[5].clone(), rows[6].clone()]
}

fn switch(private: bool, public: Host) -> Action {
    Action::SwitchApp {
        server: ServerName::try_from("test1".to_owned()).unwrap(),
        app: AppName::try_from("web".to_owned()).unwrap(),
        own: Some(At {
            private,
            public: public.map(|host| Hostname::try_from(host.to_owned()).unwrap()),
        }),
        services: Default::default(),
    }
}

#[test]
fn a_opens_the_addresses_as_the_app_has_them_and_esc_goes_back() {
    let mut screen = switches(true, Some("web.other.test"));

    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ cloud app                                                test1 · web",
                &rule(),
                "  The addresses of web on test1:",
                "",
                "  web           port 18080",
                "> Private       [x]  web.example-tailnet.ts.net",
                "  Public        [x]  web.other.test   ‹ 2 of 2 ›",
                "",
                "  In the compose file: 127.0.0.1:18080:<port in the container>",
                "  Private is for the devices your tailnet's policy lets in. Public is for",
                "  anyone on the Internet: drydock puts no login in front of it.",
                "",
                "  web keeps running, with its data, login key and secrets.",
            ],
            "Tab next  Space on/off  n new  Enter review  Esc back"
        )
    );
    assert!(is_stay(screen.key(key(KeyCode::Esc))));
    assert_eq!(
        rows(&screen, 80, 24)[3],
        format!("  private address   {PRIVATE}")
    );
}

#[test]
fn each_change_is_planned_at_enter_and_run_at_the_yes() {
    let (tab, space, right) = (key(KeyCode::Tab), press(' '), key(KeyCode::Right));
    let here = Some("web.example.test");
    let there = Some("web.other.test");
    let table = [
        (
            "private to public",
            (true, None),
            vec![space, tab, space],
            (false, here),
        ),
        (
            "private to both",
            (true, None),
            vec![tab, space],
            (true, here),
        ),
        (
            "public to private",
            (false, here),
            vec![space, tab, space],
            (true, None),
        ),
        ("both to public", (true, here), vec![space], (false, here)),
        (
            "another domain",
            (false, here),
            vec![tab, right],
            (false, there),
        ),
        (
            "as it is, to end a cut change",
            (true, here),
            vec![],
            (true, here),
        ),
    ];
    for (case, (private, public), keys, to) in table {
        let mut screen = switches(private, public);
        for code in keys {
            screen.key(code);
        }

        let step = screen.key(key(KeyCode::Enter));

        let wanted = switch(to.0, to.1);
        assert!(
            matches!(&step, Step::PlanServer(a) if *a == wanted),
            "{case}: {step:?}"
        );
        screen.on(Msg::Planned(Ok(a_plan())));
        let head = header(" drydock ─ app addresses ─ plan, 1 step", "web");
        assert_eq!(rows(&screen, 80, 24)[0], head, "{case}");
        let step = screen.key(press('y'));
        assert!(
            matches!(&step, Step::Run(a, _) if *a == wanted),
            "{case}: {step:?}"
        );
    }
}

fn a_plan() -> Plan {
    let record = plan_step(Account::OnePassword, Verb::Record, "app: web", None);
    Plan {
        title: "Change the addresses".to_owned(),
        steps: vec![record],
    }
}

#[test]
fn enter_with_both_off_says_that_the_app_needs_an_address() {
    let mut screen = switches(true, None);
    screen.key(press(' '));

    assert!(is_stay(screen.key(key(KeyCode::Enter))));

    assert_eq!(
        rows(&screen, 80, 24)[10..12],
        [
            "  web needs an address: turn Private or Public on. To take web off test1, go",
            "  back and press x.",
        ]
    );
    screen.key(press(' '));
    assert!(!text(&screen).contains("needs an address"));
}

// The host the app has is a choice whatever Cloudflare says, so that it can be turned off.
#[test]
fn the_domain_the_app_has_stays_a_choice_whatever_cloudflare_says() {
    let other = Zone::try_from("other.test".to_owned()).unwrap();
    let table = [
        ("nothing yet", None, ""),
        ("no credential", Some(Cloudflare::NotSet), ""),
        ("refused", Some(Cloudflare::Refused("no".to_owned())), ""),
        (
            "other domains",
            Some(Cloudflare::Domains(vec![other])),
            "   ‹ 1 of 2 ›",
        ),
    ];
    for (case, answer, tail) in table {
        let mut screen = asking(false, Some("web.example.test"));
        if let Some(answer) = answer {
            hears(&mut screen, answer);
        }
        let on = format!("  Public        [x]  web.example.test{tail}");
        assert_eq!(drawn(&screen)[1], on, "{case}");
        for code in [press(' '), key(KeyCode::Tab), press(' ')] {
            screen.key(code);
        }
        assert_eq!(
            drawn(&screen),
            [
                "  Private       [x]  web.example-tailnet.ts.net",
                "> Public        [ ]  off"
            ],
            "{case}"
        );
    }
}

// A page with a service typed in, one marked to go and the mark on the new one, and the change
// that Enter asked the plan of.
fn a_change_asked_for() -> (Screen, Asked) {
    let mut screen = page_of(with_services(&TWO));
    tabs(&mut screen, 2);
    screen.key(press('x'));
    screen.key(press('n'));
    types(&mut screen, "ui");
    screen.key(key(KeyCode::Enter));
    let step = screen.key(key(KeyCode::Enter));
    (screen, asked(&step))
}

#[test]
fn a_refused_plan_goes_back_to_the_form_as_it_was_and_says_why_there() {
    let (mut screen, wanted) = a_change_asked_for();
    let why = "apps shop and web both use port 18081";

    screen.on(Msg::Planned(Err(Error::failure(why))));

    let said = format!("  The plan could not be made: {why}");
    assert!(rows(&screen, 80, 24).contains(&said), "{}", text(&screen));
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(asked(&step), wanted);
}

// A failed login to the server is told with the last lines ssh printed.
#[test]
fn a_long_reason_for_no_plan_is_read_to_its_end_in_the_form() {
    let (mut screen, wanted) = a_change_asked_for();
    let lines: Vec<String> = (1..=14)
        .map(|n| format!("line {n} of what ssh printed, which is long enough to take a row"))
        .collect();
    screen.on(Msg::Planned(Err(Error::failure(lines.join("\n")))));
    let first = text(&screen);
    assert!(first.contains("> Private       [x]  web-ui."), "{first}");
    assert!(
        first.contains("line 1 of") && !first.contains("line 14 of"),
        "{first}"
    );
    assert!(first.contains("more below   PgUp/PgDn scroll"), "{first}");

    screen.key(key(KeyCode::PageDown));

    let end = text(&screen);
    assert!(end.contains("line 14 of"), "{end}");
    screen.key(key(KeyCode::PageUp));
    assert_eq!(text(&screen), first);
    screen.key(key(KeyCode::PageDown));
    screen.key(key(KeyCode::Tab));
    let moved = text(&screen);
    assert!(
        moved.contains("  The addresses of web on test1:"),
        "{moved}"
    );
    assert!(
        moved.contains("> Public ") && !moved.contains("line 1 of"),
        "{moved}"
    );
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(asked(&step), wanted);
}

#[test]
fn esc_on_the_plan_goes_back_to_the_form_as_it_was() {
    let (mut screen, wanted) = a_change_asked_for();
    screen.on(Msg::Planned(Ok(a_plan())));

    assert!(is_stay(screen.key(key(KeyCode::Esc))));

    assert!(text(&screen).contains("> Private       [x]  web-ui."));
    let step = screen.key(key(KeyCode::Enter));
    assert_eq!(asked(&step), wanted);
}

#[test]
fn after_a_run_has_started_the_page_shows_the_record_again() {
    let (mut screen, _) = a_change_asked_for();
    screen.on(Msg::Planned(Ok(a_plan())));
    assert!(matches!(screen.key(press('y')), Step::Run(..)));
    screen.on(Msg::Progress(Event::Finished {
        ending: Ending::Done,
    }));
    screen.on(Msg::Ran(Ok(with_services(&TWO))));

    screen.key(press('q'));

    assert!(text(&screen).contains("  service           airflow, port 18093"));
    screen.key(press('a'));
    let shown = text(&screen);
    assert!(
        !shown.contains("web-ui") && !shown.contains("to be removed"),
        "{shown}"
    );
}

// Public went on, and 1Password could not be read after: the page still has the old addresses.
#[test]
fn addresses_that_could_not_be_read_again_after_a_change_are_said_to_be_old() {
    let mut screen = switches(true, None);
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::Planned(Ok(a_plan())));
    screen.key(press('y'));
    screen.on(Msg::Progress(Event::StepStarted { step: 0 }));
    screen.on(Msg::Progress(Event::Finished {
        ending: Ending::Failed,
    }));

    screen.on(Msg::Ran(Err(Error::failure("no answer"))));
    screen.key(press('q'));

    let shown = rows(&screen, 80, 24);
    assert_eq!(
        shown[2],
        "  The addresses shown are from before the change, and may not be all there are"
    );
}

// Web with its own private address and these services, each at its port, by the domain it is public
// at; one without is private.
fn with_services(services: &[(&str, u32, Host)]) -> Home {
    let mut home = home_at(true, None);
    let service = |(name, port, domain): &(&str, u32, Host)| {
        let private = domain
            .is_none()
            .then(|| format!("web-{name}.example-tailnet.ts.net"));
        let public = domain.map(|domain| format!("web-{name}.{domain}"));
        let word = if domain.is_some() {
            "public   "
        } else {
            "private  "
        };
        ServiceRow {
            name: (*name).to_owned().try_into().unwrap(),
            address: format!("{word}{}", public.as_ref().or(private.as_ref()).unwrap()),
            private,
            public,
            port: Port::try_from(*port).unwrap(),
        }
    };
    home.servers[0].apps[0].services = services.iter().map(service).collect();
    home
}

// The address page of `home`, with two domains to choose from.
fn page_of(home: Home) -> Screen {
    let mut screen = shown(home);
    for code in [key(KeyCode::Down), key(KeyCode::Enter), press('a')] {
        screen.key(code);
    }
    let zone = |name: &str| Zone::try_from(name.to_owned()).unwrap();
    let domains = ["example.test", "other.test"].map(zone).to_vec();
    hears(&mut screen, Cloudflare::Domains(domains));
    screen
}

fn types(screen: &mut Screen, text: &str) {
    for c in text.chars() {
        screen.key(press(c));
    }
}

fn tabs(screen: &mut Screen, count: usize) {
    for _ in 0..count {
        screen.key(key(KeyCode::Tab));
    }
}

// What Enter asks the plan of: whether the app's own address is in it, and each service, with its
// port and its addresses or nothing when it goes.
type Asked = (bool, Vec<(String, Option<(u32, bool, Host)>)>);

fn asked(step: &Step) -> Asked {
    let Step::PlanServer(Action::SwitchApp { own, services, .. }) = step else {
        panic!("{step:?}");
    };
    let service = |it: &ServiceAt| {
        let host = it
            .at
            .public
            .as_ref()
            .map(|host| &*host.as_str().to_owned().leak());
        (it.port.unwrap().into(), it.at.private, host)
    };
    let services = services
        .iter()
        .map(|(name, to)| (name.to_string(), to.as_ref().map(service)));
    (own.is_some(), services.collect())
}

const TWO: [(&str, u32, Host); 2] = [
    ("airflow", 18093, None),
    ("docs", 18080, Some("other.test")),
];

#[test]
fn the_page_lists_each_service_and_its_hint_follows_the_mark() {
    let mut screen = page_of(with_services(&TWO));
    tabs(&mut screen, 5);

    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ cloud app                                                test1 · web",
                &rule(),
                "  The addresses of web on test1:",
                "",
                "  web           port 18080",
                "  Private       [x]  web.example-tailnet.ts.net",
                "  Public        [ ]  off",
                "",
                "  airflow       port 18093",
                "  Private       [x]  web-airflow.example-tailnet.ts.net",
                "  Public        [ ]  off",
                "",
                "  docs          port 18080",
                "  Private       [ ]  off",
                "> Public        [x]  web-docs.other.test   ‹ 2 of 2 ›",
                "",
                "  In the compose file: 127.0.0.1:18080:<port in the container>",
                "  Private is for the devices your tailnet's policy lets in. Public is for",
                "  anyone on the Internet: drydock puts no login in front of it.",
                "",
                "  web keeps running, with its data, login key and secrets.",
            ],
            "Tab next  Space on/off  ←/→ domain  n new  x remove  Enter review  Esc back"
        )
    );
    tabs(&mut screen, 3);
    assert!(text(&screen).contains("In the compose file: 127.0.0.1:18093:"));
}

#[test]
fn a_service_added_one_removed_and_one_changed_are_one_plan() {
    let mut screen = page_of(with_services(&TWO));
    // Airflow goes, docs moves to the other domain, and ui is new, at a typed port.
    tabs(&mut screen, 2);
    screen.key(press('x'));
    tabs(&mut screen, 3);
    screen.key(key(KeyCode::Left));
    screen.key(press('n'));
    types(&mut screen, "ui");
    tabs(&mut screen, 1);
    for _ in 0..5 {
        screen.key(key(KeyCode::Backspace));
    }
    types(&mut screen, "18080");
    tabs(&mut screen, 2);
    screen.key(press(' '));
    assert_eq!(
        rows(&screen, 80, 24)[2..11],
        [
            "  A service of web on test1:",
            "",
            "  Service name  ui",
            "  Port          18080",
            "  Private       [x]  web-ui.example-tailnet.ts.net",
            "  Public        [x]  web-ui.example.test   ‹ 1 of 2 ›",
            "",
            "  Each service has its own address. Services of one app may have the same",
            "  port.",
        ]
    );
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert!(text(&screen).contains("  airflow       port 18093   to be removed"));

    let step = screen.key(key(KeyCode::Enter));

    let wanted = vec![
        ("airflow".to_owned(), None),
        (
            "docs".to_owned(),
            Some((18080, false, Some("web-docs.example.test"))),
        ),
        (
            "ui".to_owned(),
            Some((18080, true, Some("web-ui.example.test"))),
        ),
    ];
    assert_eq!(asked(&step), (false, wanted));
}

// What is unmarked or dropped again leaves nothing to change: Enter then asks for all as it is.
#[test]
fn x_takes_back_a_removal_and_a_service_that_was_only_added_here() {
    let mut screen = page_of(with_services(&TWO));
    screen.key(press('n'));
    types(&mut screen, "ui");
    screen.key(key(KeyCode::Enter));
    screen.key(press('x'));
    assert!(!text(&screen).contains("web-ui"));
    screen.key(press('x'));
    assert!(text(&screen).contains("to be removed"));
    screen.key(press('x'));

    let step = screen.key(key(KeyCode::Enter));

    let wanted = vec![
        ("airflow".to_owned(), Some((18093, true, None))),
        (
            "docs".to_owned(),
            Some((18080, false, Some("web-docs.other.test"))),
        ),
    ];
    assert_eq!(asked(&step), (true, wanted));
}

#[test]
fn a_service_that_cannot_be_says_why() {
    let no_address = "ui needs an address: turn Private or Public on.";
    let table: [(&str, &str, usize, &str); 4] = [
        (
            "a bad name",
            "Ui",
            0,
            "Service name: lowercase letters, digits, dashes",
        ),
        (
            "a name there is",
            "docs",
            0,
            "web has a service docs already.",
        ),
        (
            "too long a name",
            "abcdefghijklmnopqrstuvwxyzab",
            0,
            "the name web-abcdefghijklmnopqrstuvwxyzab has 32",
        ),
        ("no address", "ui", 2, no_address),
    ];
    for (case, name, tab, why) in table {
        let mut screen = page_of(with_services(&TWO));
        screen.key(press('n'));
        types(&mut screen, name);
        tabs(&mut screen, tab);
        if tab > 0 {
            screen.key(press(' '));
        }

        assert!(is_stay(screen.key(key(KeyCode::Enter))));

        assert!(text(&screen).contains(why), "{case}: {}", text(&screen));
    }
    let mut screen = page_of(with_services(&TWO));
    screen.key(press('x'));
    assert!(text(&screen).contains("x removes a service. To take web off test1, go back"));
    tabs(&mut screen, 2);
    screen.key(press(' '));
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert!(
        text(&screen).contains("airflow needs an address: turn Private or Public on, or press x")
    );
}

// Each form offers a port no address of the server has: here the one it would offer first is that
// of a service.
#[test]
fn both_forms_offer_a_port_that_no_service_has() {
    let offered = |screen: &Screen| -> u32 {
        let shown = rows(screen, 80, 24);
        let row = shown.iter().find(|row| row.contains("Port   ")).unwrap();
        row.split_whitespace().last().unwrap().parse().unwrap()
    };
    let of_an_app = |home: Home| {
        let mut screen = shown(home);
        screen.key(press('a'));
        offered(&screen)
    };
    let of_a_service = |home: Home| {
        let mut screen = page_of(home);
        screen.key(press('n'));
        offered(&screen)
    };
    let first = of_an_app(with_services(&[]));
    assert_eq!(of_a_service(with_services(&[])), first);

    let taken = || with_services(&[("air", first, None)]);
    assert_ne!(of_an_app(taken()), first);
    assert_eq!(of_a_service(taken()), of_an_app(taken()));
}

#[test]
fn a_list_longer_than_the_screen_moves_with_the_mark_and_keeps_the_keys() {
    let names = ["s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8"];
    let services: Vec<(&str, u32, Host)> = (names.iter().zip(18081..))
        .map(|(name, port)| (*name, port, None))
        .collect();
    let mut screen = page_of(with_services(&services));
    for (i, name) in ["web"].iter().chain(&names).enumerate() {
        for switch in ["Private", "Public"] {
            let shown = rows(&screen, 80, 24);
            let marked = shown.iter().position(|row| row.starts_with("> ")).unwrap();
            let head = marked - if switch == "Private" { 1 } else { 2 };
            assert!(shown[marked].starts_with(&format!("> {switch}")), "{name}");
            let port = 18080 + i;
            assert_eq!(shown[head], format!("  {name:<13} port {port}"), "{name}");
            let hint = format!("  In the compose file: 127.0.0.1:{port}:<port in the container>");
            assert!(shown.contains(&hint), "{name}");
            assert!(
                shown[23].contains("Enter review  Esc back"),
                "{name}: {}",
                shown[23]
            );
            screen.key(key(KeyCode::Tab));
        }
    }
}

#[test]
fn the_cloud_tab_and_the_apps_page_show_each_service() {
    let mut screen = shown(with_services(&TWO));
    let listed: Vec<String> = (rows(&screen, 80, 24).into_iter())
        .filter(|row| row.contains("airflow") || row.contains("docs"))
        .collect();
    assert_eq!(
        listed,
        [
            "      ├ airflow     private  web-airflow.example-tailnet… 18093",
            "      └ docs        public   web-docs.other.test          18080",
        ]
    );
    // The mark passes them by: under the app comes what follows it.
    screen.key(key(KeyCode::Down));
    let marked = |screen: &Screen| {
        let shown = rows(screen, 80, 24);
        shown.into_iter().find(|row| row.starts_with("> ")).unwrap()
    };
    assert!(marked(&screen).contains("└ web"), "{}", marked(&screen));
    screen.key(key(KeyCode::Down));
    assert!(!marked(&screen).contains("airflow"));
    screen.key(key(KeyCode::Up));

    screen.key(key(KeyCode::Enter));
    let shown = rows(&screen, 80, 24);
    let port = shown
        .iter()
        .position(|row| row.starts_with("  port"))
        .unwrap();
    assert_eq!(
        shown[port + 1..port + 5],
        [
            "  service           airflow, port 18093",
            "                    web-airflow.example-tailnet.ts.net",
            "  service           docs, port 18080",
            "                    web-docs.other.test",
        ]
    );
}
