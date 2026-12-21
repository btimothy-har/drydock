//! A person's stop (Ctrl-C) during a remove: asked at the top of a step and nowhere else, so a
//! stop heard while the last step runs ends the remove done. Over the stand-in vault and a
//! stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Entry, Leaves, User, only_reads, remove_tally, stop_from, story};
use drydock::engine::event::Ending;

// The server's plan and apply list both of the app's steps as removed, so a purge has the rows
// user, login, purge, key item and record.
const BOTH_REMOVED: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"removed"},{"step":"login","app":"tally","did":"removed"}],"notes":[],"failed":null}"#;

type Unstarted = (&'static str, fn() -> Apps, bool);

fn both_removed() -> Apps {
    let apps = Apps::added();
    apps.server_says(BOTH_REMOVED);
    apps
}

#[test]
fn a_stop_heard_before_the_first_step_of_a_remove_leaves_everything_as_it_was() {
    let rows: [Unstarted; 3] = [
        ("a remove", Apps::added, false),
        ("a purge", Apps::added, true),
        (
            "a purge of what the record lacks",
            Apps::holding_only_the_key_item,
            true,
        ),
    ];
    for (given, world, purge) in rows {
        let apps = world();
        let before = (apps.record(), apps.leaves());

        let went = apps.go(&remove_tally(purge), &stop_from(0));

        assert_eq!(story(&went.events), "prepare, Stopped", "{given}");
        assert_eq!(went.ending(), Ending::Stopped, "{given}");
        assert!(only_reads(&went.calls), "{given}: {:?}", went.calls);
        assert_eq!((apps.record(), apps.leaves()), before, "{given}");
    }
}

struct Heard {
    given: &'static str,
    world: fn() -> Apps,
    purge: bool,
    from: usize,
    ending: Ending,
    story: &'static str,
    left: Leaves,
}

#[test]
fn a_stop_is_asked_between_the_steps_of_a_purge_and_never_after_the_last_step() {
    let rows = [
        Heard {
            given: "a remove, from an ask there is none of",
            world: both_removed,
            purge: false,
            from: 1,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, Done",
            left: Leaves {
                entry: Entry::None,
                items: 1,
                user: User::Retired,
            },
        },
        Heard {
            given: "a purge, from the ask before the purge",
            world: both_removed,
            purge: true,
            from: 1,
            ending: Ending::Stopped,
            story: "prepare, start 0, done 0, start 1, done 1, start 4, done 4, Stopped",
            left: Leaves {
                entry: Entry::Key,
                items: 1,
                user: User::Retired,
            },
        },
        Heard {
            given: "a purge, from the ask before the key item is deleted",
            world: both_removed,
            purge: true,
            from: 2,
            ending: Ending::Stopped,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 4, done 4, Stopped",
            left: Leaves {
                entry: Entry::None,
                items: 1,
                user: User::Purged,
            },
        },
        Heard {
            given: "a purge, from an ask there is none of",
            world: both_removed,
            purge: true,
            from: 3,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, Done",
            left: Leaves {
                entry: Entry::None,
                items: 0,
                user: User::Purged,
            },
        },
        Heard {
            given: "a purge of what the record lacks, from an ask there is none of",
            world: Apps::holding_only_the_key_item,
            purge: true,
            from: 1,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, Done",
            left: Leaves {
                entry: Entry::None,
                items: 0,
                user: User::None,
            },
        },
    ];
    for Heard {
        given,
        world,
        purge,
        from,
        ending,
        story: expected,
        left,
    } in rows
    {
        let apps = world();

        let went = apps.go(&remove_tally(purge), &stop_from(from));

        assert_eq!(went.ending(), ending, "{given}");
        assert_eq!(story(&went.events), expected, "{given}");
        assert_eq!(apps.leaves(), left, "{given}");
    }
}
