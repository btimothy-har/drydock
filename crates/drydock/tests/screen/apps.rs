//! Adding and removing an app from Home: `a` and `x`, the add form with its offered port, and
//! the plan and run pages of the two actions, on stand-in plans.

use crossterm::event::KeyCode;
use drydock::engine::event::Ending;
use drydock::engine::plan::Account::{OnePassword, Server};
use drydock::engine::plan::Plan;
use drydock::engine::plan::Verb::{Create, Record, Remove};
use drydock::engine::{Action, free_port};
use drydock::screen::{Cloudflare, Home, Msg, Screen, ServerRow, Step};
use drydock_core::error::{Error, Result};
use drydock_core::types::{Hostname, Port, ServerName, Zone};

use super::home;
use super::new_run::{ASKING_BAR, done, failed, finished, heard, note, started};
use super::new_server::plan_step;
use super::*;

const PLAN_BAR: &str = "y do it   n cancel   ? help";
const KEEP_BAR: &str = "y remove   P delete its data too   n cancel   ? help";
const PURGE_BAR: &str = "y delete its data and key   n cancel   ? help";
const DONE_BAR: &str = "Enter or q back to home   d details   l output   ? help";
const BEFORE_BAR: &str = "Ctrl-c stop before the first step   d details   l output   ? help";
const NOT_MADE: &str =
    "This action does not make the address: the app will not answer by its name.";
const UNDO: &str = "remove app loom from orchard, then purge its account and home";
const NOTE: &str = "Next: you deploy as user app-loom";
const WHY: &str = "loom already exists on orchard";

fn server(name: &str) -> ServerName {
    name.to_owned().try_into().unwrap()
}

// The port a server's first app is offered: the one the server's name fixes.
fn first(name: &str) -> Port {
    free_port(&server(name), []).unwrap()
}

pub fn tally() -> (&'static str, Port) {
    ("tally", first("orchard"))
}

// The port the form of orchard offers next to tally.
fn offered() -> Port {
    free_port(&server("orchard"), [tally().1]).unwrap()
}

// Orchard with `apps`, then harbor with none: the mark starts on orchard.
fn servers(apps: &[(&str, Port)]) -> Vec<ServerRow> {
    let apps = apps
        .iter()
        .map(|(name, port)| home::app(name, "private", u32::from(*port)));
    vec![
        home::server("orchard", "ok", apps.collect()),
        home::server("harbor", "ok", vec![]),
    ]
}

pub fn home_of(apps: &[(&str, Port)]) -> Home {
    Home {
        servers: servers(apps),
        ..Home::default()
    }
}

fn on_home() -> Screen {
    home::home(servers(&[tally()]))
}

// Home's table cut to the name column (the arrow, the tree and the names), rows joined by `|`.
fn table(screen: &Screen) -> String {
    let shown = rows(screen, 80, 24);
    let body = shown.iter().skip(3).take_while(|row| !row.is_empty());
    let names: Vec<_> = body
        .map(|row| format!("{row:.20}").trim_end().to_owned())
        .collect();
    names.join("|")
}

fn on_tally() -> Screen {
    let mut screen = on_home();
    screen.key(press('j'));
    screen
}

fn tab(screen: &mut Screen) {
    screen.key(key(KeyCode::Tab));
}

fn form() -> Screen {
    let mut screen = on_home();
    screen.key(press('a'));
    screen
}

// The form of orchard on a Home whose Cloudflare item names `domains`, under tailnet example-tailnet.ts.net.
pub fn form_with(domains: &[&str]) -> Screen {
    form_on("example-tailnet.ts.net", domains)
}

fn form_on(tailnet: &str, domains: &[&str]) -> Screen {
    let zones = domains
        .iter()
        .map(|name| Zone::try_from((*name).to_owned()).unwrap());
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        cloudflare: Cloudflare::Domains(zones.collect()),
        tailnet: Some(Hostname::try_from(tailnet.to_owned()).unwrap()),
        ..home_of(&[tally()])
    }))));
    screen.key(press('a'));
    screen
}

// The form of lantern with Public on the first domain of the item.
pub fn public_lantern() -> Screen {
    let mut screen = form_with(&["example.test", "other.test"]);
    type_text(&mut screen, "lantern");
    for _ in 0..3 {
        tab(&mut screen);
    }
    screen.key(press(' '));
    screen
}

