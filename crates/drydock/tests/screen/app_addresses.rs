//! The addresses on an app's page: `a` opens the two switches as the app has them, and Enter plans
//! the change.

use crossterm::event::KeyCode;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::engine::{Action, At};
use drydock::screen::{AppRow, Cloudflare, Home, Msg, Screen, Step};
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
    [rows[4].clone(), rows[5].clone()]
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
                "> Private       [x]  web.example-tailnet.ts.net",
                "  Public        [x]  web.other.test   ‹ 2 of 2 ›",
                "",
                "  Private is for the devices your tailnet's policy lets in. Public is for",
                "  anyone on the Internet: drydock puts no login in front of it.",
                "",
                "  web keeps running, with its port, data, login key and secrets.",
            ],
            "Tab next   Space on/off   Enter review   Esc back"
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
        rows(&screen, 80, 24)[12..14],
        [
            "  web needs an address: turn Private or Public on. To take web off test1, go",
            "  back and press x.",
        ]
    );
    screen.key(press(' '));
    assert_eq!(rows(&screen, 80, 24)[12], "");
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

#[test]
fn a_plan_that_could_not_be_made_says_why_on_the_page() {
    let mut screen = switches(true, None);
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::Planned(Err(Error::failure("test1 is offline"))));

    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  The plan could not be made: test1 is offline"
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
