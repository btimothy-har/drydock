//! The destroy screen: `D` on a marked server of Home, the plan, the server's name typed as the
//! yes, then the run and what comes after it.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::screen::{AppRow, Home, Msg, Screen, Selected, ServerRow, Step};
use drydock_core::error::Error;
use drydock_core::types::Port;
use drydock_core::types::ServerName;

use super::new_server::plan_step;
use super::*;

// A page that has not been asked for `D` yet.
type Make = fn() -> Screen;

const TITLE: &str = "Remove server orchard (sgp, vc2-1c-2gb)";
const PROMPT: &str = "Type the name, then Enter:";
const REFUSED: &str = "That is not the name; type it again:";
const CANCEL: &str = "Esc cancel";

fn server(name: &str, apps: &[&str]) -> ServerRow {
    ServerRow {
        name: name.to_owned(),
        address: "sgp 2 GB".to_owned(),
        apps: apps
            .iter()
            .map(|app| AppRow {
                name: (*app).to_owned(),
                address: "private".to_owned(),
                port: Port::try_from(18080).unwrap(),
                private: None,
                public: None,
                environment: None,
                services: Vec::new(),
                token_for: None,
                old_key: false,
            })
            .collect(),
        ..ServerRow::default()
    }
}

fn home_of(servers: Vec<ServerRow>) -> Home {
    Home {
        vault: VAULT.to_owned(),
        servers,
        note: None,
        defaults: None,
        ..Home::default()
    }
}

// Orchard (with an app) and harbor: the mark starts on orchard.
fn home() -> Home {
    home_of(vec![server("orchard", &["tally"]), server("harbor", &[])])
}

fn unlocked(home: Home) -> Screen {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(home))));
    screen
}

fn destroy(name: &str) -> Action {
    Action::Destroy {
        name: ServerName::try_from(name.to_owned()).unwrap(),
        purge: false,
    }
}

fn plan_of(steps: usize) -> Plan {
    let mut plan = Plan {
        title: TITLE.to_owned(),
        steps: vec![plan_step(
            Account::Vultr,
            Verb::Remove,
            "server orchard (add 0, change 0, destroy 2)",
            None,
        )],
    };
    for i in 1..steps {
        plan.steps.push(plan_step(
            Account::OnePassword,
            Verb::Remove,
            &format!("login key pair of app{i}"),
            None,
        ));
    }
    plan
}

// `D` on orchard, and the engine's plan heard.
fn planned(home: Home, plan: Plan) -> Screen {
    let mut screen = unlocked(home);
    assert!(matches!(screen.key(press('D')), Step::PlanServer(_)));
    screen.on(Msg::Planned(Ok(plan)));
    screen
}

fn asked() -> Screen {
    planned(home(), plan_of(2))
}

fn bar_of(screen: &Screen) -> String {
    let last = rows(screen, 80, 24).pop().unwrap();
    last.trim().to_owned()
}

fn prompt(typed: &str) -> String {
    format!("{PROMPT} {typed}_   {CANCEL}")
}

fn planning_page() -> String {
    let rule = rule();
    page(
        &[
            &header(" drydock ─ destroy server ─ plan", "orchard"),
            &rule,
            "  Reading 1Password and the accounts, read-only …",
            "",
            "  Planning changes nothing of your servers or accounts.",
        ],
        "Ctrl-c quit",
    )
}

#[test]
fn d_on_a_marked_server_asks_for_its_destroy_plan_and_shows_the_planning_page() {
    let mut screen = unlocked(home());

    let step = screen.key(press('D'));

    let Step::PlanServer(asked) = step else {
        panic!("{step:?}")
    };
    assert_eq!(asked, destroy("orchard"));
    assert_eq!(text(&screen), planning_page());
}

#[test]
fn a_capital_d_opens_the_plan_as_a_terminal_sends_it_with_or_without_shift() {
    for modifiers in [KeyModifiers::SHIFT, KeyModifiers::NONE] {
        let mut screen = unlocked(home());

        let step = screen.key(KeyEvent::new(KeyCode::Char('D'), modifiers));

        assert!(
            matches!(step, Step::PlanServer(_)),
            "{modifiers:?}: {step:?}"
        );
    }
}

#[test]
fn a_lowercase_d_and_an_x_do_nothing_on_a_marked_server() {
    for letter in ['d', 'x'] {
        let mut screen = unlocked(home());
        let before = text(&screen);

        let step = screen.key(press(letter));

        assert!(is_stay(step), "{letter}");
        assert_eq!(text(&screen), before, "{letter}");
    }
}

