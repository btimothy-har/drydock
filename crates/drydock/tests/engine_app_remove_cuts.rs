//! A remove whose addresses OpenTofu takes down, cut short or failed, is finished by running it
//! again: the stop is asked between its steps and never after the last, no address is taken down
//! twice, and a stopped connector is stopped again. Over the stand-in vault, `tofu`, `curl` and a
//! stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, Fault, KEY_TITLE, LANTERN, RECORD_LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, app, held_app,
    public_app, remove_app, remove_tally, stop_from, story, tally,
};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::Plan;

const CONNECTOR: &str = "Server remove tunnel connector";
const CLOUDFLARE: &str = "Cloudflare remove tunnel orchard, the route and DNS record lantern.example.test (add 0, change 0, destroy 3)";
const USER_LANTERN: &str = "Server remove user lantern";
const RECORD_OF_LANTERN: &str = "OnePassword record app lantern on orchard";
const USER_TALLY: &str = "Server remove user tally";
const RECORD_OF_TALLY: &str = "OnePassword record app tally on orchard";
const LEFT: &str = "OnePassword record server orchard, left by an earlier run";

// The server's plan and apply list both of the app's steps as removed.
const BOTH_REMOVED: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"removed"},{"step":"login","app":"tally","did":"removed"}],"notes":[],"failed":null}"#;

fn rows(plan: &Plan) -> Vec<String> {
    let shown =
        |s: &drydock::engine::plan::Step| format!("{:?} {} {}", s.account, s.verb, s.target);
    plan.steps.iter().map(shown).collect()
}

fn lantern_leaves() -> Apps {
    Apps::holding_public(&[("lantern", LANTERN)])
}

fn tally_with_both_steps() -> Apps {
    let apps = Apps::added();
    apps.server_says(BOTH_REMOVED);
    apps
}

// A remove cut at a point: what is given, what is done to cut it, the story of that run, and what
// finishing it takes. `knob` is set before the first run and unset before the second.
struct Cut {
    case: &'static str,
    world: fn() -> Apps,
    found: Vec<(&'static str, &'static str)>,
    action: Action,
    knob: Option<(&'static str, &'static str)>,
    fault: Option<Fault>,
    stop_from: usize,
    first: &'static str,
    // The rows of the plan the rerun is shown, the connector's stops and OpenTofu's applies of
    // both runs together.
    rerun: Vec<&'static str>,
    stops: usize,
    applies: usize,
}

fn all_three() -> Vec<(&'static str, &'static str)> {
    vec![
        (TUNNEL, "delete"),
        (ROUTE, "delete"),
        (RECORD_LANTERN, "delete"),
    ]
}