// The form with the name filled in and the port left as offered, or typed over the offer.
pub fn filled(name: &str, port: Option<&str>) -> Screen {
    let mut screen = form();
    type_text(&mut screen, name);
    tab(&mut screen);
    if let Some(port) = port {
        for _ in 0..8 {
            screen.key(key(KeyCode::Backspace));
        }
        type_text(&mut screen, port);
    }
    screen
}

fn add(app: &str, port: Option<Port>, private: Option<&str>, public: Option<&str>) -> Action {
    Action::AddApp {
        server: server("orchard"),
        app: app.to_owned().try_into().unwrap(),
        port,
        private: private.map(|name| name.to_owned().try_into().unwrap()),
        public: public.map(|host| host.to_owned().try_into().unwrap()),
    }
}

fn remove_tally() -> Action {
    Action::RemoveApp {
        server: server("orchard"),
        app: "tally".to_owned().try_into().unwrap(),
        purge: false,
    }
}

fn purge_tally() -> Action {
    Action::RemoveApp {
        server: server("orchard"),
        app: "tally".to_owned().try_into().unwrap(),
        purge: true,
    }
}

fn add_plan() -> Plan {
    Plan {
        title: format!("Add app loom to orchard (port 18080, private loom)\n{NOT_MADE}"),
        steps: vec![
            plan_step(OnePassword, Create, "login key pair of loom", Some(UNDO)),
            plan_step(Server, Create, "app loom", Some(UNDO)),
            plan_step(OnePassword, Record, "app loom on orchard", None),
        ],
    }
}

fn remove_plan() -> Plan {
    Plan {
        title: "Remove app tally from orchard".to_owned(),
        steps: vec![
            plan_step(Server, Remove, "app tally", None),
            plan_step(OnePassword, Record, "app tally on orchard", None),
        ],
    }
}

// What the engine plans for the full removal: the same title, the purge after the server's
// removal, and the key item's removal before the record.
fn purge_plan() -> Plan {
    Plan {
        title: "Remove app tally from orchard".to_owned(),
        steps: vec![
            plan_step(Server, Remove, "app tally", None),
            plan_step(Server, Remove, "purge tally: its home and its id", None),
            plan_step(OnePassword, Remove, "login key pair of tally", None),
            plan_step(OnePassword, Record, "app tally on orchard", None),
        ],
    }
}

// The form of loom filled in, Enter pressed and the engine's answer heard.
fn add_planned(answer: Result<Plan>) -> Screen {
    let mut screen = filled("loom", None);
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::ServerPlanned(answer));
    screen
}

fn remove_planned(answer: Result<Plan>) -> Screen {
    let mut screen = on_tally();
    screen.key(press('x'));
    screen.on(Msg::ServerPlanned(answer));
    screen
}

fn running() -> Screen {
    let mut screen = add_planned(Ok(add_plan()));
    screen.key(press('y'));
    screen
}

// The run heard through: `steps` done, then its `ending` and the Home read again.
fn ran(screen: &mut Screen, steps: usize, ending: Ending, home: Home) {
    heard(screen, (0..steps).flat_map(|i| [started(i), done(i)]));
    heard(screen, [finished(ending), Msg::Ran(Ok(home))]);
}

// A header with `count` at the right edge, which ends in column 79.
fn plan_header(left: &str, count: &str) -> String {
    format!("{left:<72}{count}")
}

// The run page of the add: the header's state, a mark for each step, then `tail`.
fn add_run_page(state: &str, mark: [&str; 3], tail: &[&str], bar: &str) -> String {
    let head = format!(" drydock ─ add \"loom\" to \"orchard\" ─ {state}");
    let rule = rule();
    let steps = [
        format!(
            "  {} 1.  1Password  create   login key pair of loom",
            mark[0]
        ),
        format!("  {} 2.  orchard    create   app loom", mark[1]),
        format!("  {} 3.  1Password  record   app loom on orchard", mark[2]),
    ];
    let mut top = vec![head.as_str(), rule.as_str()];
    top.extend(steps.iter().map(String::as_str));
    top.extend(tail);
    page(&top, bar)
}

