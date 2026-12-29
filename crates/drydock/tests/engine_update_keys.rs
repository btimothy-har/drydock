//! `server update` for an app whose login key an older drydock kept in a note: it gets a pair that
//! 1Password makes, the server gets the public half, and only then does the note go. Over the
//! stand-in vault and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, KEY_TITLE, app, notes, remove_tally, row, stop_from};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Step, Verb};
use engine_rig::{orchard_name, what_failed};

fn update() -> Action {
    Action::Update {
        name: orchard_name(),
    }
}

// The rows about the key and the server's setup.
fn key_rows(plan: &Plan) -> Vec<Step> {
    (plan.steps.iter())
        .filter(|step| step.target.contains("ssh key") || step.target.contains("setup"))
        .cloned()
        .collect()
}

fn record_key(apps: &Apps) -> String {
    let key = apps.entry().unwrap().login_key.unwrap();
    key.as_str().to_owned()
}

// The key the server lets in is in an item, so that somebody has its private half.
fn opens(apps: &Apps) -> bool {
    let held = apps.server_key();
    apps.key_items().iter().any(|(_, public)| *public == held)
}

fn assert_replaced(apps: &Apps, case: &str) {
    let items = apps.key_items();
    let [(category, public)] = &items[..] else {
        panic!("{case}: {items:?}");
    };
    assert_eq!(category, "ssh", "{case}");
    assert_eq!(record_key(apps), *public, "{case}");
    assert_eq!(apps.server_key(), *public, "{case}");
}

#[test]
fn an_app_with_an_old_note_gets_a_new_pair_and_the_plan_says_so_before_the_yes() {
    let apps = Apps::with_an_old_note();
    let old = record_key(&apps);

    let went = apps.add(&update());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let password = |verb, target| row(Account::OnePassword, verb, target, None);
    assert_eq!(
        key_rows(&went.plan),
        [
            Step {
                footnote: Some("a new key for tally, which your ssh is offered; whatever uses the old one elsewhere, such as GitHub, needs the new one".to_owned()),
                ..password(Verb::Create, "ssh key: tally")
            },
            row(Account::Server, Verb::Change, "drydock's setup (ssh key: tally)", None),
            password(Verb::Remove, "old ssh key: tally"),
        ]
    );
    assert_replaced(&apps, "the first run");
    assert_ne!(record_key(&apps), old);
    let told = format!(
        "tally has a new login key, in the 1Password item \"{KEY_TITLE}\": give it to whatever used the old one, such as GitHub"
    );
    assert!(notes(&went.events).contains(&told));

    let again = apps.plan(&update()).0.unwrap();
    assert_eq!(key_rows(&again), []);
}

#[test]
fn an_update_stopped_at_any_point_leaves_a_key_that_opens_the_app_and_is_finished_by_the_next() {
    // The last stop comes after the last row, so that run is done.
    let mut ask = 0;
    loop {
        let case = format!("a stop at ask {ask}");
        let apps = Apps::with_an_old_note();

        let first = apps.go(&update(), &stop_from(ask));

        assert!(opens(&apps), "{case}");
        assert_eq!(apps.add(&update()).ending(), Ending::Done, "{case}");
        assert_replaced(&apps, &case);
        assert_eq!(apps.creates_of_ssh_keys(), 1, "{case}");
        if first.ending() == Ending::Done {
            break;
        }
        ask += 1;
    }
    assert!(ask > 3, "a stop is asked before each of the three rows");
}

#[test]
fn an_update_that_fails_at_any_step_keeps_the_note_and_is_finished_by_the_next() {
    // What fails, how, and what puts it right.
    type Knob = (&'static str, &'static str);
    let rows: [(&str, Knob); 6] = [
        (
            "the item is made and the answer is lost",
            ("fail-op-create", "0\nboom\n"),
        ),
        ("the item cannot be read", ("fail-op-get", "1\nboom\n")),
        (
            "the record cannot be written",
            ("fail-op-edit", "0\nboom\n"),
        ),
        ("the server's program fails", ("server-fails", "key")),
        (
            "the server does not answer the apply",
            ("fail-apply", "255"),
        ),
        (
            "the note cannot be deleted",
            ("fail-op-delete", "0\nboom\n"),
        ),
    ];
    for (case, (knob, value)) in rows {
        let apps = Apps::with_an_old_note();
        apps.world.set("err-apply", "no route");

        let first = apps.go_with_knob(&update(), knob, value);

        assert_eq!(first.ending(), Ending::Failed, "{case}");
        assert!(opens(&apps), "{case}");
        let note = |(category, _): &(String, String)| category == "secure note";
        assert!(apps.key_items().iter().any(note), "{case}");
        let again = apps.add(&update());
        assert_eq!(again.ending(), Ending::Done, "{case}");
        assert_replaced(&apps, case);
        assert_eq!(apps.creates_of_ssh_keys(), 1, "{case}");
    }
}

#[test]
fn a_server_that_already_has_the_new_key_has_only_the_note_left_to_remove() {
    let apps = Apps::with_an_old_note();
    apps.go_with_knob(&update(), "fail-op-delete", "0\nboom\n");

    let plan = apps.plan(&update()).0.unwrap();

    let left = row(
        Account::OnePassword,
        Verb::Remove,
        "old ssh key: tally",
        None,
    );
    assert_eq!(key_rows(&plan), [left]);
}

#[test]
fn an_app_added_again_keeps_the_key_of_its_old_note_until_an_update() {
    let apps = Apps::with_an_old_note();
    let old = record_key(&apps);
    assert_eq!(apps.add(&remove_tally(false)).ending(), Ending::Done);

    assert_eq!(apps.add(&app_rig::tally()).ending(), Ending::Done);

    assert_eq!(record_key(&apps), old);
    assert_eq!(apps.creates_of_ssh_keys(), 0);
}

#[test]
fn a_purge_deletes_the_old_note_and_the_new_item_beside_it() {
    let apps = Apps::with_an_old_note();
    apps.go_with_knob(&update(), "fail-op-delete", "0\nboom\n");
    assert_eq!(apps.key_items().len(), 2);

    assert_eq!(apps.add(&remove_tally(true)).ending(), Ending::Done);

    assert_eq!(apps.key_items(), []);
    assert!(!apps.record().apps.contains_key(&app("tally")));
}
