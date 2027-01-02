//! A new volume from its row on Home: the form, the plan and run pages that follow it.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::screen::{Home, Msg, Screen, Selected, Step};
use drydock_core::error::Error;
use drydock_core::types::VolumeKind::Standard;
use drydock_core::types::VolumeName;

use super::home::volume;
use super::new_run::{done, finished, preparing, started};
use super::new_server::plan_step;
use super::volumes::{harbor, name, new_form, on_data1, tabbed};
use super::*;

const NEW_BAR: &str = "Tab next field   Enter review   Esc cancel";
const NOTE: &str = "  On no server yet. Only a server in the same region can have it.";
const KIND_BAR: &str = "Tab next field   Space/←/→ pick   Enter review   Esc cancel";

// The new form with data2, a size of 60 and standard, and Enter pressed.
fn asked_new() -> (Screen, Step) {
    let mut screen = new_form();
    type_text(&mut screen, "data2");
    tabbed(&mut screen, 1);
    screen.key(key(KeyCode::Backspace));
    screen.key(key(KeyCode::Backspace));
    type_text(&mut screen, "60");
    tabbed(&mut screen, 1);
    screen.key(press(' '));
    let step = screen.key(key(KeyCode::Enter));
    (screen, step)
}

fn new_data2() -> VolumeAction {
    VolumeAction::New {
        name: name("data2"),
        size_gb: 60,
        kind: Standard,
        region: None,
    }
}

fn new_plan() -> Plan {
    Plan {
        title: "New volume data2 (60 GB, standard)".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Create,
                "volume: data2 (60 GB, standard)",
                Some("drydock storage destroy data2"),
            ),
            plan_step(Account::OnePassword, Verb::Record, "volume: data2", None),
        ],
    }
}

#[test]
fn n_on_a_volume_row_opens_the_new_volume_form_with_the_settings_region_filled_in() {
    let rule = rule();
    let form = |below: &[&'static str]| {
        let mut top = vec![
            " drydock ─ new volume",
            &rule,
            "  Name      _",
            "  Size      40 GB",
            "  Kind      performance",
        ];
        top.extend(below);
        page(&top, NEW_BAR)
    };
    let table = [
        (
            "settings known",
            harbor(),
            form(&["  Region    sgp", "", NOTE]),
        ),
        (
            "no settings",
            Home {
                defaults: None,
                ..harbor()
            },
            form(&["  Region", "", NOTE]),
        ),
    ];
    for (case, home, shows) in table {
        let mut screen = on_data1(home);

        let step = screen.key(press('n'));

        assert!(is_stay(step), "{case}");
        assert_eq!(text(&screen), shows, "{case}");
    }
}

#[test]
fn a_name_typed_wider_than_its_column_shows_its_end() {
    let mut screen = new_form();
    let typed = format!("{}end", "a".repeat(50));

    type_text(&mut screen, &typed);

    let tail = format!("  Name      {}end_", "a".repeat(45));
    assert_eq!(rows(&screen, 80, 24)[2], tail);
}

#[test]
fn space_and_the_arrows_switch_the_kind_between_performance_and_standard() {
    let table = [
        (vec![], "performance"),
        (vec![press(' ')], "standard"),
        (vec![press(' '), press(' ')], "performance"),
        (vec![key(KeyCode::Right)], "standard"),
        (vec![key(KeyCode::Left), key(KeyCode::Left)], "performance"),
    ];
    for (keys, kind) in table {
        let mut screen = new_form();
        screen.key(key(KeyCode::BackTab));
        screen.key(key(KeyCode::BackTab));

        for key in &keys {
            screen.key(*key);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[4], format!("  Kind      {kind}"), "{keys:?}");
        assert_eq!(shown[23], format!("  {KIND_BAR}"), "{keys:?}");
    }
}