#[test]
fn a_on_a_server_or_an_app_opens_the_add_form_of_that_server_with_a_port_free_of_its_apps_only() {
    // Orchard's apps hold the ports orchard and harbor are offered first; harbor has no app, so
    // it is offered the first, which an app of orchard holds.
    let own = free_port(&server("orchard"), [first("orchard"), first("harbor")]).unwrap();
    let table = [
        ("a server", 0, "orchard", own),
        ("its app", 1, "orchard", own),
        ("a server without apps", 3, "harbor", first("harbor")),
    ];
    for (case, down, name, port) in table {
        let mut screen = home::home(servers(&[tally(), ("loom", first("harbor"))]));
        for _ in 0..down {
            screen.key(press('j'));
        }

        screen.key(press('a'));

        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[0],
            format!(" drydock ─ add app to \"{name}\""),
            "{case}"
        );
        assert_eq!(shown[2], "  App name      _", "{case}");
        assert_eq!(shown[3], format!("  Port          {port}"), "{case}");
        assert_eq!(shown[4], "  Private       [x]  <app>", "{case}");
        assert_eq!(
            shown[5], "  Public        [ ]  off  (set up Cloudflare: c on Home)",
            "{case}"
        );
    }
}

#[test]
fn a_and_x_do_nothing_where_no_row_is_under_the_mark() {
    let cases = [
        ("no rows", home::home(vec![]), "ax"),
        ("the unlock page", unlock(), "ax"),
        ("the mark is on a server", on_home(), "x"),
    ];
    for (case, mut screen, letters) in cases {
        let before = text(&screen);
        for letter in letters.chars() {
            assert!(is_stay(screen.key(press(letter))), "{case} {letter}");
            assert_eq!(text(&screen), before, "{case} {letter}");
        }
    }
}

#[test]
fn x_on_an_app_asks_for_its_removal_plan_which_says_what_stays_and_asks_for_no_name() {
    let mut screen = on_tally();

    let step = screen.key(press('x'));

    let Step::PlanServer(action) = step else {
        panic!("{step:?}")
    };
    assert_eq!(action, remove_tally());
    screen.on(Msg::ServerPlanned(Ok(remove_plan())));
    let left = " drydock ─ remove \"tally\" from \"orchard\" ─ plan";
    let header = plan_header(left, "2 steps");
    let top = [
        &header,
        &rule(),
        "  Remove app tally from orchard",
        "",
        "  1.  orchard    remove   app tally",
        "  2.  1Password  record   app tally on orchard",
        "",
        "  Kept: the app's data on orchard and its login key in 1Password, so adding",
        "  the app again brings it back.",
        "",
        "  Writes to 1Password: 1",
    ];
    assert_eq!(text(&screen), page(&top, KEEP_BAR));
}

#[test]
fn p_on_the_plan_of_a_remove_asks_for_the_plan_of_the_full_removal_and_shows_it_with_what_it_deletes()
 {
    let mut screen = remove_planned(Ok(remove_plan()));

    let step = screen.key(press('P'));

    let Step::PlanServer(action) = step else {
        panic!("{step:?}")
    };
    assert_eq!(action, purge_tally());
    assert!(text(&screen).contains("Reading 1Password and the accounts"));
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));
    let left = " drydock ─ remove \"tally\" from \"orchard\" ─ plan";
    let header = plan_header(left, "4 steps");
    let top = [
        &header,
        &rule(),
        "  Remove app tally from orchard",
        "",
        "  1.  orchard    remove   app tally",
        "  2.  orchard    remove   purge tally: its home and its id",
        "  3.  1Password  remove   login key pair of tally",
        "  4.  1Password  record   app tally on orchard",
        "",
        "  Deleted: the app's data on orchard and its login key in 1Password. This",
        "  cannot be undone.",
        "",
        "  Writes to 1Password: 1",
        "  Deletes from 1Password: 1",
    ];
    assert_eq!(text(&screen), page(&top, PURGE_BAR));
}

#[test]
fn the_plan_of_the_full_removal_must_be_looked_through_again_after_the_plan_before_it_was() {
    let long = |step: &str| Plan {
        title: "Remove app tally from orchard".to_owned(),
        steps: (0..25)
            .map(|_| plan_step(Server, Remove, step, None))
            .collect(),
    };
    let mut screen = remove_planned(Ok(long("app tally")));
    screen.key(key(KeyCode::PageDown));
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(long("purge tally"))));

    let step = screen.key(press('y'));

    assert!(is_stay(step));
    assert!(text(&screen).contains("look through to the last row first"));
}

