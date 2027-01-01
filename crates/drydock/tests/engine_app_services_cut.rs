//! A change of an app's services cut off anywhere: the record names every address that still
//! answers, no other action brings back a host that is down, and the same command ends the change.
//! Over the stand-in vault and the small world of `app_rig::switching`.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::thread;

use app_rig::switching::{At, BOTH, PRIVATE, Service, change_web, web_has};
use app_rig::{Apps, add, remove_app};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use engine_rig::{World, what_failed};

const KILLED_RUN: &str = "the_change_that_the_kill_tests_start";

const UI_BOTH: At = (true, Some("web-ui.example.test"));
const UI: Service = ("ui", 18081, UI_BOTH);
const AIR: Service = ("air", 18082, PRIVATE);
const DOCS: Service = ("docs", 18080, (false, Some("web-docs.other.test")));

struct Change {
    what: &'static str,
    // Where the app's own address and its services are before, and after: nowhere when it goes.
    from: (At, &'static [Service]),
    to: Option<(At, &'static [Service])>,
    action: fn() -> Action,
}

const CHANGES: [Change; 7] = [
    Change {
        what: "a service added",
        from: (PRIVATE, &[AIR]),
        to: Some((PRIVATE, &[AIR, UI])),
        action: || change_web(None, &[("ui", Some((18081, UI_BOTH)))]),
    },
    Change {
        what: "a service switched to private",
        from: (BOTH, &[AIR, UI]),
        to: Some((BOTH, &[AIR, ("ui", 18081, PRIVATE)])),
        action: || change_web(None, &[("ui", Some((18081, PRIVATE)))]),
    },
    Change {
        what: "a service removed",
        from: (BOTH, &[AIR, UI]),
        to: Some((BOTH, &[AIR])),
        action: || change_web(None, &[("ui", None)]),
    },
    Change {
        what: "the last public service removed",
        from: (PRIVATE, &[AIR, UI]),
        to: Some((PRIVATE, &[AIR])),
        action: || change_web(None, &[("ui", None)]),
    },
    Change {
        what: "a service moved to another domain",
        from: (PRIVATE, &[AIR, UI]),
        to: Some((
            PRIVATE,
            &[AIR, ("ui", 18081, (true, Some("web-ui.other.test")))],
        )),
        action: || {
            let there = (true, Some("web-ui.other.test"));
            change_web(None, &[("ui", Some((18081, there)))])
        },
    },
    Change {
        what: "the app to private, one service removed and one added",
        from: (BOTH, &[AIR, UI]),
        to: Some((PRIVATE, &[AIR, DOCS])),
        action: || {
            let docs = Some((DOCS.1, DOCS.2));
            change_web(Some(PRIVATE), &[("ui", None), ("docs", docs)])
        },
    },
    Change {
        what: "the app removed",
        from: (BOTH, &[AIR, DOCS, UI]),
        to: None,
        action: || remove_app("web", false),
    },
];

fn is_settled(apps: &Apps, change: &Change, case: &str) {
    match change.to {
        Some((at, services)) => apps.is_settled_with(at, services, case),
        None => apps.is_without_web(case),
    }
}

fn is_done(apps: &Apps, action: &Action, case: &str) {
    let went = apps.add(action);
    let why = what_failed(&went.events);
    assert_eq!(went.ending(), Ending::Done, "{case}: {why}");
}

// Each change killed before each change it makes, in a world of its own each time, then `check`.
fn for_each_kill(check: impl Fn(&Apps, &Change, &str) + Sync) {
    thread::scope(|scope| {
        for (at, change) in CHANGES.iter().enumerate() {
            let check = &check;
            scope.spawn(move || {
                for n in 1.. {
                    let (own, services) = change.from;
                    let apps = web_has(own, services, false);
                    let words = at.to_string();
                    let killed =
                        (apps.world).kill_a_volume_run_at_its_change(KILLED_RUN, &words, n);
                    if !killed {
                        is_settled(&apps, change, change.what);
                        // At the least an apply, its state, the server's call and the record.
                        assert!(n > 4, "{}: {} changes", change.what, n - 1);
                        break;
                    }
                    check(&apps, change, &format!("{}, killed at {n}", change.what));
                }
            });
        }
    });
}

#[test]
fn a_change_killed_before_any_change_it_makes_claims_what_is_up_and_is_finished() {
    for_each_kill(|apps, change, case| {
        apps.claims_all_that_is_up(case);
        is_done(apps, &(change.action)(), case);
        is_settled(apps, change, case);
    });
}

// Another app is added, and then another service of `web` is set to what it is.
#[test]
fn no_other_action_brings_back_a_host_that_a_killed_change_took_down() {
    for_each_kill(|apps, change, case| {
        let up = apps.hosts_up();

        is_done(apps, &add("new", Some(18099), Some("new"), None), case);
        assert_eq!(apps.hosts_up(), up, "{case}: after an add");
        is_done(
            apps,
            &change_web(None, &[("air", Some((AIR.1, AIR.2)))]),
            case,
        );
        assert_eq!(
            apps.hosts_up(),
            up,
            "{case}: after another service's change"
        );

        apps.claims_all_that_is_up(case);
        is_done(apps, &(change.action)(), case);
        is_settled(apps, change, case);
    });
}

#[test]
#[ignore = "started, and killed, by the tests above"]
fn the_change_that_the_kill_tests_start() {
    World::run_app_for_the_test_that_kills_it(|at| {
        (CHANGES[at.parse::<usize>().unwrap()].action)()
    });
}