#[test]
fn enter_refuses_a_bad_name_or_size_and_puts_the_focus_on_it() {
    let refusal = |typed: &str| VolumeName::try_from(typed.to_owned()).unwrap_err();
    let table = [
        (
            "",
            "40",
            format!("  Name: {}", refusal("")),
            ["  Name      _", "  Size      40 GB"],
        ),
        (
            "Data!",
            "40",
            format!("  Name: {}", refusal("Data!")),
            ["  Name      Data!_", "  Size      40 GB"],
        ),
        (
            "data2",
            "",
            "  Size: a new volume is 10 GB or more".to_owned(),
            ["  Name      data2", "  Size      _ GB"],
        ),
        (
            "data2",
            "9",
            "  Size: a new volume is 10 GB or more".to_owned(),
            ["  Name      data2", "  Size      9_ GB"],
        ),
    ];
    for (name, size, error, fields) in table {
        let mut screen = new_form();
        type_text(&mut screen, name);
        tabbed(&mut screen, 1);
        screen.key(key(KeyCode::Backspace));
        screen.key(key(KeyCode::Backspace));
        type_text(&mut screen, size);
        tabbed(&mut screen, 1);

        let step = screen.key(key(KeyCode::Enter));

        assert!(is_stay(step), "{name} {size}");
        let shown = rows(&screen, 80, 24);
        assert_eq!(
            shown[2..8],
            [
                fields[0],
                fields[1],
                "  Kind      performance",
                "  Region    sgp",
                "",
                NOTE,
            ],
            "{name} {size}"
        );
        assert_eq!(shown[9], error, "{name} {size}");
    }
}

#[test]
fn any_key_after_a_refusal_clears_it() {
    let mut screen = new_form();
    screen.key(key(KeyCode::Enter));

    screen.key(key(KeyCode::Tab));

    assert!(!text(&screen).contains("Name:"), "{}", text(&screen));
}

#[test]
fn enter_on_a_filled_form_asks_for_the_plan_of_the_new_volume() {
    let (screen, step) = asked_new();

    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == new_data2()),
        "{step:?}"
    );
    let shown = rows(&screen, 80, 24);
    assert!(
        shown[0].starts_with(" drydock ─ new volume ─ plan"),
        "{}",
        shown[0]
    );
    assert_eq!(
        shown[2],
        "  Reading 1Password and the accounts, read-only …"
    );
}

#[test]
fn a_plan_refused_goes_back_to_the_form_with_what_was_filled_in_and_why() {
    let why = "volume data2 already exists";
    let (mut screen, _) = asked_new();

    screen.on(Msg::Planned(Err(Error::failure(why))));

    let rule = rule();
    let error = format!("  The plan could not be made: {why}");
    assert_eq!(
        text(&screen),
        page(
            &[
                " drydock ─ new volume",
                &rule,
                "  Name      data2",
                "  Size      60 GB",
                "  Kind      standard",
                "  Region    sgp",
                "",
                NOTE,
                "",
                &error,
            ],
            KIND_BAR
        )
    );
}

#[test]
fn the_plan_of_a_new_volume_is_shown_and_y_runs_that_plan() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::Planned(Ok(new_plan())));
    let shown = text(&screen);

    let step = screen.key(press('y'));

    let rule = rule();
    assert_eq!(
        shown,
        page(
            &[
                &header(" drydock ─ new volume ─ plan, 2 steps", "data2"),
                &rule,
                "  New volume data2 (60 GB, standard)",
                "",
                "  1.  Vultr      create   volume: data2 (60 GB, standard)",
                "  2.  1Password  record   volume: data2",
                "",
                "  Undo: drydock storage destroy data2",
                "",
                "  Writes to 1Password: 1",
            ],
            "y do it   n cancel   ? help"
        )
    );
    assert!(
        matches!(&step, Step::RunVolume(asked, plan) if *asked == new_data2() && *plan == new_plan()),
        "{step:?}"
    );
    let header = &rows(&screen, 80, 24)[0];
    assert!(
        header.starts_with(" drydock ─ new volume ─ running"),
        "{header}"
    );
}