#[test]
fn y_on_the_plan_of_the_full_removal_runs_the_purge() {
    let mut screen = remove_planned(Ok(remove_plan()));
    screen.key(press('P'));
    screen.on(Msg::ServerPlanned(Ok(purge_plan())));

    let step = screen.key(press('y'));

    let Step::Run(action, plan) = step else {
        panic!("{step:?}")
    };
    assert_eq!((action, plan), (purge_tally(), purge_plan()));
}

#[test]
fn p_asks_for_no_plan_where_the_plan_is_not_a_removal_that_keeps_or_is_not_shown_yet() {
    let mut reading = on_tally();
    reading.key(press('x'));
    let mut destroy = on_home();
    destroy.key(press('D'));
    destroy.on(Msg::ServerPlanned(Ok(remove_plan())));
    let mut full = remove_planned(Ok(remove_plan()));
    full.key(press('P'));
    full.on(Msg::ServerPlanned(Ok(purge_plan())));
    let cases = [
        ("a plan not shown yet", reading),
        ("the plan of an add", add_planned(Ok(add_plan()))),
        ("the plan of a destroy", destroy),
        ("the plan of the full removal", full),
    ];
    for (case, mut screen) in cases {
        let step = screen.key(press('P'));

        assert!(is_stay(step), "{case}");
    }
}

#[test]
fn typing_fills_the_field_in_focus_and_tab_down_back_tab_and_up_move_it_round() {
    let tab = KeyCode::Tab;
    // The row the typed letter lands on, none for the two fields that are chosen, not typed.
    let table: [(&str, &[KeyCode], Option<usize>); 5] = [
        ("tab", &[tab], Some(1)),
        ("down", &[KeyCode::Down], Some(1)),
        ("back tab wraps to the last", &[KeyCode::BackTab], None),
        ("up wraps to the last", &[KeyCode::Up], None),
        ("tab wraps to the first", &[tab, tab, tab, tab], Some(0)),
    ];
    for (case, keys, field) in table {
        let mut screen = form();
        for code in keys {
            screen.key(key(*code));
        }

        type_text(&mut screen, "z");

        let shown = rows(&screen, 80, 24);
        let cursor = shown.iter().position(|row| row.ends_with("z_"));
        assert_eq!(cursor, field.map(|field| 2 + field), "{case}");
    }
}

#[test]
fn private_is_on_to_begin_with_and_shows_the_address_under_the_tailnet_for_the_name_typed_so_far() {
    let mut screen = form_with(&[]);
    assert_eq!(
        rows(&screen, 80, 24)[4],
        "  Private       [x]  <app>.example-tailnet.ts.net"
    );

    type_text(&mut screen, "loom");

    assert_eq!(
        rows(&screen, 80, 24)[4],
        "  Private       [x]  loom.example-tailnet.ts.net"
    );
}

#[test]
fn space_switches_private_off_and_back_on_where_it_is_in_focus() {
    let mut screen = form_with(&[]);
    type_text(&mut screen, "loom");
    tab(&mut screen);
    tab(&mut screen);

    screen.key(press(' '));
    assert_eq!(rows(&screen, 80, 24)[4], "  Private       [ ]  off");

    screen.key(press(' '));
    assert_eq!(
        rows(&screen, 80, 24)[4],
        "  Private       [x]  loom.example-tailnet.ts.net"
    );
}

#[test]
fn the_arrows_change_nothing_on_private_or_on_public_while_it_is_off() {
    for (case, tabs) in [("private", 2), ("public off", 3)] {
        for code in [KeyCode::Left, KeyCode::Right] {
            let mut screen = form_with(&["example.test", "other.test"]);
            for _ in 0..tabs {
                tab(&mut screen);
            }
            let before = text(&screen);

            screen.key(key(code));

            assert_eq!(text(&screen), before, "{case} {code:?}");
        }
    }
}

#[test]
fn the_key_bar_names_space_and_the_arrows_only_where_they_act() {
    let space = "  Tab next field   Space on/off   Enter review   Esc cancel";
    let arrows = "  Tab next field   Space on/off   ←/→ domain   Enter review   Esc cancel";
    let neither = "  Tab next field   Enter review   Esc cancel";
    let table = [
        ("app name", vec![], 0, &["a.test", "b.test"][..], neither),
        ("port", vec![], 1, &["a.test", "b.test"], neither),
        ("private", vec![], 2, &["a.test", "b.test"], space),
        ("public with no domain", vec![], 3, &[], neither),
        ("public off", vec![], 3, &["a.test", "b.test"], space),
        (
            "public on with one domain",
            vec![press(' ')],
            3,
            &["a.test"],
            space,
        ),
        (
            "public on with several",
            vec![press(' ')],
            3,
            &["a.test", "b.test"],
            arrows,
        ),
    ];
    for (case, keys, tabs, domains, bar) in table {
        let mut screen = form_with(domains);
        for _ in 0..tabs {
            tab(&mut screen);
        }
        for code in keys {
            screen.key(code);
        }

        assert_eq!(rows(&screen, 80, 24)[23], bar, "{case}");
    }
}

