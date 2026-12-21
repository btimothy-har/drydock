//! The install of the server program that `server new` does after the login check: what it asks
//! the server, and what a build that fails leaves. Stand-ins for `tofu`, `ssh` and `curl`.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::{Ending, Event};
use drydock::server_tree;
use engine_rig::{World, story, what_failed};

#[test]
fn a_server_with_no_build_is_asked_which_it_holds_then_staged_and_built() {
    let world = World::in_memory();

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.recorded("install-calls"), "probe\nstage\nbuild\n");
}

#[test]
fn a_server_that_holds_this_trees_build_is_only_asked() {
    let world = World::in_memory();
    world.set("staged", server_tree::name().as_str());
    world.set("built", "");

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.recorded("install-calls"), "probe\n");
}

#[test]
fn a_failed_build_fails_the_install_step_and_the_run_still_records_the_server() {
    let world = World::in_memory();
    world.set("build-fails", "error: out of memory\n");

    let ran = world.go(&|| false);

    assert_eq!(
        story(&ran.events),
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, failed 3, start 4, done 4, Failed"
    );
    let said = what_failed(&ran.events);
    assert!(said.starts_with("the build on the server failed"), "{said}");
    assert!(said.contains("out of memory"), "{said}");
    assert!(
        !ran.events
            .iter()
            .any(|e| matches!(e, Event::Note { message } if message.starts_with("log in with"))),
        "{:?}",
        ran.events
    );
    assert!(world.host_key().is_some());
}

#[test]
fn a_run_again_after_a_failed_build_makes_no_machine_and_builds_again() {
    let world = World::in_memory();
    world.set("build-fails", "error: out of memory\n");
    world.go(&|| false);
    world.unset("build-fails");

    let rerun = world.go(&|| false);

    assert_eq!(rerun.ending, Ending::Done);
    assert_eq!(world.applies(), 1);
    assert_eq!(
        world.recorded("install-calls"),
        "probe\nstage\nbuild\nprobe\nstage\nbuild\n"
    );
}