#[test]
fn a_remove_cut_at_each_step_is_finished_by_running_it_again() {
    let whole = vec![CONNECTOR, CLOUDFLARE, USER_LANTERN, RECORD_OF_LANTERN];
    let server_and_record = vec![USER_LANTERN, RECORD_OF_LANTERN];
    let purge = remove_tally(true);
    let cuts = [
        Cut {
            case: "a stop heard before the first step",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: None,
            fault: None,
            stop_from: 0,
            first: "prepare, Stopped",
            rerun: whole.clone(),
            stops: 1,
            applies: 1,
        },
        Cut {
            case: "a stop heard after the connector's stop",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 3, done 3, Stopped",
            rerun: whole.clone(),
            stops: 2,
            applies: 1,
        },
        Cut {
            case: "a stop heard after the tunnel is destroyed",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: None,
            fault: None,
            stop_from: 2,
            first: "prepare, start 0, done 0, start 1, done 1, start 3, done 3, Stopped",
            rerun: server_and_record.clone(),
            stops: 1,
            applies: 1,
        },
        Cut {
            case: "the connector cannot be stopped",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: Some(("fail-stop", "1")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, failed 0, start 3, done 3, Failed",
            rerun: whole.clone(),
            stops: 2,
            applies: 1,
        },
        Cut {
            case: "Cloudflare still sees the connector and refuses to delete the tunnel",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: Some(("apply-fails", "tunnel still connected (code 1022)")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, failed 1, start 3, done 3, Failed",
            rerun: whole.clone(),
            stops: 2,
            applies: 2,
        },
        Cut {
            case: "the run is cut once the tunnel is destroyed, before its state is stored",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: None,
            fault: Some(Fault::EntryWrite),
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, failed 1, start 3, done 3, Failed",
            rerun: vec![LEFT, USER_LANTERN, RECORD_OF_LANTERN],
            stops: 1,
            applies: 1,
        },
        Cut {
            case: "the server's call fails after the addresses are down",
            world: lantern_leaves,
            found: all_three(),
            action: remove_app("lantern", false),
            knob: Some(("server-fails", "user")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, done 1, start 2, failed 2, start 3, done 3, Failed",
            rerun: server_and_record,
            stops: 1,
            applies: 1,
        },
        Cut {
            case: "a stop heard after a Service is destroyed",
            world: Apps::added,
            found: vec![(SERVICE_TALLY, "delete")],
            action: remove_tally(false),
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 2, done 2, Stopped",
            rerun: vec![USER_TALLY, RECORD_OF_TALLY],
            stops: 0,
            applies: 1,
        },
        Cut {
            case: "a purge stopped after the Service is destroyed",
            world: tally_with_both_steps,
            found: vec![(SERVICE_TALLY, "delete")],
            action: purge,
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 5, done 5, Stopped",
            rerun: vec![
                USER_TALLY,
                "Server remove login tally",
                "Server remove purge tally: its home and its id",
                "OnePassword remove login key pair of tally",
                RECORD_OF_TALLY,
            ],
            stops: 0,
            applies: 1,
        },
    ];
    for cut in cuts {
        let case = cut.case;
        let apps = (cut.world)();
        apps.finds(&cut.found);
        cut.knob.iter().for_each(|(k, v)| apps.world.set(k, v));
        cut.fault.iter().for_each(|fault| apps.fails(*fault));
        let name = match &cut.action {
            Action::RemoveApp { app, .. } => app.clone(),
            _ => unreachable!("a cut is of a remove"),
        };

        let cut_run = apps.go(&cut.action, &stop_from(cut.stop_from));
        let kept = apps.record().apps.contains_key(&name);
        cut.knob.iter().for_each(|(k, _)| apps.world.unset(k));
        let shown = apps.plan(&cut.action).0.unwrap();
        let again = apps.add(&cut.action);

        assert_eq!(story(&cut_run.events), cut.first, "{case}");
        assert!(kept, "{case}: the entry stays until the server is done");
        assert_eq!(rows(&shown), cut.rerun, "{case}");
        assert_eq!(again.ending(), Ending::Done, "{case}");
        let started = |rows: std::ops::Range<usize>| -> String {
            rows.map(|at| format!("start {at}, done {at}, ")).collect()
        };
        let all = cut.rerun.len();
        // A row left by an earlier run is stored before the run is prepared.
        let finished = match cut.rerun[0] == LEFT {
            true => format!("{}prepare, {}Done", started(0..1), started(1..all)),
            false => format!("prepare, {}Done", started(0..all)),
        };
        assert_eq!(story(&again.events), finished, "{case}");
        assert!(!apps.record().apps.contains_key(&name), "{case}");
        let stops = apps.calls().iter().filter(|c| *c == "ssh stop").count();
        assert_eq!(
            (stops, apps.world.applies()),
            (cut.stops, cut.applies),
            "{case}"
        );
    }
}

#[test]
fn a_stop_heard_after_the_last_ask_of_a_remove_never_stops_it() {
    let apps = lantern_leaves();
    apps.finds(&all_three());

    let went = apps.go(&remove_app("lantern", false), &stop_from(3));

    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, Done"
    );
    assert!(!apps.record().apps.contains_key(&app("lantern")));
}

#[test]
fn an_add_of_an_app_after_its_remove_asks_for_the_approval_of_its_service_again() {
    let apps = Apps::added();
    apps.finds(&[(SERVICE_TALLY, "delete")]);
    assert_eq!(apps.add(&remove_tally(false)).ending(), Ending::Done);
    apps.finds(&[(SERVICE_TALLY, "create")]);

    let (planned, _) = apps.plan(&tally());

    let shown = rows(&planned.unwrap());
    assert_eq!(shown.len(), 7, "{shown:?}");
    assert_eq!(
        shown[1],
        r#"Tailscale create Service "tally" (add 1, change 0, destroy 0)"#
    );
    assert_eq!(
        shown[2],
        r#"Tailscale by hand approve orchard as host of Service "tally", unless the tailnet's policy approves it"#
    );
}

#[test]
fn a_purge_of_an_app_the_record_lacks_runs_no_opentofu_and_reads_no_cloudflare_item() {
    // The record holds a public app and the vault has no Cloudflare item: a read of it would
    // refuse the purge.
    let apps = Apps::holding(|record| {
        record
            .apps
            .insert(app("lantern"), public_app(LANTERN, true));
        record
            .apps
            .insert(app("sibling"), held_app(19090, Some("sibling"), false));
    });
    apps.world.put_item(KEY_TITLE, "drydock");

    let went = apps.add(&remove_tally(true));

    assert_eq!(went.ending(), Ending::Done);
    assert!(apps.world.recorded("tofu-args").is_empty());
    assert!(apps.record().apps.contains_key(&app("lantern")));
}
