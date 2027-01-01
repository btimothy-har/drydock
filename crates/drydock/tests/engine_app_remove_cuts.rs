//! A remove whose addresses OpenTofu takes down, cut short or failed, is finished by running it
//! again: the stop is asked between its steps and never after the last, no address is taken down
//! twice, and a stopped connector is stopped again. Over the stand-in vault, `tofu`, `curl` and a
//! stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::thread;

use app_rig::switching::{At, BOTH, PUBLIC, SHOP, WEB, web_is};
use app_rig::{
    Apps, Fault, KEY_TITLE, LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, add, app, held_app, public_app,
    remove_app, remove_tally, stop_from, story, tally,
};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::Plan;
use engine_rig::{World, what_failed};

const HOST: &str = "Cloudflare remove address: web.example.test (add 0, change 0, destroy 1)";
const CONNECTOR: &str = "Server remove tunnel: connector";
const TUNNEL_ROW: &str = "Cloudflare remove tunnel: orchard (add 0, change 0, destroy 2)";
const SERVER_WEB: &str = "Server remove app: web";
const RECORD_OF_WEB: &str = "OnePassword record app: web";
const SERVER_TALLY: &str = "Server remove app: tally";
const RECORD_OF_TALLY: &str = "OnePassword record app: tally";
const LEFT: &str = "OnePassword record server: orchard (left by an earlier run)";

const KILLED_RUN: &str = "the_remove_that_the_kill_tests_start";

// The server's plan and apply list both of the app's steps as removed.
const BOTH_REMOVED: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"removed"},{"step":"login","app":"tally","did":"removed"}],"notes":[],"failed":null}"#;

fn rows(plan: &Plan) -> Vec<String> {
    let shown =
        |s: &drydock::engine::plan::Step| format!("{:?} {} {}", s.account, s.verb, s.target);
    plan.steps.iter().map(shown).collect()
}

// `web`, the last public app.
fn web_leaves() -> Apps {
    web_is(PUBLIC, false)
}

fn tally_leaves() -> Apps {
    let apps = Apps::added();
    apps.finds(&[(SERVICE_TALLY, "delete")]);
    apps
}

fn tally_leaves_with_both_steps() -> Apps {
    let apps = tally_leaves();
    apps.server_says(BOTH_REMOVED);
    apps
}

