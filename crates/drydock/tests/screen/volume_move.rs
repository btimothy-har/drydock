//! A move of a server's data from the row of its volume on Home: the volumes it offers, its plan,
//! how far the copy is and the end. All in 80 by 24, the smallest window that drydock draws in.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::screen::{Home, Msg, Screen, Step, VolumeRow};
use drydock_core::types::ServerName;
use drydock_core::types::VolumeKind::{Performance, Standard};

use super::home::volume;
use super::new_run::{done, finished, heard, note, started};
use super::new_server::plan_step;
use super::volumes::{harbor, name, on_data1};
use super::*;

// The form of a move of pgdata, which is on orchard, over a Home with `others` beside it.
fn move_form(others: Vec<VolumeRow>) -> Screen {
    let pgdata = volume("pgdata", 40, Performance, Some("orchard"));
    let mut screen = on_data1(Home {
        volumes: [vec![pgdata], others].concat(),
        ..harbor()
    });
    assert!(is_stay(screen.key(press('m'))));
    screen
}

fn move_pgdata() -> VolumeAction {
    VolumeAction::Move {
        name: name("pgdata"),
        to: name("bigger"),
    }
}

// The plan as the engine makes it.
fn move_plan() -> Plan {
    let orchard = ServerName::try_from("orchard".to_owned()).unwrap();
    let noted = |step: PlanStep, footnote: &str| PlanStep {
        footnote: Some(footnote.to_owned()),
        ..step
    };
    let row = |account, verb, target: &str| plan_step(account, verb, target, None);
    Plan {
        title: "Move /data of orchard from volume pgdata to volume bigger".to_owned(),
        steps: vec![
            row(
                Account::Server,
                Verb::Change,
                "setup: drydock's own, and whether volume bigger has room",
            )
            .on(&orchard),
            row(
                Account::OnePassword,
                Verb::Record,
                "server: orchard (/data is volume pgdata)",
            ),
            noted(
                row(
                    Account::Vultr,
                    Verb::Change,
                    "volume: bigger (attach to orchard)",
                ),
                "volume bigger has to be empty: one that was used before is refused",
            ),
            row(Account::OnePassword, Verb::Record, "volume: bigger"),
            noted(
                row(
                    Account::Server,
                    Verb::Change,
                    "/data: from volume pgdata to volume bigger",
                )
                .on(&orchard),
                "the apps run on during a first copy. Then they are stopped, and stay down until the rest is copied, both volumes are compared and the new one is at /data: the more data, the longer. After that only what starts with the server runs again",
            ),
            noted(
                row(
                    Account::Vultr,
                    Verb::Change,
                    "volume: pgdata (detach from orchard)",
                ),
                "volume pgdata keeps its data as it is at the switch, and goes on costing money until drydock storage destroy pgdata",
            ),
            row(Account::Vultr, Verb::Wait, "volume: pgdata to be free"),
            row(Account::OnePassword, Verb::Record, "volume: pgdata"),
            row(
                Account::OnePassword,
                Verb::Record,
                "server: orchard (/data is volume bigger)",
            ),
        ],
    }
}

fn review() -> Screen {
    let mut screen = move_form(vec![volume("bigger", 80, Performance, None)]);
    screen.key(key(KeyCode::Enter));
    screen.on(Msg::Planned(Ok(move_plan())));
    screen
}

fn used(name: &str) -> VolumeRow {
    VolumeRow {
        was_on: Some("orchard".to_owned()),
        ..volume(name, 80, Performance, None)
    }
}

#[test]
fn m_on_a_servers_volume_offers_a_volume_and_says_that_it_has_to_be_empty() {
    let screen = move_form(vec![volume("bigger", 80, Standard, None)]);

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ move volume", "pgdata"),
                &rule,
                "  From      pgdata (40 GB, performance, on orchard)",
                "  To        bigger (80 GB, standard, free)",
                "",
                "  The volume it goes to has to be new and empty: one that was used before is",
                "  refused.",
            ],
            "Space/←/→ pick   Enter review   Esc cancel"
        )
    );
}

#[test]
fn a_move_offers_the_free_volumes_of_the_region_the_never_used_first() {
    let elsewhere = VolumeRow {
        region: "ewr".to_owned(),
        ..volume("far", 80, Performance, None)
    };
    let others = vec![
        used("archive"),
        volume("bigger", 80, Performance, None),
        elsewhere,
        volume("logs", 80, Performance, Some("harbor")),
        volume("roomy", 90, Performance, None),
    ];
    let mut screen = move_form(others);

    let mut offered = Vec::new();
    for _ in 0..4 {
        offered.push(rows(&screen, 80, 24)[3].clone());
        screen.key(press(' '));
    }

    assert_eq!(
        offered,
        [
            "  To        bigger (80 GB, performance, free)",
            "  To        roomy (90 GB, performance, free)",
            "  To        archive (80 GB, performance, was on orchard)",
            "  To        bigger (80 GB, performance, free)",
        ]
    );
}