#[test]
fn backspace_on_private_or_public_changes_nothing() {
    for (case, tabs) in [("private", 2), ("public", 3)] {
        let mut screen = form_with(&["example.test"]);
        for _ in 0..tabs {
            tab(&mut screen);
        }
        let before = text(&screen);

        screen.key(key(KeyCode::Backspace));

        assert_eq!(text(&screen), before, "{case}");
    }
}

#[test]
fn space_turns_public_on_and_off_and_the_arrows_pick_the_domain_round_the_ends_and_keep_it_through_off()
 {
    let (space, left, right) = (press(' '), key(KeyCode::Left), key(KeyCode::Right));
    let table = [
        ("off to begin with", vec![], "[ ]  off"),
        ("space", vec![space], "[x]  loom.example.test   ‹ 1 of 2 ›"),
        ("space twice", vec![space, space], "[ ]  off"),
        (
            "right",
            vec![space, right],
            "[x]  loom.other.test   ‹ 2 of 2 ›",
        ),
        (
            "right round the end",
            vec![space, right, right],
            "[x]  loom.example.test   ‹ 1 of 2 ›",
        ),
        (
            "left round the start",
            vec![space, left],
            "[x]  loom.other.test   ‹ 2 of 2 ›",
        ),
        (
            "off and on again",
            vec![space, right, space, space],
            "[x]  loom.other.test   ‹ 2 of 2 ›",
        ),
    ];
    for (case, keys, shown) in table {
        let mut screen = form_with(&["example.test", "other.test"]);
        type_text(&mut screen, "loom");
        for _ in 0..3 {
            tab(&mut screen);
        }

        for code in keys {
            screen.key(code);
        }

        assert_eq!(
            rows(&screen, 80, 24)[5],
            format!("  Public        {shown}"),
            "{case}"
        );
    }
}

#[test]
fn the_public_address_names_the_app_typed_so_far_and_counts_domains_only_when_there_are_several() {
    let mut screen = form_with(&["example.test"]);
    assert_eq!(rows(&screen, 80, 24)[5], "  Public        [ ]  off");
    for _ in 0..3 {
        tab(&mut screen);
    }
    screen.key(press(' '));
    assert_eq!(
        rows(&screen, 80, 24)[5],
        "  Public        [x]  <app>.example.test"
    );

    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::BackTab));
    screen.key(key(KeyCode::BackTab));
    type_text(&mut screen, "lo");

    assert_eq!(
        rows(&screen, 80, 24)[5],
        "  Public        [x]  lo.example.test"
    );
}

#[test]
fn an_address_wider_than_the_page_is_cut_with_an_ellipsis_and_the_domain_count_stays_whole() {
    let tailnet = format!("{}.ts.net", "b".repeat(40));
    let domain = format!("{}.test", "c".repeat(50));
    let mut screen = form_on(&tailnet, &[&domain, "other.test"]);
    type_text(&mut screen, &"a".repeat(21));
    for _ in 0..3 {
        tab(&mut screen);
    }
    screen.key(press(' '));

    let shown = rows(&screen, 80, 24);

    assert_eq!(
        shown[4],
        format!(
            "  Private       [x]  {}.{}…",
            "a".repeat(21),
            "b".repeat(32)
        )
    );
    assert_eq!(
        shown[5],
        format!(
            "  Public        [x]  {}.{}…   ‹ 1 of 2 ›",
            "a".repeat(21),
            "c".repeat(19)
        )
    );
}

#[test]
fn with_no_domain_to_choose_from_public_is_off_and_hears_no_key() {
    let mut screen = form();
    for _ in 0..3 {
        tab(&mut screen);
    }
    let before = text(&screen);

    for code in [
        press(' '),
        key(KeyCode::Left),
        key(KeyCode::Right),
        key(KeyCode::Backspace),
    ] {
        screen.key(code);

        assert_eq!(text(&screen), before);
    }
    assert_eq!(
        rows(&screen, 80, 24)[5],
        "  Public        [ ]  off  (set up Cloudflare: c on Home)"
    );
}

