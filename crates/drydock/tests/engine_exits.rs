//! Whether a server's folder is still there when an action of the engine ends, whichever way it
//! ends: it goes when it holds no state, or exactly the state the store holds, and stays for any
//! other. Each exit of `plan` and `run` is a row, for a server the store lacks and for one it
//! holds. Pinned where the folder is the point: a leftover refused for its lineage, bytes or not
//! being a state, and an OpenTofu still at work (engine_folder); a store that refuses the write
//! for a new server (engine_recovery); `drop`, `clear` and `write_through` of a `ServerDir`
//! (server_dir).

mod common;
mod engine_rig;
mod support;

use std::panic::{AssertUnwindSafe, catch_unwind};

use drydock::engine::Action;
use drydock::engine::event::Event;
use engine_rig::outputs::CREATING;
use engine_rig::{ONE_CHANGE, World, orchard, orchard_in, story};

type Way = fn(&World) -> String;
type Make = fn() -> World;

const DONE: &str = "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, Done";
const APPLY_FAILED: &str = "start 0, failed 0, start 5, done 5, Failed";
const STOPPED: &str = "start 0, done 0, start 5, done 5, Stopped";
const NEVER_JOINS: &str = "start 0, done 0, start 1, failed 1, start 5, done 5, Failed";
const NO_DEVICE: &str = r#"{"devices":[]}"#;

// A server the store holds, whose run changes nothing: it only waits, logs in, finds its build and
// records.
fn idle_server() -> World {
    let world = World::in_memory();
    world.go(&|| false);
    world
}

// A server the store holds, whose plan finds one change: its run applies, as a new one's does.
fn held_server() -> World {
    let world = idle_server();
    world.set("plan-summary", ONE_CHANGE);
    world
}

fn plan_said(world: &World, action: &Action) -> String {
    world
        .engine()
        .plan(action)
        .map_or_else(|e| e.message, |_| "planned".to_owned())
}

// The run, once the knobs are set.
fn run_with(world: &World, knobs: &[(&str, &str)]) -> String {
    for (knob, text) in knobs {
        world.set(knob, text);
    }
    story(&world.go(&|| false).events)
}

// The screen breaks at the first event `breaks` names.
fn run_whose_screen_panics(world: &World, breaks: fn(&Event) -> bool) -> String {
    let engine = world.engine();
    let plan = engine.plan(&orchard()).unwrap();
    let mut screen = |event: Event| {
        if breaks(&event) {
            panic!("the screen broke");
        }
    };
    let run = catch_unwind(AssertUnwindSafe(|| {
        engine.run(&orchard(), &plan, &mut screen, &|| false)
    }));
    run.map_or("panicked", |_| "ended").to_owned()
}

#[test]
fn a_folder_is_gone_however_an_action_ends_when_it_holds_no_state_or_the_one_the_store_holds() {
    // (what happened, what the action does, what it came to)
    let rows: [(&str, Way, &str); 12] = [
        ("a plan", |w| plan_said(w, &orchard()), "planned"),
        ("a run to its end", |w| run_with(w, &[]), DONE),
        (
            "a stop before the first step",
            |w| story(&w.go(&|| true).events),
            "Stopped",
        ),
        (
            "a stop while the first step runs",
            |w| story(&w.go_asking_during(0).events),
            STOPPED,
        ),
        (
            "a plan that is not the one shown",
            |w| w.run_a_changed_plan().0.message,
            "run the same command again",
        ),
        (
            "the lock held by another drydock",
            |w| {
                let _held = w.workdir.lock().unwrap();
                plan_said(w, &orchard())
            },
            "another drydock",
        ),
        (
            "a plan OpenTofu fails",
            |w| {
                w.plans_fail();
                plan_said(w, &orchard())
            },
            "tofu plan failed",
        ),
        (
            "a failing apply that wrote a state",
            |w| run_with(w, &[("apply-fails", "no")]),
            APPLY_FAILED,
        ),
        (
            "a failing apply that wrote none",
            |w| run_with(w, &[("apply-fails", "no"), ("apply-writes-nothing", "")]),
            APPLY_FAILED,
        ),
        (
            "a machine that never joins the tailnet",
            |w| run_with(w, &[("curl-out.devices", NO_DEVICE)]),
            NEVER_JOINS,
        ),
        (
            "a run that stores what a killed run left",
            |w| {
                w.leave_next_state();
                run_with(w, &[])
            },
            ", Done",
        ),
        (
            "a screen that breaks as the first step starts",
            |w| run_whose_screen_panics(w, |event| matches!(event, Event::StepStarted { step: 0 })),
            "panicked",
        ),
    ];

    for (kind, world) in [("new", World::in_memory as Make), ("held", held_server)] {
        for (case, way, said) in rows {
            let world = world();

            let came = way(&world);

            assert!(came.contains(said), "{kind}, {case}: {came}");
            assert!(!world.server_folder_exists(), "{kind}, {case}");
            assert_eq!(
                world.state_like_files(),
                Vec::<String>::new(),
                "{kind}, {case}"
            );
        }
    }
}

