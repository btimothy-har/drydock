//! What adding an app to a server is planned as: the rows, the title, the calls the plan makes,
//! what the server is asked and what refuses an add. Over the stand-in vault and a stand-in
//! `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::time::Duration;

use app_rig::{
    Apps, Entry, Fault, Leaves, User, add, app, held_app, keys_of, only_reads, row, tally,
};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Step, Verb};
use drydock::model::App;
use serde_json::Value;

const UNDO: Option<&str> = Some("remove app tally from orchard, then purge its account and home");

fn title() -> String {
    "Add app tally to orchard (port 18080, private tally)".to_owned()
}

fn key_row(undo: Option<&str>) -> Step {
    let target = "ssh key: tally";
    row(Account::OnePassword, Verb::Create, target, undo)
}

fn record_row() -> Step {
    row(Account::OnePassword, Verb::Record, "app: tally", None)
}

fn wait_row(undo: Option<&str>) -> Step {
    row(
        Account::Tailscale,
        Verb::Wait,
        "answer from private address: tally",
        undo,
    )
}

fn server_row(verb: Verb, undo: Option<&str>) -> Step {
    row(Account::Server, verb, "app: tally", undo)
}

fn planned(apps: &Apps, action: &Action) -> Plan {
    apps.plan(action).0.unwrap()
}

#[test]
fn an_add_is_planned_as_the_key_the_servers_row_the_wait_and_the_record() {
    let apps = Apps::new();
    let before = apps.world.op_calls();

    let (plan, calls) = apps.plan(&tally());

    let plan = plan.unwrap();
    assert_eq!(plan.title, title());
    assert_eq!(
        plan.steps,
        [
            key_row(UNDO),
            server_row(Verb::Create, UNDO),
            wait_row(UNDO),
            record_row()
        ]
    );
    assert_eq!(
        calls,
        [
            "op list",
            "op get",
            "op other",
            "ssh-add",
            "ssh probe",
            "ssh plan"
        ]
    );
    assert_eq!(apps.world.op_calls() - before, 3);
}

struct Install {
    given: &'static str,
    server: fn(&Apps),
}

#[test]
fn a_server_without_this_build_is_planned_as_its_install() {
    let rows = [
        Install {
            given: "it never ran",
            server: Apps::server_never_ran,
        },
        Install {
            given: "it holds another build",
            server: Apps::server_holds_another_build,
        },
    ];
    for Install { given, server } in rows {
        let apps = Apps::new();
        server(&apps);

        let (plan, calls) = apps.plan(&tally());

        assert_eq!(
            plan.unwrap().steps,
            [
                key_row(UNDO),
                server_row(Verb::Create, UNDO),
                wait_row(UNDO),
                record_row()
            ],
            "{given}"
        );
        assert_eq!(
            calls,
            ["op list", "op get", "op other", "ssh-add", "ssh probe"],
            "{given}"
        );
    }
}

#[test]
fn an_add_that_is_done_is_planned_as_its_wait_and_the_record() {
    let apps = Apps::new();
    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    let plan = planned(&apps, &tally());

    assert_eq!(plan.title, title());
    assert_eq!(plan.steps, [wait_row(None), record_row()]);
}

struct Failure {
    given: &'static str,
    fail: fn(&Apps),
    makes_key: bool,
}

#[test]
fn an_add_that_failed_is_planned_again_as_what_is_left_of_it() {
    let failures = [
        Failure {
            given: "the lookup of the key item fails",
            fail: |apps| apps.fails(Fault::Lookup),
            makes_key: true,
        },
        Failure {
            given: "the creation of the key item fails",
            fail: |apps| apps.fails(Fault::KeyItemAnswerLost),
            makes_key: true,
        },
        Failure {
            given: "the server's apply fails at user",
            fail: |apps| apps.apply_fails_at("user"),
            makes_key: false,
        },
    ];
    for Failure {
        given,
        fail,
        makes_key,
    } in failures
    {
        let apps = Apps::new();
        fail(&apps);
        assert_eq!(apps.add(&tally()).ending(), Ending::Failed, "{given}");
        apps.apply_stops_failing();

        let plan = planned(&apps, &tally());

        let mut left = vec![server_row(Verb::Change, None), wait_row(None), record_row()];
        if makes_key {
            left.insert(0, key_row(None));
        }
        assert_eq!(plan.steps, left, "{given}");
    }
}

