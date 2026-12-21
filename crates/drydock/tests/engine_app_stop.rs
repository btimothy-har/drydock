//! A person's stop (Ctrl-C) during an add: asked at the top of a step and nowhere else, so a stop
//! heard while the last step runs ends the add done. Over the stand-in vault and a stand-in
//! `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Entry, Leaves, User, held_app, only_reads, stop_from, story, tally};
use drydock::engine::event::Ending;

#[test]
fn a_stop_heard_before_the_first_step_leaves_everything_as_it_was() {
    let apps = Apps::new();
    let before = apps.record();

    let went = apps.go(&tally(), &stop_from(0));

    assert_eq!(story(&went.events), "prepare, Stopped");
    assert_eq!(went.ending(), Ending::Stopped);
    assert!(only_reads(&went.calls), "{:?}", went.calls);
    assert_eq!(apps.record(), before);
    assert_eq!(
        apps.leaves(),
        Leaves {
            entry: Entry::None,
            items: 0,
            user: User::None
        }
    );
}

struct Heard {
    given: &'static str,
    world: fn() -> Apps,
    from: usize,
    ending: Ending,
    story: &'static str,
    leaves: Leaves,
}

fn holding_its_key() -> Apps {
    Apps::holding(|record| {
        record
            .apps
            .insert(app_rig::app("tally"), held_app(18080, Some("tally"), true));
    })
}

#[test]
fn a_stop_is_asked_after_the_key_step_and_never_after_the_last_step() {
    let rows = [
        Heard {
            given: "a new entry, from the ask after the key step",
            world: Apps::new,
            from: 1,
            ending: Ending::Stopped,
            story: "prepare, start 0, done 0, start 4, done 4, Stopped",
            leaves: Leaves {
                entry: Entry::Key,
                items: 1,
                user: User::None,
            },
        },
        Heard {
            given: "a new entry, from an ask there is none of",
            world: Apps::new,
            from: 3,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, Done",
            leaves: Leaves {
                entry: Entry::Key,
                items: 1,
                user: User::Active,
            },
        },
        Heard {
            given: "an entry that holds its key, which has no ask after the key step",
            world: holding_its_key,
            from: 2,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, Done",
            leaves: Leaves {
                entry: Entry::Key,
                items: 0,
                user: User::Active,
            },
        },
    ];
    for Heard {
        given,
        world,
        from,
        ending,
        story: expected,
        leaves,
    } in rows
    {
        let apps = world();

        let went = apps.go(&tally(), &stop_from(from));

        assert_eq!(went.ending(), ending, "{given}");
        assert_eq!(story(&went.events), expected, "{given}");
        assert_eq!(apps.leaves(), leaves, "{given}");
        let applied = went.calls.contains(&"ssh apply".to_owned());
        assert_eq!(applied, ending == Ending::Done, "{given}");
    }
}