#[test]
fn d_where_no_server_is_marked_does_nothing() {
    let rows: [(&str, Make); 3] = [
        ("an app row", || {
            let mut screen = unlocked(home());
            screen.key(key(KeyCode::Down));
            screen
        }),
        ("no rows", || unlocked(home_of(Vec::new()))),
        ("the unlock page", unlock),
    ];
    for (name, make) in rows {
        let mut screen = make();
        let before = text(&screen);

        let step = screen.key(press('D'));

        assert!(is_stay(step), "{name}");
        assert_eq!(text(&screen), before, "{name}");
    }
}

#[test]
fn the_plan_is_shown_with_the_prompt_for_the_name_in_the_bar() {
    let screen = asked();

    let rule = rule();
    let header = header(" drydock ─ destroy server ─ plan, 2 steps", "orchard");
    assert_eq!(
        text(&screen),
        page(
            &[
                &header,
                &rule,
                "  Remove server orchard (sgp, vc2-1c-2gb)",
                "",
                "  1.  Vultr      remove   server orchard (add 0, change 0, destroy 2)",
                "  2.  1Password  remove   login key pair of app1",
                "",
                "  Writes to 1Password: 0",
                "  Deletes from 1Password: 1",
            ],
            &prompt(""),
        )
    );
}

#[test]
fn only_letters_digits_and_dashes_are_part_of_the_name_up_to_the_longest_a_name_can_be() {
    let mut screen = planned(home_of(vec![server("yjnk-1", &[])]), plan_of(2));

    for c in "yjnk".chars() {
        assert!(is_stay(screen.key(press(c))), "{c}");
    }
    for c in ['_', '.', ' ', 'é'] {
        screen.key(press(c));
    }
    assert_eq!(bar_of(&screen), prompt("yjnk"), "no other character");
    for c in "-1D".chars() {
        screen.key(press(c));
    }
    assert_eq!(
        bar_of(&screen),
        prompt("yjnk-1D"),
        "what was typed is shown"
    );
    screen.key(key(KeyCode::Backspace));
    screen.key(key(KeyCode::Backspace));
    assert_eq!(bar_of(&screen), prompt("yjnk-"));
    type_text(&mut screen, &"a".repeat(40));
    assert_eq!(bar_of(&screen), prompt(&format!("yjnk-{}", "a".repeat(27))));
    assert!(text(&screen).contains("1.  Vultr"), "still the plan page");
}

#[test]
fn the_longest_name_followed_by_one_more_letter_is_not_the_name() {
    let name = "a".repeat(31);
    let mut screen = planned(home_of(vec![server(&name, &[])]), plan_of(2));

    type_text(&mut screen, &format!("{name}x"));
    assert!(is_stay(screen.key(key(KeyCode::Enter))));

    assert_eq!(bar_of(&screen), format!("{REFUSED} _   {CANCEL}"));
}

#[test]
fn a_question_mark_lists_the_keys_of_the_name_page_and_the_key_that_closes_it_types_nothing() {
    let mut screen = asked();
    for c in "or".chars() {
        screen.key(press(c));
    }
    let before = text(&screen);

    assert!(is_stay(screen.key(press('?'))));

    let help = rows(&screen, 80, 24);
    let keys: Vec<&str> = help.iter().map(|row| row.trim()).collect();
    assert!(
        keys.iter()
            .any(|row| row.starts_with("Enter ") && row.contains("the server's name")),
        "{help:?}"
    );
    assert!(
        keys.iter()
            .any(|row| row.starts_with("Up/Down ") && !row.contains("j/k")),
        "{help:?}"
    );
    assert!(!keys.iter().any(|row| row.starts_with("y ")), "{help:?}");
    assert!(is_stay(screen.key(press('x'))));
    assert_eq!(text(&screen), before);
}

#[test]
fn enter_with_the_name_runs_the_plan_shown() {
    let mut screen = asked();
    type_text(&mut screen, "orchard");

    let step = screen.key(key(KeyCode::Enter));

    let Step::Run(action, plan) = step else {
        panic!("{step:?}")
    };
    assert_eq!((action, plan), (destroy("orchard"), plan_of(2)));
    assert!(
        text(&screen).starts_with(&header(" drydock ─ destroy server ─ running", "orchard")),
        "{}",
        text(&screen)
    );
}
#[test]
fn the_run_of_a_destroy_shows_the_prepare_row_before_its_first_step() {
    let mut screen = asked();
    type_text(&mut screen, "orchard");

    screen.key(key(KeyCode::Enter));

    let shown = text(&screen);
    assert!(shown.lines().any(|row| row.contains("prepare")), "{shown}");
}

#[test]
fn a_second_plan_message_changes_nothing_of_the_page_that_shows_one() {
    let mut screen = asked();
    type_text(&mut screen, "orc");
    let before = text(&screen);

    screen.on(Msg::Planned(Ok(plan_of(5))));

    assert_eq!(text(&screen), before);
}

