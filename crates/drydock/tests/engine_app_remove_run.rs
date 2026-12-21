//! What running a remove does and tells: the order of its effects, what each step that fails
//! leaves, a server without the build, and the purge of what only 1Password still holds. Over
//! the stand-in vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::cell::RefCell;

use app_rig::{
    Apps, Entry, Fault, INSTALL, KEY_TITLE, LEFT_ALONE, Leaves, User, keys_of, notes, purge_rows,
    record_row, remove_tally, row, story, tally,
};
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Step, Verb};

// The server's plan and apply list both of the app's steps as removed.
const BOTH_REMOVED: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"removed"},{"step":"login","app":"tally","did":"removed"}],"notes":[],"failed":null}"#;

// What every remove's run has made of its calls once the server is asked.
const SERVER_ASKED: [&str; 8] = [
    "op list",
    "op get",
    "op other",
    "ssh-add",
    "ssh probe",
    "ssh plan",
    "ssh probe",
    "ssh apply",
];

const TWO: &str = "prepare, start 0, done 0, start 1, done 1, Done";
const FOUR: &str =
    "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, Done";

fn left(entry: Entry, items: usize, user: User) -> Leaves {
    Leaves { entry, items, user }
}

fn failure(events: &[Event]) -> Option<&str> {
    events.iter().find_map(|event| match event {
        Event::StepFailed { message, .. } => Some(message.as_str()),
        _ => None,
    })
}

fn without_its_key_item() -> Apps {
    let apps = Apps::added();
    apps.world
        .by_hand(&["item", "delete", KEY_TITLE, "--vault", "drydock"]);
    apps
}

struct Order {
    given: &'static str,
    world: fn() -> Apps,
    purge: bool,
    story: &'static str,
    after_the_server: &'static [&'static str],
    op_calls: usize,
    left: Leaves,
}

#[test]
fn a_remove_asks_the_server_then_takes_the_entry_out_and_a_purge_then_deletes_the_key_item() {
    let rows = [
        Order {
            given: "no purge",
            world: Apps::added,
            purge: false,
            story: TWO,
            after_the_server: &["op edit"],
            op_calls: 4,
            left: left(Entry::None, 1, User::Retired),
        },
        Order {
            given: "no purge, and the engine has no op client",
            world: || Apps::added().without_op(),
            purge: false,
            story: TWO,
            after_the_server: &["op edit"],
            op_calls: 4,
            left: left(Entry::None, 1, User::Retired),
        },
        Order {
            given: "a purge and the key item held",
            world: Apps::added,
            purge: true,
            story: FOUR,
            after_the_server: &["ssh purge", "op edit", "op list", "op delete"],
            op_calls: 6,
            left: left(Entry::None, 0, User::Purged),
        },
        Order {
            given: "a purge and the key item absent",
            world: without_its_key_item,
            purge: true,
            story: FOUR,
            after_the_server: &["ssh purge", "op edit", "op list"],
            op_calls: 5,
            left: left(Entry::None, 0, User::Purged),
        },
    ];
    for Order {
        given,
        world,
        purge,
        story: expected,
        after_the_server,
        op_calls,
        left,
    } in rows
    {
        let apps = world();
        let outside = apps.outside_apps();

        let went = apps.add(&remove_tally(purge));

        assert_eq!(went.ending(), Ending::Done, "{given}");
        assert_eq!(story(&went.events), expected, "{given}");
        let calls: Vec<&str> = [&SERVER_ASKED[..], after_the_server].concat();
        assert_eq!(went.calls, calls, "{given}");
        assert_eq!(went.op_calls, op_calls, "{given}");
        assert!(keys_of(&apps.sent("apply")).is_empty(), "{given}");
        assert_eq!(apps.leaves(), left, "{given}");
        assert_eq!(apps.outside_apps(), outside, "{given}");
    }
}

struct Failing {
    given: &'static str,
    setup: fn(&Apps),
    purge: bool,
    ending: Ending,
    story: &'static str,
    message: Option<&'static str>,
    left: Leaves,
}

