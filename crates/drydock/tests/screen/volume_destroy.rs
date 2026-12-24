//! A volume's destroy from its row on Home: the plan, the name asked for and the run.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::screen::{Msg, Screen, Selected, Step};
use drydock_core::error::Error;
use drydock_core::types::VolumeKind::Performance;

use super::home::volume;
use super::new_server::plan_step;
use super::volumes::{harbor, name, on_data1};
use super::*;

fn destroy_data1() -> VolumeAction {
    VolumeAction::Destroy {
        name: name("data1"),
    }
}

fn destroy_plan() -> Plan {
    Plan {
        title: "Remove volume data1 (40 GB, performance)".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Remove,
                "volume: data1 (40 GB, performance)",
                None,
            ),
            plan_step(Account::OnePassword, Verb::Remove, "volume: data1", None),
        ],
    }
}

// D on data1, and the plan of its destroy shown.
fn destroy_review() -> Screen {
    let mut screen = on_data1(harbor());
    screen.key(press('D'));
    screen.on(Msg::Planned(Ok(destroy_plan())));
    screen
}

#[test]
fn the_destroy_of_a_free_volume_says_its_data_goes_and_asks_for_its_name() {
    let mut screen = on_data1(harbor());

    let step = screen.key(press('D'));
    screen.on(Msg::Planned(Ok(destroy_plan())));

    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == destroy_data1()),
        "{step:?}"
    );
    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ destroy volume ─ plan, 2 steps", "data1"),
                &rule,
                "  Remove volume data1 (40 GB, performance)",
                "",
                "  1.  Vultr      remove   volume: data1 (40 GB, performance)",
                "  2.  1Password  remove   volume: data1",
                "",
                "  Deleted: volume data1 (40 GB, performance) and all data on it. This cannot",
                "  be undone.",
                "",
                "  Writes to 1Password: 0",
                "  Deletes from 1Password: 1",
            ],
            "Type data1 to delete the volume and all data on it: _   Esc cancel"
        )
    );
}

#[test]
fn each_letter_is_typed_into_the_volume_name_and_a_wrong_name_is_asked_again() {
    let table = [
        (
            "y",
            "  Type data1 to delete the volume and all data on it: y_   Esc cancel",
        ),
        (
            "P",
            "  Type data1 to delete the volume and all data on it: P_   Esc cancel",
        ),
        (
            "wrong\n",
            "  That is not the name; type it again: _   Esc cancel",
        ),
    ];
    for (typed, bar) in table {
        let mut screen = destroy_review();

        for letter in typed.chars() {
            let event = match letter {
                '\n' => key(KeyCode::Enter),
                _ => press(letter),
            };
            assert!(is_stay(screen.key(event)), "{typed:?}");
        }

        assert_eq!(rows(&screen, 80, 24)[23], bar, "{typed:?}");
    }
}

#[test]
fn the_volume_name_typed_runs_the_destroy_of_the_plan_shown() {
    let mut screen = destroy_review();
    type_text(&mut screen, "data1");

    let step = screen.key(key(KeyCode::Enter));

    assert!(
        matches!(&step, Step::RunVolume(asked, plan) if *asked == destroy_data1() && *plan == destroy_plan()),
        "{step:?}"
    );
}

#[test]
fn esc_on_a_volume_destroy_goes_back_to_home_with_the_mark_on_the_volume() {
    let mut screen = destroy_review();

    let step = screen.key(key(KeyCode::Esc));

    assert!(is_stay(step));
    assert_eq!(screen.selected(), Some(Selected::Volume(name("data1"))));
}

#[test]
fn help_on_a_volume_destroy_says_the_volume_s_name_does_the_plan() {
    let mut screen = destroy_review();

    screen.key(press('?'));

    let shown = text(&screen);
    assert!(
        shown.contains("  Enter        do the plan: the volume's name\n"),
        "{shown}"
    );
}

#[test]
fn a_volume_name_of_the_longest_length_typed_with_one_letter_more_is_refused() {
    let longest = "abcdefghijklmnopqrstuvwxyz012345";
    let mut home = harbor();
    (home.volumes).push(volume(longest, 40, Performance, None));
    let mut screen = on_data1(home);
    screen.key(key(KeyCode::Down));
    screen.key(key(KeyCode::Down));
    screen.key(press('D'));
    screen.on(Msg::Planned(Ok(destroy_plan())));
    type_text(&mut screen, &format!("{longest}x"));

    let step = screen.key(key(KeyCode::Enter));

    assert!(is_stay(step));
    assert_eq!(
        rows(&screen, 80, 24)[23],
        "  That is not the name; type it again: _   Esc cancel"
    );
}

#[test]
fn a_volume_destroy_with_no_plan_goes_back_to_home_saying_why() {
    let mut screen = on_data1(harbor());
    screen.key(press('D'));
    screen.on(Msg::Planned(Err(Error::failure(
        "1Password is not answering",
    ))));
    let shown = text(&screen);
    assert!(shown.contains("> data1"), "{shown}");
    assert!(
        shown.contains("  The plan could not be made: 1Password is not answering"),
        "{shown}"
    );
}