#[test]
fn enter_with_another_text_runs_nothing_and_asks_again_until_the_next_key() {
    let rows = ["", "orchar", "Orchard", "harbor", "orchards", "orchard-2"];
    for typed in rows {
        let mut screen = asked();
        type_text(&mut screen, typed);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{typed:?}");
        assert_eq!(
            bar_of(&screen),
            format!("{REFUSED} _   {CANCEL}"),
            "{typed:?}"
        );
        screen.key(press('o'));
        assert_eq!(bar_of(&screen), prompt("o"), "{typed:?}");
    }
}

#[test]
fn a_plan_longer_than_the_page_runs_only_once_its_last_row_was_on_screen() {
    let mut screen = planned(home(), plan_of(30));
    type_text(&mut screen, "orchard");

    let early = screen.key(key(KeyCode::Enter));

    assert!(is_stay(early));
    assert!(text(&screen).contains("look through to the last row first"));
    screen.key(key(KeyCode::Up));
    let hint = text(&screen);
    assert!(hint.contains("Up/Down, PgUp/PgDn scroll"), "{hint}");
    assert!(!hint.contains("j/k"), "j and k type here: {hint}");
    screen.key(key(KeyCode::PageDown));
    assert_eq!(bar_of(&screen), prompt("orchard"));
    screen.key(key(KeyCode::PageDown));
    screen.key(key(KeyCode::PageDown));
    let late = screen.key(key(KeyCode::Enter));
    assert!(matches!(late, Step::Run(..)), "{late:?}");
}

#[test]
fn esc_goes_back_to_home_with_the_mark_where_it_was() {
    let mut screen = unlocked(home());
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(press('D'));
    screen.on(Msg::Planned(Ok(plan_of(2))));
    type_text(&mut screen, "harb");
    assert_eq!(
        bar_of(&screen),
        prompt("harb"),
        "the plan page, with a name typed"
    );

    let step = screen.key(key(KeyCode::Esc));

    assert!(is_stay(step));
    assert_eq!(
        screen.selected(),
        Some(Selected::Server(
            ServerName::try_from("harbor".to_owned()).unwrap()
        ))
    );
    assert!(text(&screen).contains("vault ops"), "{}", text(&screen));
}

#[test]
fn ctrl_c_quits_from_the_plan_page() {
    let mut screen = asked();
    type_text(&mut screen, "orc");

    assert!(is_quit(screen.key(ctrl('c'))));
}

#[test]
fn letters_typed_before_the_plan_arrives_are_not_part_of_the_name() {
    let mut screen = unlocked(home());
    screen.key(press('D'));
    type_text(&mut screen, "yorchard");
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert_eq!(text(&screen), planning_page());

    screen.on(Msg::Planned(Ok(plan_of(2))));

    assert_eq!(bar_of(&screen), prompt(""));
}

#[test]
fn when_no_plan_can_be_made_home_says_so() {
    let mut screen = unlocked(home());
    screen.key(press('D'));

    screen.on(Msg::Planned(Err(Error::failure(
        "1Password is not answering",
    ))));

    let shown = text(&screen);
    assert!(shown.contains("vault ops"), "{shown}");
    assert!(
        shown.contains("  The plan could not be made: 1Password is not answering"),
        "{shown}"
    );
}

// The run of orchard's destroy, heard to its end: `ending` and the Home the store gives now.
fn ended(ending: Ending, after: Home) -> Screen {
    let mut screen = asked();
    type_text(&mut screen, "orchard");
    screen.key(key(KeyCode::Enter));
    for event in [
        Event::StepStarted { step: 0 },
        Event::StepDone { step: 0 },
        Event::Finished { ending },
    ] {
        screen.on(Msg::Progress(event));
    }
    screen.on(Msg::Ran(Ok(after)));
    screen
}

#[test]
fn a_destroy_that_is_done_leaves_for_the_home_without_the_server() {
    let mut screen = ended(Ending::Done, home_of(vec![server("harbor", &[])]));
    assert!(text(&screen).contains(" drydock ─ destroy server ─ done"));

    screen.key(key(KeyCode::Enter));

    let shown = text(&screen);
    assert!(shown.contains("harbor"), "{shown}");
    assert!(!shown.contains("orchard"), "{shown}");
}

#[test]
fn r_after_a_failed_destroy_plans_again_and_asks_for_the_name_again() {
    let mut screen = ended(Ending::Failed, home());

    let step = screen.key(press('r'));

    assert!(
        matches!(&step, Step::PlanServer(a) if *a == destroy("orchard")),
        "{step:?}"
    );
    screen.on(Msg::Planned(Ok(plan_of(2))));
    assert_eq!(bar_of(&screen), prompt(""));
}