#[test]
fn a_folder_stays_when_it_holds_a_state_the_store_lacks() {
    // (what happened, whether the store refuses every write, what the action does, what it came to)
    let rows: [(&str, bool, Way, &str); 5] = [
        (
            "a store that refuses the state an apply wrote",
            true,
            |w| run_with(w, &[]),
            APPLY_FAILED,
        ),
        (
            "a store that refuses what a killed run left",
            true,
            |w| {
                w.leave_next_state();
                run_with(w, &[])
            },
            "start 0, failed 0, Failed",
        ),
        (
            "a panic once OpenTofu wrote the state",
            false,
            |w| {
                // The screen breaks as the apply reports, once OpenTofu has written the state
                // and the store does not hold it yet.
                w.apply_prints(CREATING);
                run_whose_screen_panics(w, |event| matches!(event, Event::Output { .. }))
            },
            "panicked",
        ),
        (
            "a plan made while a killed run's state lies there",
            false,
            |w| {
                w.leave_next_state();
                w.engine().plan(&orchard()).unwrap().steps[0].target.clone()
            },
            "left by an earlier run",
        ),
        (
            "the lock held by another drydock while it lies there",
            false,
            |w| {
                w.leave_next_state();
                let _held = w.workdir.lock().unwrap();
                plan_said(w, &orchard())
            },
            "another drydock",
        ),
    ];

    for (kind, world) in [("new", World::in_memory as Make), ("held", held_server)] {
        for (case, refusing, way, said) in rows {
            let world = world();
            let world = if refusing {
                world.refusing_writes("1Password said no")
            } else {
                world
            };

            let came = way(&world);

            assert!(came.contains(said), "{kind}, {case}: {came}");
            assert!(world.server_folder_exists(), "{kind}, {case}");
        }
    }
}

#[test]
fn a_refusal_or_a_failure_that_one_kind_of_server_meets_leaves_no_folder() {
    // (what happened, the world, what the action does, what it came to)
    let rows: [(&str, Make, Way, &str); 3] = [
        (
            "a server Vultr holds that no state names",
            World::in_memory,
            |w| {
                w.set(
                    "curl-out.instances",
                    r#"{"instances":[{"id":"i-7f3","label":"orchard"}]}"#,
                );
                plan_said(w, &orchard())
            },
            "Vultr already holds",
        ),
        (
            "a region that would change the held server",
            held_server,
            |w| {
                w.vultr_lists();
                plan_said(w, &orchard_in(Some("ewr"), None))
            },
            "already made in region sgp",
        ),
        (
            "a step that fails while the folder holds the state the store holds",
            idle_server,
            |w| run_with(w, &[("curl-out.devices", NO_DEVICE)]),
            "start 0, failed 0, start 4, done 4, Failed",
        ),
    ];

    for (case, world, way, said) in rows {
        let world = world();

        let came = way(&world);

        assert!(came.contains(said), "{case}: {came}");
        assert!(!world.server_folder_exists(), "{case}");
    }
}
