//! `server restart`: its plan, that it is refused while the server updates itself or another run
//! is at work there, and that it ends once the server answers after a new start.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::time::Duration;

use app_rig::{Apps, row};
use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step, Verb};
use drydock_core::error::Error;
use engine_rig::system::PINNED;
use engine_rig::{orchard_name, story, what_failed};

fn restart() -> Action {
    Action::Restart {
        name: orchard_name(),
    }
}

// The plan and the run, whose wait for the new start lasts `window`.
fn go(apps: &Apps, window: Duration) -> (Plan, Vec<Event>, Result<Ending, Error>) {
    let mut engine = apps.engine();
    engine.join_window = window;
    let plan = engine.plan(&restart()).unwrap();
    let mut events = Vec::new();
    let ended = engine.run(&restart(), &plan, &mut |event| events.push(event), &|| {
        false
    });
    (plan, events, ended)
}

#[test]
fn a_restart_ends_once_the_server_answers_after_a_new_start() {
    let apps = Apps::new();
    apps.world
        .set("restart-due", r#"["libc6","linux-image-7.0.0-10-generic"]"#);
    // It still answers while it goes down, then not, then as the new start.
    apps.world.set("after-reboot", "same\noffline\nnew\n");

    let (plan, events, ended) = go(&apps, Duration::from_secs(60));

    assert_eq!(ended, Ok(Ending::Done), "{}", what_failed(&events));
    assert_eq!(plan.title, "Restart server orchard");
    assert_eq!(
        plan.steps,
        [
            Step {
                footnote: Some("asked for by libc6, linux-image-7.0.0-10-generic".to_owned()),
                ..row(
                    Account::Server,
                    Verb::Restart,
                    "the machine: its apps go down for a moment",
                    None
                )
            },
            row(Account::Server, Verb::Wait, "answers after its start", None),
        ]
    );
    assert_eq!(apps.world.recorded("system-calls"), "reboot\n");
    assert_eq!(
        apps.world.recorded("coming-back"),
        "new\n",
        "every look but the last"
    );
}

#[test]
fn a_restart_is_refused_while_the_server_updates_itself() {
    let apps = Apps::new();
    apps.world.set("under-way", PINNED);
    apps.world.set("going", "updating preparing\n");

    let refused = apps.plan(&restart()).0.unwrap_err();

    assert_eq!(
        refused.message,
        "orchard is updating itself: drydock server update orchard follows that to its end; restart it then"
    );
    assert_eq!(apps.world.recorded("system-calls"), "");
}

#[test]
fn a_restart_that_finds_another_run_at_work_on_the_server_does_nothing() {
    let apps = Apps::new();
    apps.world.set("lock-taken", "");

    let (_, events, ended) = go(&apps, Duration::ZERO);

    assert_eq!(ended, Ok(Ending::Failed));
    assert_eq!(
        what_failed(&events),
        "another run on the server is still working: run the same command again when it ends"
    );
    assert_eq!(apps.world.recorded("system-calls"), "");
}

#[test]
fn a_server_that_does_not_come_back_or_never_went_fails_the_wait() {
    // (what every look finds, what the run says)
    let rows = [
        (
            "offline\n",
            "No response from orchard. Check it is online, then run again",
        ),
        (
            "same\n",
            "the server answers, and has not started again: look at it in Vultr's console, then run the same command again",
        ),
    ];
    for (looks, said) in rows {
        let apps = Apps::new();
        apps.world.set("after-reboot", looks);

        let (_, events, _) = go(&apps, Duration::ZERO);

        assert_eq!(story(&events), "start 0, done 0, start 1, failed 1, Failed");
        assert_eq!(what_failed(&events), said);
    }
}