#[test]
fn a_move_that_was_cut_offers_the_volume_that_is_on_the_server_already_first() {
    let screen = move_form(vec![
        volume("another", 80, Performance, None),
        volume("bigger", 80, Performance, Some("orchard")),
    ]);

    assert_eq!(
        rows(&screen, 80, 24)[3],
        "  To        bigger (80 GB, performance, on orchard)"
    );
}

#[test]
fn with_no_volume_to_move_to_the_form_says_to_make_one_and_enter_does_nothing() {
    let mut screen = move_form(vec![]);

    let step = screen.key(key(KeyCode::Enter));

    assert!(is_stay(step));
    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ move volume", "pgdata"),
                &rule,
                "  From      pgdata (40 GB, performance, on orchard)",
                "  To        none",
                "",
                "  There is no free volume in sgp, the region of pgdata. Make one first, with n",
                "  on a row of the volumes: a new one, with room for all that is on this one.",
            ],
            "Esc cancel"
        )
    );
}

#[test]
fn m_on_a_free_volume_does_nothing() {
    let mut screen = on_data1(harbor());
    let before = text(&screen);

    screen.key(press('m'));

    assert_eq!(text(&screen), before);
}

#[test]
fn enter_plans_the_move_and_y_runs_it_once_the_whole_plan_was_on_screen() {
    let mut screen = move_form(vec![volume("bigger", 80, Performance, None)]);
    let planned = screen.key(key(KeyCode::Enter));
    screen.on(Msg::Planned(Ok(move_plan())));

    let too_early = screen.key(press('y'));
    screen.key(key(KeyCode::PageDown));
    let run = screen.key(press('y'));

    assert!(
        matches!(&planned, Step::PlanVolume(asked) if *asked == move_pgdata()),
        "{planned:?}"
    );
    assert!(is_stay(too_early));
    assert!(
        matches!(&run, Step::RunVolume(asked, plan) if *asked == move_pgdata() && *plan == move_plan()),
        "{run:?}"
    );
}

// The run of the move, up to where the server moves the data.
fn moving() -> Screen {
    let mut screen = review();
    screen.key(key(KeyCode::PageDown));
    screen.key(press('y'));
    heard(
        &mut screen,
        (0..4).flat_map(|step| [started(step), done(step)]),
    );
    screen.on(started(4));
    screen
}

#[test]
fn the_row_of_a_running_move_shows_how_far_the_copy_is() {
    let mut screen = moving();
    for line in ["copied 1.0 of 4.0 GB (25%)", "copied 3.0 of 4.0 GB (75%)"] {
        screen.on(Msg::Progress(Event::Output {
            step: 4,
            line: line.to_owned(),
        }));
    }

    assert_eq!(
        rows(&screen, 80, 24)[8..12],
        [
            "  … 5.  orchard    change   /data: from volume pgdata to volume bigger  †",
            "                            running, 0 s so far",
            "                            copied 3.0 of 4.0 GB (75%)",
            "  · 6.  Vultr      change   volume: pgdata (detach from orchard)  ‡",
        ]
    );
}

#[test]
fn a_move_that_ended_shows_its_last_rows_which_say_how_to_delete_the_old_volume() {
    let mut screen = moving();
    screen.on(done(4));
    heard(
        &mut screen,
        (5..9).flat_map(|step| [started(step), done(step)]),
    );
    screen.on(note("Kept: volume pgdata (40 GB, performance), now free. It goes on costing money until drydock storage destroy pgdata deletes it and all data on it."));
    screen.on(finished(Ending::Done));

    screen.on(Msg::Ran(Ok(harbor())));

    let shown = rows(&screen, 80, 24);
    assert!(
        shown[0].starts_with(" drydock ─ move volume ─ done"),
        "{}",
        shown[0]
    );
    assert_eq!(
        shown[17..22],
        [
            "  Done: 9 of 9 steps ran.",
            "",
            "  Kept: volume pgdata (40 GB, performance), now free. It goes on costing money",
            "  until drydock storage destroy pgdata deletes it and all data on it.",
            "  5 more above   Up/Down or j/k, PgUp/PgDn scroll",
        ]
    );

    screen.key(key(KeyCode::Up));

    assert!(rows(&screen, 80, 24)[21].starts_with("  4 more above, 1 more below"));
}
