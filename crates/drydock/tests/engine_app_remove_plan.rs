//! What removing an app from a server is planned as: the rows, the title, the calls the plan
//! makes, what the server is asked, and what refuses a removal or makes a shown plan stale. Over
//! the stand-in vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, Entry, KEY_TITLE, Leaves, NOT_DRYDOCKS, User, app, held_app, keys_of, only_reads,
    purge_rows, record_row, remove_tally, row, tally,
};
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Verb};

#[test]
fn a_remove_is_planned_as_the_servers_steps_the_purge_and_the_record_and_changes_nothing() {
    let user = || row(Account::Server, Verb::Remove, "user: tally", None);
    let [purge, key] = purge_rows();
    for (purging, rows) in [
        (false, vec![user(), record_row()]),
        (true, vec![user(), purge, key, record_row()]),
    ] {
        let apps = Apps::added();
        let before = apps.world.op_calls();

        let (plan, calls) = apps.plan(&remove_tally(purging));

        let plan = plan.unwrap();
        assert_eq!(
            plan.title, "Remove app tally from orchard",
            "purge: {purging}"
        );
        assert_eq!(plan.steps, rows, "purge: {purging}");
        assert_eq!(
            calls,
            [
                "op list",
                "op get",
                "op other",
                "ssh-add",
                "ssh probe",
                "ssh plan"
            ],
            "purge: {purging}"
        );
        assert_eq!(apps.world.op_calls() - before, 3, "purge: {purging}");
        assert!(apps.entry().is_some(), "purge: {purging}");
    }
}

#[test]
fn removing_an_app_whose_entry_holds_no_key_plans_no_key_to_make() {
    let [purge, key] = purge_rows();
    for (purging, rows) in [
        (false, vec![record_row()]),
        (true, vec![purge, key, record_row()]),
    ] {
        let apps = Apps::holding(|record| {
            record
                .apps
                .insert(app("tally"), held_app(18080, Some("tally"), false));
        });

        let plan = apps.plan(&remove_tally(purging)).0.unwrap();

        assert_eq!(plan.steps, rows, "purge: {purging}");
    }
}

#[test]
fn a_purge_of_an_app_the_record_lacks_is_planned_from_what_1password_holds() {
    let apps = Apps::holding_only_the_key_item();
    let before = apps.world.op_calls();

    let (plan, calls) = apps.plan(&remove_tally(true));

    let plan = plan.unwrap();
    assert_eq!(
        plan.title,
        "Finish removing app tally from orchard: what 1Password still holds; whatever of the app is left on the server is not touched"
    );
    let [_, key] = purge_rows();
    assert_eq!(plan.steps, [key]);
    assert_eq!(calls, ["op list", "op get", "op other", "op get"]);
    assert_eq!(apps.world.op_calls() - before, 4);
}

#[test]
fn a_remove_asks_the_server_only_for_the_apps_with_a_key_that_stay() {
    let apps = Apps::with_sibling_and_lantern();
    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    apps.add(&remove_tally(false));

    assert_eq!(keys_of(&apps.sent("plan")), ["lantern"]);
    assert_eq!(keys_of(&apps.sent("apply")), ["lantern"]);
}

struct Refusal {
    given: &'static str,
    world: fn() -> Apps,
    purge: bool,
    message: &'static str,
}

#[test]
fn a_remove_that_cannot_be_made_is_refused_alike_by_its_plan_and_its_run_and_changes_nothing() {
    let nothing = Plan {
        title: String::new(),
        steps: Vec::new(),
    };
    let refusals = [
        Refusal {
            given: "the engine has no op client and the app is held",
            world: || Apps::added().without_op(),
            purge: true,
            message: "this action needs 1Password: the engine was given no op client",
        },
        Refusal {
            given: "the record does not hold the app",
            world: Apps::new,
            purge: false,
            message: "tally is not on orchard",
        },
        Refusal {
            given: "neither the record nor 1Password holds the app",
            world: Apps::new,
            purge: true,
            message: "tally is not on orchard, and 1Password holds nothing of it",
        },
        Refusal {
            given: "1Password holds an item of the key's title that the owner made",
            world: || {
                let apps = Apps::new();
                apps.world.put_item(KEY_TITLE, "owner");
                apps
            },
            purge: true,
            message: NOT_DRYDOCKS,
        },
    ];
    for Refusal {
        given,
        world,
        purge,
        message,
    } in refusals
    {
        let apps = world();
        let action = remove_tally(purge);

        let (plan, planning) = apps.plan(&action);
        let mark = apps.calls().len();
        let run = apps.engine().run(&action, &nothing, &mut |_| (), &|| false);
        let running = apps.calls_after(mark);

        assert_eq!(plan.unwrap_err().message, message, "{given}: the plan");
        assert_eq!(run.unwrap_err().message, message, "{given}: the run");
        assert!(only_reads(&planning), "{given}: {planning:?}");
        assert!(only_reads(&running), "{given}: {running:?}");
    }
}

#[test]
fn a_plan_of_a_purge_shown_before_a_remove_is_refused_after_it_and_the_key_item_is_kept() {
    let apps = Apps::added();
    let shown = apps.plan(&remove_tally(true)).0.unwrap();
    assert_eq!(apps.add(&remove_tally(false)).ending(), Ending::Done);
    let mark = apps.calls().len();

    let refused = apps
        .engine()
        .run(&remove_tally(true), &shown, &mut |_| (), &|| false)
        .unwrap_err();

    assert_eq!(
        refused.message,
        "the plan changed since it was shown; nothing was done: open it again"
    );
    assert!(only_reads(&apps.calls_after(mark)));
    assert_eq!(
        apps.leaves(),
        Leaves {
            entry: Entry::None,
            items: 1,
            user: User::Retired
        }
    );
}