#[test]
fn a_step_of_a_remove_that_fails_ends_it_after_its_record_row_and_keeps_what_it_has_not_reached() {
    let rows = [
        Failing {
            given: "the apply fails at user, in a purge",
            setup: |apps| apps.apply_fails_at("user"),
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, failed 0, start 3, done 3, Failed",
            message: Some("useradd failed"),
            left: left(Entry::Key, 1, User::Active),
        },
        Failing {
            given: "the apply fails at the first of two server steps",
            setup: |apps| {
                apps.server_says(BOTH_REMOVED);
                apps.apply_fails_at("user");
            },
            purge: false,
            ending: Ending::Failed,
            story: "prepare, start 0, failed 0, start 2, done 2, Failed",
            message: Some("useradd failed"),
            left: left(Entry::Key, 1, User::Active),
        },
        Failing {
            given: "the apply lists both of two server steps",
            setup: |apps| apps.server_says(BOTH_REMOVED),
            purge: false,
            ending: Ending::Done,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, Done",
            message: None,
            left: left(Entry::None, 1, User::Retired),
        },
        Failing {
            given: "the purge fails with status 1",
            setup: |apps| apps.ssh_call_fails("purge", 1, "boom"),
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, done 0, start 1, failed 1, start 3, done 3, Failed",
            message: Some("the purge on the server failed (status 1): boom"),
            left: left(Entry::Key, 1, User::Retired),
        },
        Failing {
            given: "the purge call fails with status 255",
            setup: |apps| apps.ssh_call_fails("purge", 255, "boom"),
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, done 0, start 1, failed 1, start 3, done 3, Failed",
            message: Some("server unreachable (status 255): boom"),
            left: left(Entry::Key, 1, User::Retired),
        },
        Failing {
            given: "the entry cannot be taken out, with no purge",
            setup: |apps| apps.fails(Fault::EntryWrite),
            purge: false,
            ending: Ending::Failed,
            story: "prepare, start 0, done 0, start 1, failed 1, Failed",
            message: Some("op item edit failed: boom"),
            left: left(Entry::Key, 1, User::Retired),
        },
        Failing {
            given: "the entry cannot be taken out, in a purge",
            setup: |apps| apps.fails(Fault::EntryWrite),
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, done 0, start 1, done 1, start 3, failed 3, Failed",
            message: Some("op item edit failed: boom"),
            left: left(Entry::Key, 1, User::Purged),
        },
        Failing {
            given: "the key item cannot be deleted",
            setup: |apps| apps.fails(Fault::KeyItemDelete),
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, done 0, start 1, done 1, start 2, failed 2, start 3, done 3, Failed",
            message: Some("op item delete failed: boom"),
            left: left(Entry::None, 1, User::Purged),
        },
        Failing {
            given: "the key item cannot be deleted of an app the record lacks",
            setup: |apps| {
                apps.add(&remove_tally(false));
                apps.fails(Fault::KeyItemDelete);
            },
            purge: true,
            ending: Ending::Failed,
            story: "prepare, start 0, failed 0, Failed",
            message: Some("op item delete failed: boom"),
            left: left(Entry::None, 1, User::Retired),
        },
    ];
    for Failing {
        given,
        setup,
        purge,
        ending,
        story: expected,
        message,
        left,
    } in rows
    {
        let apps = Apps::added();
        setup(&apps);

        let went = apps.add(&remove_tally(purge));

        assert_eq!(went.ending(), ending, "{given}");
        assert_eq!(story(&went.events), expected, "{given}");
        assert_eq!(failure(&went.events), message, "{given}");
        assert_eq!(apps.leaves(), left, "{given}");
    }
}

struct Unbuilt {
    given: &'static str,
    setup: fn(&Apps),
    purge: bool,
    rows: fn() -> Vec<Step>,
    story: &'static str,
    effects: &'static [&'static str],
    left: Leaves,
}

fn install(target: &str) -> Step {
    Step {
        footnote: Some("a build of several minutes on a small server".to_owned()),
        ..row(Account::Server, Verb::Install, target, None)
    }
}

