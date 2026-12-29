//! An add that was cut short is finished by running it again: whatever cut it, however many
//! times, the app ends with one key pair, its entry with the key and its user on the server.
//! Over the stand-in vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Entry, Fault, Leaves, User, Went, stop_from, tally};
use drydock::engine::event::Ending;

#[derive(Clone, Copy)]
enum Run {
    Clean,
    Fault(Fault),
    ApplyFails,
    StopFrom(usize),
}

fn run(apps: &Apps, run: Run) -> Went {
    match run {
        Run::Clean => apps.add(&tally()),
        Run::Fault(fault) => {
            apps.fails(fault);
            apps.add(&tally())
        }
        Run::ApplyFails => {
            apps.apply_fails_at("user");
            let went = apps.add(&tally());
            apps.apply_stops_failing();
            went
        }
        Run::StopFrom(ask) => apps.go(&tally(), &stop_from(ask)),
    }
}

fn leaves(entry: Entry, items: usize, user: User) -> Leaves {
    Leaves { entry, items, user }
}

// What each run of an order ends as, `None` when `run` refused with an error, and what it
// leaves of the app.
type Order = Vec<(Run, Option<Ending>, Leaves)>;

fn finished() -> (Run, Option<Ending>, Leaves) {
    (
        Run::Clean,
        Some(Ending::Done),
        leaves(Entry::Key, 1, User::Active),
    )
}

#[test]
fn a_rerun_finishes_an_add_whatever_cut_the_runs_before_it_short() {
    use Run::{ApplyFails, Fault as Op, StopFrom};
    let failed = Some(Ending::Failed);
    let lookup = (
        Op(Fault::Lookup),
        failed,
        leaves(Entry::NoKey, 0, User::None),
    );
    let lost = (
        Op(Fault::KeyItemAnswerLost),
        failed,
        leaves(Entry::NoKey, 1, User::None),
    );
    let apply = (ApplyFails, failed, leaves(Entry::Key, 1, User::None));
    let stopped_after_the_key = (
        StopFrom(1),
        Some(Ending::Stopped),
        leaves(Entry::Key, 1, User::None),
    );
    let orders: Vec<(&str, Order)> = vec![
        ("the lookup of the key item fails", vec![lookup, finished()]),
        ("the creation of the key item fails", vec![lost, finished()]),
        ("the apply fails at user", vec![apply, finished()]),
        (
            "a stop is heard at the second ask",
            vec![stopped_after_the_key, finished()],
        ),
        (
            "the lookup, the creation and the apply fail in turn",
            vec![lookup, lost, apply, finished()],
        ),
        // The other orders the run can reach: a stop before the first step, a
        // first write that fails, the write of the entry with its key that fails, a stop and
        // then a failure after the key.
        (
            "a stop is heard before the first step",
            vec![
                (
                    StopFrom(0),
                    Some(Ending::Stopped),
                    leaves(Entry::None, 0, User::None),
                ),
                finished(),
            ],
        ),
        (
            "the first write of the entry fails",
            vec![
                (
                    Op(Fault::EntryWrite),
                    None,
                    leaves(Entry::None, 0, User::None),
                ),
                finished(),
            ],
        ),
        (
            "the write of the entry with its key fails",
            vec![
                (
                    Op(Fault::KeyWrite),
                    failed,
                    leaves(Entry::NoKey, 1, User::None),
                ),
                finished(),
            ],
        ),
        (
            "a stop is heard after the key and then the apply fails",
            vec![stopped_after_the_key, apply, finished()],
        ),
    ];
    for (given, runs) in orders {
        let apps = Apps::new();
        for (n, (what, ending, left)) in runs.into_iter().enumerate() {
            let went = run(&apps, what);

            assert_eq!(
                went.ended.as_ref().ok().copied(),
                ending,
                "{given}, run {n}"
            );
            assert_eq!(apps.leaves(), left, "{given}, run {n}");
        }
        assert_eq!(apps.creates(), 1, "{given}");
    }
}

struct Rerun {
    given: &'static str,
    first: fn(&Apps),
    calls: &'static [&'static str],
    op_calls: usize,
}

#[test]
fn a_rerun_writes_only_what_the_runs_before_it_did_not() {
    let rows = [
        Rerun {
            given: "the apply failed",
            first: |apps| {
                run(apps, Run::ApplyFails);
            },
            calls: &[
                "op list",
                "op get",
                "op other",
                "ssh-add",
                "ssh probe",
                "ssh plan",
                "ssh probe",
                "ssh apply",
            ],
            op_calls: 3,
        },
        Rerun {
            given: "the lookup of the key item failed",
            first: |apps| {
                run(apps, Run::Fault(Fault::Lookup));
            },
            calls: &[
                "op list",
                "op get",
                "op other",
                "ssh-add",
                "ssh probe",
                "ssh plan",
                "op list",
                "op create",
                "op get",
                "op edit",
                "ssh probe",
                "ssh apply",
            ],
            op_calls: 7,
        },
    ];
    for Rerun {
        given,
        first,
        calls,
        op_calls,
    } in rows
    {
        let apps = Apps::new();
        first(&apps);

        let went = apps.add(&tally());

        assert_eq!(went.ending(), Ending::Done, "{given}");
        assert_eq!(went.calls, calls, "{given}");
        assert_eq!(went.op_calls, op_calls, "{given}");
    }
}