#[test]
fn a_value_wider_than_the_field_shows_its_last_49_characters() {
    let mut screen = form();
    type_text(&mut screen, &"a".repeat(60));

    type_text(&mut screen, "bcdef");

    let tail = format!("{}bcdef_", "a".repeat(44));
    assert_eq!(rows(&screen, 80, 24)[2], format!("  App name      {tail}"));
}

#[test]
#[rustfmt::skip]
fn enter_on_a_good_form_asks_for_the_plan_with_the_port_left_to_the_engine_until_it_is_edited() {
    let offer = offered().to_string();
    let table = [
        ("an untouched port", filled("loom", None), add("loom", None, Some("loom"), None)),
        ("the offer typed over itself", filled("loom", Some(&offer)), add("loom", Some(offered()), Some("loom"), None)),
        ("another port", filled("loom", Some("12345")), add("loom", Some(12345_u32.try_into().unwrap()), Some("loom"), None)),
    ];
    for (case, mut screen, expected) in table {
        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(action) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(action, expected, "{case}");
    }
}

#[test]
fn enter_derives_the_private_and_public_names_from_the_switch_and_the_choice() {
    let (space, tabs) = (press(' '), key(KeyCode::Tab));
    let table = [
        (
            "private off",
            vec![tabs, tabs, space],
            add("loom", None, None, None),
        ),
        (
            "a domain chosen",
            vec![tabs, tabs, tabs, space],
            add("loom", None, Some("loom"), Some("loom.example.test")),
        ),
        (
            "private off and the second domain chosen",
            vec![tabs, tabs, space, tabs, space, key(KeyCode::Right)],
            add("loom", None, None, Some("loom.other.test")),
        ),
    ];
    for (case, keys, expected) in table {
        let mut screen = form_with(&["example.test", "other.test"]);
        type_text(&mut screen, "loom");
        for code in keys {
            screen.key(code);
        }

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanServer(action) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(action, expected, "{case}");
    }
}

#[test]
fn one_character_or_one_backspace_in_the_port_makes_it_the_persons_and_is_checked() {
    // The offer is five digits, so one more or one less is out of the range.
    let table = [
        ("a character", press('1')),
        ("a backspace", key(KeyCode::Backspace)),
    ];
    for (case, edit) in table {
        let mut screen = form();
        type_text(&mut screen, "loom");
        tab(&mut screen);
        screen.key(edit);

        screen.key(key(KeyCode::Enter));

        assert_eq!(
            rows(&screen, 80, 24)[7],
            "  Port: a number from 10000 to 19999",
            "{case}"
        );
    }
}

#[test]
#[rustfmt::skip]
fn a_refused_field_keeps_the_form_names_the_reason_and_takes_the_focus() {
    let table = [
        ("a bad name before a bad port", filled("Loom", Some("x")), 0, "App name: lowercase letters, digits, dashes; a letter first, 21 at most"),
        ("a port emptied", filled("loom", Some("")), 1, "Give the port the app listens on"),
        ("a port that is no number", filled("loom", Some("x")), 1, "Port: a number from 10000 to 19999"),
        ("a port out of the range", filled("loom", Some("70000")), 1, "Port: a number from 10000 to 19999"),
        ("a port past any number", filled("loom", Some("99999999999")), 1, "Port: a number from 10000 to 19999"),
    ];
    for (case, mut screen, focus, reason) in table {
        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{case}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[0], " drydock ─ add app to \"orchard\"", "{case}");
        assert!(shown[2 + focus].ends_with('_'), "{case}: {shown:?}");
        assert!(shown[7].starts_with(&format!("  {reason}")), "{case}: {shown:?}");
    }
}

#[test]
fn the_next_key_clears_the_reason_a_refused_field_was_given() {
    let mut screen = filled("Loom", None);
    screen.key(key(KeyCode::Enter));
    assert!(text(&screen).contains("App name: lowercase"));

    screen.key(press('x'));

    assert!(!text(&screen).contains("App name: lowercase"));
}