#[test]
fn a_volume_run_that_ends_goes_back_to_cloud_with_the_volume_read_again() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::Planned(Ok(new_plan())));
    screen.key(press('y'));
    for event in [
        preparing(),
        started(0),
        done(0),
        started(1),
        done(1),
        finished(Ending::Done),
    ] {
        screen.on(event);
    }
    let mut read_again = harbor();
    (read_again.volumes).push(volume("data2", 60, Standard, None));
    screen.on(Msg::Ran(Ok(read_again)));
    let bar = rows(&screen, 80, 24)[23].clone();

    let step = screen.key(key(KeyCode::Enter));

    assert_eq!(
        bar,
        "  Enter or q back to Cloud   d details   l output   ? help"
    );
    assert!(is_stay(step));
    let home = text(&screen);
    assert!(home.starts_with(" drydock    [Cloud]"), "{home}");
    assert!(home.contains("\n  data2 "), "{home}");
}

#[test]
fn n_on_the_plan_of_a_new_volume_goes_back_to_home_with_the_mark_where_it_was() {
    let (mut screen, _) = asked_new();
    screen.on(Msg::Planned(Ok(new_plan())));

    let step = screen.key(press('n'));

    assert!(is_stay(step));
    assert_eq!(
        screen.selected(),
        Some(Selected::Volume(name("data1"))),
        "{}",
        text(&screen)
    );
}

#[test]
fn a_volume_run_prepares_before_its_first_step_even_one_a_killed_run_left() {
    let mut plan = new_plan();
    (plan.steps).insert(0, PlanStep::volume_left_behind(&name("data2"), false));
    let table = [
        ("the yes", vec![], "…"),
        ("preparing", vec![preparing()], "…"),
        ("the first step started", vec![preparing(), started(0)], "✓"),
    ];
    for (case, events, mark) in table {
        let (mut screen, _) = asked_new();
        screen.on(Msg::Planned(Ok(plan.clone())));
        screen.key(press('y'));

        for event in events {
            screen.on(event);
        }

        let shown = rows(&screen, 80, 24);
        assert_eq!(shown[2], format!("  {mark} prepare"), "{case}");
        assert!(
            shown[3].contains("1Password  record   volume: data2 (left"),
            "{case}: {}",
            shown[3]
        );
    }
}

#[test]
fn ctrl_c_before_a_volume_run_prepares_asks_whether_to_stop_before_the_first_step() {
    // A plan that leads with a row a killed run left still prepares first when it is a volume's.
    let mut plan = new_plan();
    (plan.steps).insert(0, PlanStep::volume_left_behind(&name("data2"), false));
    let (mut screen, _) = asked_new();
    screen.on(Msg::Planned(Ok(plan)));
    screen.key(press('y'));

    screen.key(ctrl('c'));

    assert_eq!(
        rows(&screen, 80, 24)[23],
        "  Stop before the first step?   y stop   n or Esc go on"
    );
}

// The new form with data2 and the Region row's text made `region`.
fn with_region(region: &str) -> Screen {
    let mut screen = new_form();
    type_text(&mut screen, "data2");
    tabbed(&mut screen, 3);
    for _ in 0..3 {
        screen.key(key(KeyCode::Backspace));
    }
    type_text(&mut screen, region);
    screen
}

#[test]
fn a_region_typed_in_its_row_is_asked_for_and_the_default_or_none_is_not() {
    for (typed, asked) in [("ewr", Some("ewr")), ("sgp", None), ("", None)] {
        let mut screen = with_region(typed);

        let Step::PlanVolume(VolumeAction::New { region, .. }) = screen.key(key(KeyCode::Enter))
        else {
            panic!("expected a plan of a new volume");
        };

        assert_eq!(region.as_ref().map(|r| r.as_str()), asked, "{typed:?}");
    }
}