// A remove cut at a point: its world, what is done to cut it, the story of that run, and what
// finishing it takes. `knob` is set before the first run and unset before the second.
struct Cut {
    case: &'static str,
    world: fn() -> Apps,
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

#[test]
fn a_remove_cut_at_each_step_is_finished_by_running_it_again() {
    let whole = vec![HOST, CONNECTOR, TUNNEL_ROW, SERVER_WEB, RECORD_OF_WEB];
    let host_down = vec![CONNECTOR, TUNNEL_ROW, SERVER_WEB, RECORD_OF_WEB];
    let server_and_record = vec![SERVER_WEB, RECORD_OF_WEB];
    let cuts = [
        Cut {
            case: "a stop heard before the first step",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: None,
            stop_from: 0,
            first: "prepare, Stopped",
            rerun: whole.clone(),
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "a stop heard after the host is down",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 4, done 4, Stopped",
            rerun: host_down.clone(),
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "a stop heard after the connector's stop",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: None,
            stop_from: 2,
            first: "prepare, start 0, done 0, start 1, done 1, start 4, done 4, Stopped",
            rerun: host_down.clone(),
            stops: 2,
            applies: 2,
        },
        Cut {
            case: "a stop heard after the tunnel is destroyed",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: None,
            stop_from: 3,
            first: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 4, done 4, Stopped",
            rerun: server_and_record.clone(),
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "the connector cannot be stopped",
            world: web_leaves,
            action: remove_app("web", false),
            knob: Some(("fail-stop", "1")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, failed 1, start 4, done 4, Failed",
            rerun: host_down.clone(),
            stops: 2,
            applies: 2,
        },
        Cut {
            case: "Cloudflare still sees the connector and refuses to delete the tunnel",
            world: web_leaves,
            action: remove_app("web", false),
            knob: Some(("stays-connected", "yes")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, done 1, start 2, failed 2, start 4, done 4, Failed",
            rerun: host_down.clone(),
            stops: 2,
            applies: 3,
        },
        Cut {
            case: "the run is cut once the host is down, before its state is stored",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: Some(Fault::EntryWrite),
            stop_from: 9,
            first: "prepare, start 0, failed 0, start 4, done 4, Failed",
            rerun: vec![LEFT, CONNECTOR, TUNNEL_ROW, SERVER_WEB, RECORD_OF_WEB],
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "the run is cut once the tunnel is destroyed, before its state is stored",
            world: web_leaves,
            action: remove_app("web", false),
            knob: None,
            fault: Some(Fault::KeyWrite),
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, done 1, start 2, failed 2, start 4, done 4, Failed",
            rerun: vec![LEFT, SERVER_WEB, RECORD_OF_WEB],
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "the server's call fails after the addresses are down",
            world: web_leaves,
            action: remove_app("web", false),
            knob: Some(("server-fails", "user")),
            fault: None,
            stop_from: 9,
            first: "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, failed 3, start 4, done 4, Failed",
            rerun: server_and_record,
            stops: 1,
            applies: 2,
        },
        Cut {
            case: "a stop heard after a Service is destroyed",
            world: tally_leaves,
            action: remove_tally(false),
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 2, done 2, Stopped",
            rerun: vec![SERVER_TALLY, RECORD_OF_TALLY],
            stops: 0,
            applies: 1,
        },
        Cut {
            case: "a purge stopped after the Service is destroyed",
            world: tally_leaves_with_both_steps,
            action: remove_tally(true),
            knob: None,
            fault: None,
            stop_from: 1,
            first: "prepare, start 0, done 0, start 4, done 4, Stopped",
            rerun: vec![
                SERVER_TALLY,
                "Server remove user and home: tally",
                "OnePassword remove ssh key: tally",
                RECORD_OF_TALLY,
            ],
            stops: 0,
            applies: 1,
        },
    ];
    for cut in cuts {
        let case = cut.case;
        let apps = (cut.world)();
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
    let apps = web_leaves();

    let went = apps.go(&remove_app("web", false), &stop_from(4));

    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, Done"
    );
    apps.is_without_web("no ask is left");
}

// The remove of `web` killed before each change it makes, in a world of its own each time, and
// then `check`. The worlds: where `web` is, and whether `shop`, another public app, is beside it.
fn for_each_kill(worlds: &[(At, bool)], check: impl Fn(&Apps, &str) + Sync) {
    thread::scope(|scope| {
        for &(from, shop) in worlds {
            let check = &check;
            scope.spawn(move || {
                for n in 1.. {
                    let apps = web_is(from, shop);
                    if !(apps.world).kill_a_volume_run_at_its_change(KILLED_RUN, "", n) {
                        apps.is_without_web("a remove that was not killed");
                        // Two applies with their states, the server's call and the record.
                        assert!(n > 6, "the run made {} changes", n - 1);
                        break;
                    }
                    check(&apps, &format!("{from:?}, shop {shop}, killed at {n}"));
                }
            });
        }
    });
}

fn is_finished_by_the_same_command(apps: &Apps, case: &str) {
    let again = apps.add(&remove_app("web", false));
    let why = || format!("{case}: {}", what_failed(&again.events));
    assert_eq!(again.ending(), Ending::Done, "{}", why());
    apps.is_without_web(case);
}

#[test]
fn a_remove_killed_before_any_change_it_makes_claims_what_is_up_and_is_finished() {
    let worlds = [(PUBLIC, false), (PUBLIC, true), (BOTH, false)];
    for_each_kill(&worlds, |apps, case| {
        apps.claims_all_that_is_up(case);
        is_finished_by_the_same_command(apps, case);
    });
}

// A host that the cut remove took down stays down and the add says so; one it had not got to
// answers as before.
fn an_add_brings_nothing_back(new: &Action) {
    for_each_kill(&[(PUBLIC, false), (PUBLIC, true)], |apps, case| {
        let answered = apps.answers(WEB);
        let was_up = apps.hosts_up().contains(WEB);
        assert_eq!(was_up, answered, "{case}: a host that is down and looks up");

        let added = apps.add(new);

        let why = || format!("{case}: {}", what_failed(&added.events));
        assert_eq!(added.ending(), Ending::Done, "{}", why());
        assert_eq!(apps.hosts_up().contains(WEB), answered, "{case}");
        assert_eq!(apps.answers(WEB), answered, "{case}");
        let note = added.plan.steps.last().unwrap().footnote.as_deref();
        let told = note.is_some_and(|note| {
            note.contains("web.example.test of app web is down and stays so")
                && note.contains("its remove was cut off, run that again")
        });
        assert_eq!(told, !answered, "{case}: {note:?}");
        is_finished_by_the_same_command(apps, case);
        assert!(apps.record().apps.contains_key(&app("new")), "{case}");
    });
}

#[test]
fn a_private_add_after_a_killed_remove_brings_no_host_back() {
    an_add_brings_nothing_back(&add("new", Some(18099), Some("new"), None));
}

#[test]
fn a_public_add_after_a_killed_remove_brings_no_host_back() {
    an_add_brings_nothing_back(&add("new", Some(18099), None, Some("new.example.test")));
}

// drydock 0.10.0 stopped the connector first and took all addresses down in one apply, which could
// fail with a part of them done.
#[test]
fn a_remove_that_drydock_0_10_0_cut_off_is_finished() {
    let record = |host| format!("cloudflare_dns_record.public[\"{host}\"]\t\n");
    let tunnel = |hosts: &str| format!("{TUNNEL}\t\n{ROUTE}\t{hosts}\n");
    let cases = [
        ("the connector stopped", false, tunnel(WEB) + &record(WEB)),
        ("the DNS record deleted", false, tunnel(WEB)),
        ("the route deleted too", false, format!("{TUNNEL}\t\n")),
        ("all of it deleted", false, String::new()),
        (
            "the route changed and the DNS record there",
            true,
            tunnel(SHOP) + &record(WEB) + &record(SHOP),
        ),
        (
            "the DNS record deleted and the route not changed",
            true,
            tunnel(&format!("{SHOP},{WEB}")) + &record(SHOP),
        ),
    ];
    for (case, shop, net) in cases {
        let apps = web_is(PUBLIC, shop);
        apps.world.set("net", &net);
        if !shop {
            apps.world.unset("connected");
        }

        is_finished_by_the_same_command(&apps, case);
    }
}

#[test]
#[ignore = "started, and killed, by the tests above"]
fn the_remove_that_the_kill_tests_start() {
    World::run_app_for_the_test_that_kills_it(|_| remove_app("web", false));
}

#[test]
fn an_add_of_an_app_after_its_remove_plans_its_service_again() {
    let apps = Apps::added();
    apps.finds(&[(SERVICE_TALLY, "delete")]);
    assert_eq!(apps.add(&remove_tally(false)).ending(), Ending::Done);
    apps.finds(&[(SERVICE_TALLY, "create")]);

    let (planned, _) = apps.plan(&tally());

    let shown = rows(&planned.unwrap());
    assert_eq!(shown.len(), 5, "{shown:?}");
    assert_eq!(
        shown[1],
        r#"Tailscale create private address: tally (add 1, change 0, destroy 0)"#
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