#[test]
fn the_plan_of_an_add_is_shown_in_rows_of_place_verb_and_target_with_its_undo_once_and_its_foot() {
    let screen = add_planned(Ok(add_plan()));

    let header = plan_header(" drydock ─ add \"loom\" to \"orchard\" ─ plan", "3 steps");
    let (note, undo) = (format!("  {NOT_MADE}"), format!("  Undo: {UNDO}"));
    let top = [
        &header,
        &rule(),
        "  Add app loom to orchard (port 18080, private loom)",
        &note,
        "",
        "  1.  1Password  create   login key pair of loom",
        "  2.  orchard    create   app loom",
        "  3.  1Password  record   app loom on orchard",
        "",
        &undo,
        "",
        "  Writes to 1Password: 2",
    ];
    assert_eq!(text(&screen), page(&top, PLAN_BAR));
}

#[test]
fn the_header_of_an_add_between_the_longest_names_still_ends_in_its_count() {
    let mut screen = home::home(vec![home::server(&"s".repeat(31), "ok", vec![])]);
    screen.key(press('a'));
    type_text(&mut screen, &"a".repeat(21));
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::ServerPlanned(Ok(add_plan())));

    let (app, server) = ("a".repeat(21), "s".repeat(19));
    let words = format!(" drydock ─ add \"{app}\" to \"{server}… ─ plan");
    assert_eq!(rows(&screen, 80, 24)[0], plan_header(&words, "3 steps"));
}

#[test]
fn n_or_esc_on_the_form_or_the_plan_of_an_add_goes_home_with_the_mark_where_it_was() {
    let esc = key(KeyCode::Esc);
    let cases = [
        ("esc on the form", form(), esc),
        ("n on the plan", add_planned(Ok(add_plan())), press('n')),
        ("esc on the plan", add_planned(Ok(add_plan())), esc),
    ];
    for (case, mut screen, leave) in cases {
        assert!(is_stay(screen.key(leave)), "{case}");
        assert_eq!(table(&screen), "> orchard|   └ tally|  harbor", "{case}");
    }
}

#[test]
fn a_plan_the_engine_refuses_for_an_add_puts_the_form_back_with_the_reason() {
    let screen = add_planned(Err(Error::failure(WHY)));

    let shown = rows(&screen, 80, 24);
    assert_eq!(shown[0], " drydock ─ add app to \"orchard\"");
    assert_eq!(shown[2], "  App name      loom");
    assert_eq!(shown[3], format!("  Port          {}_", offered()));
    assert_eq!(shown[4], "  Private       [x]  loom");
    assert_eq!(shown[7], format!("  The plan could not be made: {WHY}"));
}

#[test]
fn a_plan_the_engine_refuses_for_a_remove_goes_home_with_the_reason_and_the_mark_on_the_app() {
    let screen = remove_planned(Err(Error::failure("tally is not on orchard")));

    assert_eq!(table(&screen), "  orchard|>  └ tally|  harbor");
    assert!(text(&screen).contains("  The plan could not be made: tally is not on orchard"));
}

#[test]
fn y_runs_the_plan_shown_and_draws_every_step_unstarted_with_no_preparation_row() {
    let mut screen = add_planned(Ok(add_plan()));

    let step = screen.key(press('y'));

    let Step::Run(action, plan) = step else {
        panic!("{step:?}")
    };
    assert_eq!(action, add("loom", None, Some("loom"), None));
    assert_eq!(plan, add_plan());
    let unstarted = add_run_page("running", ["·", "·", "·"], &[], BEFORE_BAR);
    assert_eq!(text(&screen), unstarted);
}

#[test]
fn a_done_add_marks_its_steps_and_tells_its_note_and_enter_leaves_for_the_home_read_again() {
    let mut screen = running();
    heard(&mut screen, [note(NOTE)]);
    let after = home_of(&[tally(), ("loom", offered())]);

    ran(&mut screen, 3, Ending::Done, after);

    let line = format!("  {NOTE}");
    let tail = ["", "  Done: 3 of 3 steps ran.", "", &line];
    let expected = add_run_page("done", ["✓", "✓", "✓"], &tail, DONE_BAR);
    assert_eq!(text(&screen), expected);
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert_eq!(table(&screen), "> orchard|   ├ tally|   └ loom|  harbor");
}

#[test]
fn a_stopped_add_says_so_and_r_plans_it_again() {
    let mut screen = running();
    ran(&mut screen, 1, Ending::Stopped, home_of(&[tally()]));
    assert!(text(&screen).starts_with(" drydock ─ add \"loom\" to \"orchard\" ─ stopped"));

    let step = screen.key(press('r'));

    let Step::PlanServer(action) = step else {
        panic!("{step:?}")
    };
    assert_eq!(action, add("loom", None, Some("loom"), None));
}