#[test]
fn a_remove_on_a_server_without_the_build_installs_it_first_and_then_retires_the_app() {
    let rows = [
        Unbuilt {
            given: "it never ran",
            setup: Apps::server_never_ran,
            purge: false,
            rows: || vec![install(INSTALL), record_row()],
            story: TWO,
            effects: &["ssh stage", "ssh build", "ssh apply"],
            left: left(Entry::None, 1, User::Retired),
        },
        Unbuilt {
            given: "it never ran, in a purge",
            setup: Apps::server_never_ran,
            purge: true,
            rows: || {
                let [purge, key] = purge_rows();
                vec![install(INSTALL), purge, key, record_row()]
            },
            story: FOUR,
            effects: &["ssh stage", "ssh build", "ssh apply", "ssh purge"],
            left: left(Entry::None, 0, User::Purged),
        },
        Unbuilt {
            given: "it holds another build",
            setup: Apps::server_holds_another_build,
            purge: false,
            rows: || vec![install(INSTALL), record_row()],
            story: TWO,
            effects: &["ssh stage", "ssh build", "ssh apply"],
            left: left(Entry::None, 1, User::Retired),
        },
    ];
    for Unbuilt {
        given,
        setup,
        purge,
        rows,
        story: expected,
        effects,
        left,
    } in rows
    {
        let apps = Apps::added();
        setup(&apps);

        let went = apps.add(&remove_tally(purge));

        assert_eq!(went.plan.steps, rows(), "{given}");
        assert_eq!(story(&went.events), expected, "{given}");
        let changes: Vec<&String> = went
            .calls
            .iter()
            .filter(|call| {
                ["ssh stage", "ssh build", "ssh apply", "ssh purge"].contains(&call.as_str())
            })
            .collect();
        assert_eq!(changes, effects, "{given}");
        assert_eq!(apps.leaves(), left, "{given}");
    }
}

#[test]
fn a_purge_of_what_the_record_lacks_deletes_the_key_item_while_the_run_holds_the_lock() {
    let apps = Apps::holding_only_the_key_item();
    let plan = apps.plan(&remove_tally(true)).0.unwrap();
    let (mark, counted) = (apps.calls().len(), apps.world.op_calls());
    let refused_while = RefCell::new(Vec::new());
    let mut events = Vec::new();

    let mut hear = |event: Event| {
        if matches!(event, Event::StepStarted { .. } | Event::StepDone { .. }) {
            refused_while
                .borrow_mut()
                .push(apps.world.workdir.lock().is_err());
        }
        events.push(event);
    };
    let ended = apps
        .engine()
        .run(&remove_tally(true), &plan, &mut hear, &|| false)
        .unwrap();

    assert_eq!(ended, Ending::Done);
    assert_eq!(story(&events), "prepare, start 0, done 0, Done");
    assert_eq!(refused_while.into_inner(), [true, true]);
    assert!(apps.world.workdir.lock().is_ok(), "the lock is let go");
    assert_eq!(
        apps.calls_after(mark),
        [
            "op list",
            "op get",
            "op other",
            "op get",
            "op list",
            "op delete"
        ]
    );
    assert_eq!(apps.world.op_calls() - counted, 6);
    assert_eq!(apps.leaves(), left(Entry::None, 0, User::None));
}

#[test]
fn a_purge_after_an_add_the_server_never_recorded_tells_what_the_server_says_of_the_account() {
    let rows: [(&str, &str, &[&str]); 2] = [
        ("the server holds no account", "", &[]),
        (
            "the server holds an account it has no record of",
            LEFT_ALONE,
            &[LEFT_ALONE],
        ),
    ];
    for (given, says, told) in rows {
        let apps = Apps::new();
        apps.apply_fails_at("user");
        assert_eq!(apps.add(&tally()).ending(), Ending::Failed);
        apps.apply_stops_failing();
        apps.world.set("purge-says", says);

        let went = apps.add(&remove_tally(true));

        let [purge, key] = purge_rows();
        assert_eq!(went.plan.steps, [purge, key, record_row()], "{given}");
        assert_eq!(
            story(&went.events),
            "prepare, start 0, done 0, start 1, done 1, start 2, done 2, Done",
            "{given}"
        );
        assert_eq!(notes(&went.events), told, "{given}");
        assert_eq!(apps.leaves(), left(Entry::None, 0, User::None), "{given}");
    }
}
