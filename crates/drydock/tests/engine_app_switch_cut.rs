//! A change of an app's addresses cut off anywhere: the record names every address that still
//! answers, and the same command ends the change. Over the stand-in vault and a small world that
//! remembers the addresses it was given (`app_rig::switching`).

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::thread;

use app_rig::Apps;
use app_rig::switching::{At, CHANGES, switch_web, web_is};
use app_rig::{stop_from, story};
use drydock::engine::event::Ending;
use engine_rig::{World, what_failed};

// Places in `CHANGES`.
const PRIVATE_TO_PUBLIC: usize = 0;
const PUBLIC_TO_PRIVATE: usize = 1;
const ANOTHER_DOMAIN: usize = 6;

const KILLED_RUN: &str = "the_switch_that_the_kill_test_starts";

fn is_finished_by_the_same_command(apps: &Apps, to: At, case: &str) {
    apps.claims_all_that_is_up(case);
    let again = apps.add(&switch_web(to));
    assert_eq!(
        again.ending(),
        Ending::Done,
        "{case}: {}",
        what_failed(&again.events)
    );
    apps.is_settled(to, case);
}

// Each change, all at once. A second public app beside it keeps the tunnel up, which matters where
// a host goes: one change of each kind is made with one beside it too.
fn for_each_change(check: impl Fn(&str, At, At, bool) + Sync) {
    thread::scope(|scope| {
        for (change, from, to) in CHANGES {
            let host_goes = [PUBLIC_TO_PRIVATE, ANOTHER_DOMAIN]
                .iter()
                .any(|at| CHANGES[*at].0 == change);
            for shop in [false, true].into_iter().filter(|shop| !shop || host_goes) {
                let check = &check;
                scope.spawn(move || check(&format!("{change}, shop {shop}"), from, to, shop));
            }
        }
    });
}

#[test]
fn a_switch_killed_before_any_change_it_makes_claims_what_is_up_and_is_finished() {
    for_each_change(|change, from, to, shop| {
        for n in 1.. {
            let apps = web_is(from, shop);
            let words = (CHANGES.iter())
                .position(|(_, f, t)| (*f, *t) == (from, to))
                .unwrap()
                .to_string();
            let killed = (apps.world).kill_a_volume_run_at_its_change(KILLED_RUN, &words, n);
            if !killed {
                apps.is_settled(to, change);
                // The record before and after, and an apply with its state between them.
                assert!(n > 3, "{change}: the run made {} changes", n - 1);
                break;
            }
            is_finished_by_the_same_command(&apps, to, &format!("{change}, killed at {n}"));
        }
    });
}

#[test]
fn a_switch_whose_apply_did_half_claims_what_is_up_and_is_finished() {
    for_each_change(|change, from, to, shop| {
        for half in ["creates", "deletes"] {
            let case = format!("{change}, only the {half}");
            let apps = web_is(from, shop);
            apps.world.set("half-applied", half);

            let went = apps.add(&switch_web(to));
            apps.world.unset("half-applied");

            assert_eq!(went.ending(), Ending::Failed, "{case}");
            is_finished_by_the_same_command(&apps, to, &case);
        }
    });
}

#[test]
fn a_switch_stopped_at_any_step_claims_what_is_up_and_is_finished() {
    // Which steps there are to stop after differs in these: a connector, two addresses, a host
    // moved.
    let changes = [PUBLIC_TO_PRIVATE, PRIVATE_TO_PUBLIC, ANOTHER_DOMAIN];
    for (change, from, to) in changes.map(|change| CHANGES[change]) {
        for ask in 0.. {
            let apps = web_is(from, false);

            let went = apps.go(&switch_web(to), &stop_from(ask));

            if went.ending() == Ending::Done {
                apps.is_settled(to, change);
                break;
            }
            let case = format!("{change}, stopped: {}", story(&went.events));
            is_finished_by_the_same_command(&apps, to, &case);
        }
    }
}

// A person who thinks again after a cut is not held to the change that was cut.
#[test]
fn a_cut_switch_can_be_taken_back() {
    for_each_change(|change, from, to, shop| {
        let case = format!("back from {change}");
        let apps = web_is(from, shop);
        apps.world.set("half-applied", "deletes");
        assert_eq!(apps.add(&switch_web(to)).ending(), Ending::Failed, "{case}");
        apps.world.unset("half-applied");

        is_finished_by_the_same_command(&apps, from, &case);
    });
}

#[test]
#[ignore = "started, and killed, by the test above"]
fn the_switch_that_the_kill_test_starts() {
    World::run_app_for_the_test_that_kills_it(|change| {
        let (_, _, to) = CHANGES[change.parse::<usize>().unwrap()];
        switch_web(to)
    });
}