#[test]
fn the_server_is_asked_in_the_plan_only_for_apps_with_a_key_and_the_one_added() {
    let apps = Apps::with_sibling_and_lantern();

    planned(&apps, &tally());

    let sent = apps.sent("plan");
    assert_eq!(keys_of(&sent), ["lantern", "tally"]);
    let request: Value = serde_json::from_str(&sent).unwrap();
    assert!(
        request["apps"]["tally"]["login_key"]
            .as_str()
            .unwrap()
            .ends_with(" placeholder")
    );
}

#[test]
fn the_server_is_applied_only_the_apps_with_a_key_and_never_the_placeholder() {
    let apps = Apps::with_sibling_and_lantern();

    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    let sent = apps.sent("apply");
    assert_eq!(keys_of(&sent), ["lantern", "tally"]);
    assert!(!sent.contains("placeholder"));
}

#[test]
fn a_plan_the_server_cannot_finish_is_refused_with_what_it_says() {
    let apps = Apps::new();
    apps.server_says(r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"user","app":"tally","message":"no uid left"}}"#);

    let refused = apps.plan(&tally()).0.unwrap_err();

    assert_eq!(
        refused.message,
        "the server could not plan the change: no uid left"
    );
}

#[test]
fn a_plan_and_a_run_each_make_one_login_that_every_call_of_theirs_uses() {
    for (window, lifetime) in [(None, "1860"), (Some(10), "70")] {
        let apps = Apps::new();
        let mut engine = apps.engine();
        if let Some(seconds) = window {
            engine.app_window = Duration::from_secs(seconds);
        }

        let before = apps.calls().len();
        let plan = engine.plan(&tally()).unwrap();
        let planning = apps.calls_after(before);
        let before = apps.calls().len();
        engine.run(&tally(), &plan, &mut |_| (), &|| false).unwrap();
        let running = apps.calls_after(before);

        let adds = apps.ssh_add_calls();
        let agents = apps.ssh_agents();
        let (mut adds_left, mut agents_left) = (adds.as_slice(), agents.as_slice());
        for (what, calls) in [("plan", &planning), ("run", &running)] {
            let logins = calls.iter().filter(|call| *call == "ssh-add").count();
            assert_eq!(logins, 1, "{what}");
            let (login, rest) = adds_left.split_first().unwrap();
            adds_left = rest;
            assert!(
                login.starts_with(&format!("-t {lifetime} - socket=")),
                "{what}: {login}"
            );
            let socket = login.rsplit("socket=").next().unwrap();
            let ssh_calls = calls.iter().filter(|call| call.starts_with("ssh ")).count();
            let (used, rest) = agents_left.split_at(ssh_calls);
            agents_left = rest;
            assert!(used.iter().all(|agent| agent == socket), "{what}: {used:?}");
        }
    }
}

fn app_on(server: &str, name: &str) -> Action {
    Action::AddApp {
        server: server.to_owned().try_into().unwrap(),
        app: app(name),
        port: Some(18080u32.try_into().unwrap()),
        private: Some(name.to_owned().try_into().unwrap()),
        public: None,
    }
}

fn holding(name: &str, held: App) -> Apps {
    Apps::holding(|record| {
        record.apps.insert(app(name), held);
    })
}

struct Refusal {
    given: &'static str,
    world: fn() -> Apps,
    action: fn() -> Action,
    message: &'static str,
}

fn refusal(
    given: &'static str,
    world: fn() -> Apps,
    action: fn() -> Action,
    message: &'static str,
) -> Refusal {
    Refusal {
        given,
        world,
        action,
        message,
    }
}