#[test]
fn ctrl_c_in_an_add_asks_to_stop_before_the_first_step_until_one_starts() {
    let mut before = running();
    let mut after = running();
    heard(&mut after, [started(0)]);

    for (case, screen, bar) in [
        (
            "no step started",
            &mut before,
            "Stop before the first step?   y stop   n or Esc go on",
        ),
        ("a step started", &mut after, ASKING_BAR),
    ] {
        screen.key(ctrl('c'));

        assert!(text(screen).ends_with(bar), "{case}");
    }
}

#[test]
fn an_add_that_fails_its_first_step_without_an_ending_is_failed_and_not_unstarted() {
    let mut screen = running();
    heard(&mut screen, [started(0), failed(0, "no")]);

    screen.on(Msg::Ran(Err(Error::failure("no"))));

    assert!(text(&screen).starts_with(" drydock ─ add \"loom\" to \"orchard\" ─ failed"));
}

#[test]
fn y_runs_the_removal_and_the_home_after_it_holds_no_app() {
    let mut screen = remove_planned(Ok(remove_plan()));

    let step = screen.key(press('y'));

    assert!(matches!(step, Step::Run(Action::RemoveApp { .. }, _)));
    ran(&mut screen, 2, Ending::Done, home_of(&[]));
    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    // The mark keeps its position, which is harbor now.
    assert_eq!(table(&screen), "  orchard|> harbor");
}

#[test]
fn a_removal_that_is_done_says_what_it_kept_or_deleted_and_one_that_stopped_says_neither() {
    let mut kept = remove_planned(Ok(remove_plan()));
    kept.key(press('y'));
    ran(&mut kept, 2, Ending::Done, home_of(&[]));
    let mut deleted = remove_planned(Ok(remove_plan()));
    deleted.key(press('P'));
    deleted.on(Msg::ServerPlanned(Ok(purge_plan())));
    deleted.key(press('y'));
    ran(&mut deleted, 4, Ending::Done, home_of(&[]));
    let mut stopped = remove_planned(Ok(remove_plan()));
    stopped.key(press('y'));
    ran(&mut stopped, 1, Ending::Stopped, home_of(&[tally()]));
    let cases = [
        (
            "a removal that keeps",
            kept,
            vec!["  Kept: the app's data on orchard and its login key in 1Password."],
        ),
        (
            "the full removal",
            deleted,
            vec!["  Deleted: the app's data on orchard and its login key in 1Password."],
        ),
        ("a removal that stopped", stopped, vec![]),
    ];
    for (case, screen, expected) in cases {
        let said: Vec<String> = rows(&screen, 80, 24)
            .into_iter()
            .filter(|row| row.starts_with("  Kept:") || row.starts_with("  Deleted:"))
            .collect();

        assert_eq!(said, expected, "{case}");
    }
}

#[test]
fn the_help_of_a_removal_plan_lists_p_only_where_the_removal_keeps_the_apps_data() {
    let mut full = remove_planned(Ok(remove_plan()));
    full.key(press('P'));
    full.on(Msg::ServerPlanned(Ok(purge_plan())));
    let cases = [
        (
            "a removal that keeps",
            remove_planned(Ok(remove_plan())),
            true,
        ),
        ("the full removal", full, false),
    ];
    for (case, mut screen, listed) in cases {
        screen.key(press('?'));

        let row = "  P            plan the full removal, which deletes its data and login key too";
        let found = text(&screen).lines().any(|shown| shown == row);
        assert_eq!(found, listed, "{case}");
    }
}

#[test]
fn what_home_knows_of_the_cloudflare_item_is_still_known_after_a_run_reads_home_again() {
    let kept = Cloudflare::Domains(vec![Zone::try_from("example.test".to_owned()).unwrap()]);
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(Home {
        cloudflare: kept,
        ..home_of(&[tally()])
    }))));
    screen.key(press('j'));
    screen.key(press('x'));
    screen.on(Msg::ServerPlanned(Ok(remove_plan())));
    screen.key(press('y'));
    ran(&mut screen, 2, Ending::Done, home_of(&[]));
    screen.key(key(KeyCode::Enter));

    screen.key(press('a'));

    assert_eq!(rows(&screen, 80, 24)[5], "  Public        [ ]  off");
}
