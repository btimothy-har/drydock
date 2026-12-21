//! A remove that was cut short is finished by running it again: whatever cut it, however many
//! times, the app ends with no entry, no key item and a purged user, and no second key pair is
//! made. Over the stand-in vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Entry, Fault, Leaves, User, Went, remove_tally, stop_from, tally};
use drydock::engine::event::Ending;

#[derive(Clone, Copy)]
enum Run {
    Remove,
    Purge,
    Add,
    ApplyFails,
    PurgeFails,
    ItemDeleteFails,
    EntryRemovalFails,
    StopFrom(usize),
}

fn run(apps: &Apps, run: Run) -> Went {
    match run {
        Run::Remove => apps.add(&remove_tally(false)),
        Run::Purge => apps.add(&remove_tally(true)),
        Run::Add => apps.add(&tally()),
        Run::ApplyFails => {
            apps.apply_fails_at("user");
            let went = apps.add(&remove_tally(true));
            apps.apply_stops_failing();
            went
        }
        Run::PurgeFails => {
            apps.ssh_call_fails("purge", 1, "boom");
            let went = apps.add(&remove_tally(true));
            apps.world.unset("fail-purge");
            went
        }
        Run::ItemDeleteFails => {
            apps.fails(Fault::KeyItemDelete);
            apps.add(&remove_tally(true))
        }
        Run::EntryRemovalFails => {
            apps.fails(Fault::EntryWrite);
            apps.add(&remove_tally(true))
        }
        Run::StopFrom(ask) => apps.go(&remove_tally(true), &stop_from(ask)),
    }
}

fn left(entry: Entry, items: usize, user: User) -> Leaves {
    Leaves { entry, items, user }
}

// What each run of an order ends as and what it leaves of the app.
type Order = Vec<(Run, Ending, Leaves)>;

type Case = (&'static str, fn() -> Apps, Order);

fn purged() -> (Run, Ending, Leaves) {
    (Run::Purge, Ending::Done, left(Entry::None, 0, User::Purged))
}

#[test]
fn a_rerun_finishes_a_remove_whatever_cut_the_runs_before_it_short() {
    use Run::{Add, ApplyFails, EntryRemovalFails, ItemDeleteFails, PurgeFails, Remove, StopFrom};
    let (failed, stopped) = (Ending::Failed, Ending::Stopped);
    let applied = (ApplyFails, failed, left(Entry::Key, 1, User::Active));
    let purge_failed = (PurgeFails, failed, left(Entry::Key, 1, User::Retired));
    let deletion_failed = (ItemDeleteFails, failed, left(Entry::None, 1, User::Purged));
    let orders: Vec<Case> = vec![
        (
            "the apply fails at user",
            Apps::added,
            vec![applied, purged()],
        ),
        ("the purge fails", Apps::added, vec![purge_failed, purged()]),
        (
            "a stop is heard before the first step",
            Apps::added,
            vec![
                (StopFrom(0), stopped, left(Entry::Key, 1, User::Active)),
                purged(),
            ],
        ),
        (
            "a stop is heard before the purge",
            Apps::added,
            vec![
                (StopFrom(1), stopped, left(Entry::Key, 1, User::Retired)),
                purged(),
            ],
        ),
        (
            "a stop is heard before the key item is deleted",
            Apps::added,
            vec![
                (StopFrom(2), stopped, left(Entry::None, 1, User::Purged)),
                purged(),
            ],
        ),
        (
            "the entry cannot be taken out",
            Apps::added,
            vec![
                (EntryRemovalFails, failed, left(Entry::Key, 1, User::Purged)),
                purged(),
            ],
        ),
        (
            "the key item cannot be deleted",
            Apps::added,
            vec![deletion_failed, purged()],
        ),
        (
            "the key item cannot be deleted and the app is added again",
            Apps::added,
            vec![
                deletion_failed,
                (Add, Ending::Done, left(Entry::Key, 1, User::Active)),
            ],
        ),
        (
            "a remove is followed by a purge of what is left of the app",
            Apps::added,
            vec![
                (Remove, Ending::Done, left(Entry::None, 1, User::Retired)),
                (
                    Run::Purge,
                    Ending::Done,
                    left(Entry::None, 0, User::Retired),
                ),
            ],
        ),
        (
            "the apply, the purge and the key item's deletion fail in turn",
            Apps::added,
            vec![applied, purge_failed, deletion_failed, purged()],
        ),
        (
            "the key item cannot be deleted of an app the record lacks",
            Apps::holding_only_the_key_item,
            vec![
                (ItemDeleteFails, failed, left(Entry::None, 1, User::None)),
                (Run::Purge, Ending::Done, left(Entry::None, 0, User::None)),
            ],
        ),
    ];
    for (given, world, runs) in orders {
        let apps = world();
        let creates = apps.creates();
        for (n, (what, ending, left)) in runs.into_iter().enumerate() {
            let went = run(&apps, what);

            assert_eq!(went.ending(), ending, "{given}, run {n}");
            assert_eq!(apps.leaves(), left, "{given}, run {n}");
        }
        assert_eq!(apps.creates(), creates, "{given}");
    }
}