#[test]
fn an_add_that_cannot_be_made_is_refused_alike_by_its_plan_and_its_run_and_changes_nothing() {
    let nothing: Plan = Plan {
        title: String::new(),
        steps: Vec::new(),
    };
    let refusals = [
        refusal(
            "the app is held with other values",
            || holding("tally", held_app(18081, Some("tally"), false)),
            tally,
            "tally already exists on orchard (port 18081, private tally): its port changes only when you remove it first",
        ),
        refusal(
            "the app is held with other addresses",
            || holding("tally", held_app(18080, Some("tally"), true)),
            || {
                add(
                    "tally",
                    Some(18080),
                    Some("tally"),
                    Some("tally.example.test"),
                )
            },
            "tally already exists on orchard (port 18080, private tally): to change its addresses, press a on its page, or run drydock app address orchard tally --private --public example.test",
        ),
        refusal(
            "the app is held and the add names no address",
            || holding("tally", held_app(18080, Some("tally"), true)),
            || add("tally", Some(18080), None, None),
            "tally already exists on orchard (port 18080, private tally): to change its addresses, press a on its page, or run drydock app address orchard tally with --private, --public <domain> or both",
        ),
        refusal(
            "the app is held with other addresses by an add that has not ended",
            || holding("tally", held_app(18080, Some("tally"), false)),
            || add("tally", Some(18080), None, Some("tally.example.test")),
            "tally already exists on orchard (port 18080, private tally): its add has not ended: run it again first, drydock app add orchard tally --port 18080 --private",
        ),
        refusal(
            "another app holds the port",
            || holding("other", held_app(18080, Some("other"), false)),
            tally,
            "apps other and tally both use port 18080",
        ),
        refusal(
            "another app holds the private name",
            || holding("other", held_app(18081, Some("tally"), false)),
            tally,
            "apps other and tally both use the private name tally",
        ),
        refusal(
            "the engine has no op client",
            || Apps::new().without_op(),
            tally,
            "this action needs 1Password: the engine was given no op client",
        ),
        refusal(
            "the host key is not recorded",
            || Apps::holding(|record| record.host_key = None),
            tally,
            "orchard has no entry with a recorded host key: run drydock server new orchard first",
        ),
        refusal(
            "the server has no row",
            Apps::new,
            || app_on("ghost", "tally"),
            "ghost has no entry with a recorded host key: run drydock server new ghost first",
        ),
        refusal(
            "the app has no name",
            Apps::new,
            || add("tally", Some(18080), None, None),
            "app tally has neither a private nor a public name",
        ),
        refusal(
            "the store holds no settings",
            || {
                let apps = Apps::new();
                apps.world
                    .by_hand(&["item", "delete", "settings", "--vault", "drydock"]);
                apps
            },
            tally,
            "1Password holds no settings yet: set drydock up first",
        ),
    ];
    for Refusal {
        given,
        world,
        action,
        message,
    } in refusals
    {
        let apps = world();
        let action = action();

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
fn a_plan_that_differs_from_the_one_shown_is_refused_before_anything_is_done() {
    let apps = Apps::new();
    let shown = planned(&apps, &tally());
    apps.server_says(r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"unchanged"}],"notes":[],"failed":null}"#);
    let mark = apps.calls().len();

    let refused = apps
        .engine()
        .run(&tally(), &shown, &mut |_| (), &|| false)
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
            items: 0,
            user: User::None
        }
    );
}

#[test]
fn a_plan_shown_before_a_killed_run_left_a_state_is_refused_before_anything_is_done() {
    let apps = Apps::new();
    let shown = planned(&apps, &tally());
    apps.world.leave_next_state();
    let mark = apps.calls().len();

    let refused = apps
        .engine()
        .run(&tally(), &shown, &mut |_| (), &|| false)
        .unwrap_err();

    assert_eq!(
        refused.message,
        "the plan changed since it was shown; nothing was done: open it again"
    );
    assert!(only_reads(&apps.calls_after(mark)));
}

#[test]
fn an_add_is_planned_with_what_a_killed_run_left_in_the_folder_stored_first() {
    let apps = Apps::new();
    apps.world.leave_next_state();

    let plan = planned(&apps, &tally());

    let stored_first = Step::left_behind(&[engine_rig::orchard_name()], false);
    assert_eq!(plan.steps[0], stored_first);
}
