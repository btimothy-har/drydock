//! A `storage move` cut off on the Mac, and finished by the same command: stopped by the person at
//! each step, killed before each change it makes, and after an answer that was lost.

mod common;
mod engine_rig;
mod support;

use std::cell::Cell;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::thread;

use drydock::engine::event::{Ending, Event};
use engine_rig::moving::{bigger, in_a_move, move_data, ready_to_move, ready_to_move_in};
use engine_rig::volume::{data, orchard_on_its_instance, with_orchard};
use engine_rig::{World, story, what_failed};

const KILLED_RUN: &str = "the_move_that_the_kill_test_starts";

// The same command again ends the move: the new volume is recorded on the server and as its
// `/data`, the old one is free, and the server was asked to move once.
fn is_finished_by_the_same_command(world: &World, case: &str) {
    let rerun = world
        .volume(&move_data())
        .unwrap_or_else(|e| panic!("{case}: {}", e.message));

    assert_eq!(
        rerun.ending,
        Ending::Done,
        "{case}: {}",
        what_failed(&rerun.events)
    );
    is_moved(world, case);
}

fn is_moved(world: &World, case: &str) {
    let on = |record: drydock::model::VolumeFile| record.instance.map(|i| i.to_string());
    assert_eq!(on(world.record_of(&data())), None, "{case}");
    assert_eq!(
        on(world.record_of(&bigger())).as_deref(),
        Some("inst-orchard"),
        "{case}"
    );
    assert_eq!(world.at_data().unwrap().name, bigger(), "{case}");
    assert_eq!(
        world.recorded("move-starts"),
        "data sgp-0123456789abcd bigger sgp-bigger\n",
        "{case}"
    );
}

#[test]
fn a_move_stopped_at_any_step_is_finished_by_the_same_command() {
    let steps = 9;
    thread::scope(|scope| {
        for step in 0..steps {
            scope.spawn(move || stopped_in_step(step, steps));
        }
    });
}

fn stopped_in_step(step: usize, steps: usize) {
    let world = ready_to_move();
    let engine = world.engine();
    let plan = engine.plan_volume(&move_data()).unwrap();
    assert_eq!(plan.steps.len(), steps);
    let heard = Cell::new(false);
    let mut events = Vec::new();

    let ending = engine
        .run_volume(
            &move_data(),
            &plan,
            &mut |event| {
                if event == (Event::StepStarted { step }) {
                    heard.set(true);
                }
                events.push(event);
            },
            &|| heard.get(),
        )
        .unwrap();

    let case = format!("stopped in step {step}: {}", story(&events));
    // A stop heard in the last step has nothing left to stop.
    if step == steps - 1 {
        assert_eq!(ending, Ending::Done, "{case}");
        is_moved(&world, &case);
    } else {
        assert_eq!(ending, Ending::Stopped, "{case}");
        is_finished_by_the_same_command(&world, &case);
    }
}

#[test]
fn a_move_whose_answer_was_lost_or_whose_call_failed_is_finished_by_the_same_command() {
    let cases = [
        ("the attach fails at Vultr", "volume-apply-fails", 2),
        ("Vultr refuses the detach", "detach-fails", 5),
        ("the detach's answer is lost", "detach-unheard", 5),
    ];
    for (case, knob, step) in cases {
        let world = ready_to_move();
        world.set(knob, "");

        let ran = world.volume(&move_data()).unwrap();
        world.unset(knob);

        assert_eq!(ran.ending, Ending::Failed, "{case}");
        assert!(
            story(&ran.events).ends_with(&format!("failed {step}, Failed")),
            "{case}: {}",
            story(&ran.events)
        );
        is_finished_by_the_same_command(&world, case);
    }
}

#[test]
fn a_start_whose_answer_was_lost_is_not_sent_again_and_the_run_goes_on() {
    let world = ready_to_move();
    world.set("start-unheard", "");

    let ran = world.volume(&move_data()).unwrap();

    assert_eq!(ran.ending, Ending::Done, "{}", what_failed(&ran.events));
    is_moved(&world, "the start's answer is lost");
}

// An older drydock put its own server program there, which the move does not need to go on.
#[test]
fn a_move_whose_server_has_an_older_program_since_is_finished_by_the_same_command() {
    let world = in_a_move(with_orchard(), "moved\n");
    world.set("move-starts", "data sgp-0123456789abcd bigger sgp-bigger\n");
    world.set("knows-no-moves", "");
    world.unset("built");
    world.set(
        "server-says",
        r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"storage","message":"what is on volume data is out of date"}}"#,
    );

    is_finished_by_the_same_command(&world, "an older program on the server");
}

// OpenTofu has attached the new volume, and 1Password was not told: its record still says free.
#[test]
fn a_move_killed_between_the_attach_and_its_record_is_finished_by_the_same_command() {
    let world = ready_to_move_in(orchard_on_its_instance(World::over_vault()));
    world.kill_a_volume_run_in_its_1password_write(KILLED_RUN, "move");
    assert_eq!(world.record_of(&bigger()).instance, None);
    assert_eq!(world.recorded("vultr.vol-bigger"), "inst-orchard\n");

    is_finished_by_the_same_command(&world, "killed in the attach's record");
}

#[test]
fn a_move_killed_before_any_change_it_makes_is_finished_by_the_same_command() {
    let next = AtomicUsize::new(1);
    let last = AtomicUsize::new(usize::MAX);
    thread::scope(|scope| {
        for _ in 0..8 {
            scope.spawn(|| {
                loop {
                    let n = next.fetch_add(1, Ordering::SeqCst);
                    if n > last.load(Ordering::SeqCst) {
                        break;
                    }
                    let world = ready_to_move_in(orchard_on_its_instance(World::over_vault()));
                    if !world.kill_a_volume_run_at_its_change(KILLED_RUN, "move", n) {
                        last.fetch_min(n, Ordering::SeqCst);
                        is_moved(&world, "not killed");
                        break;
                    }
                    is_finished_by_the_same_command(&world, &format!("killed at change {n}"));
                }
            });
        }
    });
    // The server's apply and its start of the move; the attach, its refresh and the detach; the
    // wait's refresh; and in 1Password the server twice and each volume once, in one write or more.
    let changes = last.load(Ordering::SeqCst) - 1;
    assert!(changes >= 10, "the run made {changes} changes");
}

#[test]
#[ignore = "started, and killed, by the tests above"]
fn the_move_that_the_kill_test_starts() {
    World::run_volume_for_the_test_that_kills_it();
}
