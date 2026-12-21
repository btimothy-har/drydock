//! What an add makes of the app's addresses: the rows of its plan and the title, and the order
//! of its run. Over the stand-in vault, `tofu`, `curl` and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, Entry, Fault, RECORD_LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, User, add, held_app, lantern,
    notes, only_reads, story, tally,
};
use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::model::App;
use drydock::store::{StateFile, Write};
use engine_rig::destroy::CLOUDFLARE_TOKEN;
use engine_rig::{orchard_name, state_text, what_failed};

const CLOUDFLARE: [(&str, &str); 3] = [
    (TUNNEL, "create"),
    (ROUTE, "create"),
    (RECORD_LANTERN, "create"),
];
const LOOM: [(&str, &str); 4] = [
    (r#"tailscale_service.private["loom"]"#, "create"),
    (TUNNEL, "create"),
    (ROUTE, "create"),
    (
        r#"cloudflare_dns_record.public["loom.example.test"]"#,
        "create",
    ),
];
const STALE: &str = "the plan changed since it was shown; nothing was done: open it again";
const WAIT: &str = r#"Service "tally" answers"#;

fn loom() -> Action {
    add("loom", Some(18100), Some("loom"), Some("loom.example.test"))
}

// The server's program makes a user and a login for the app.
fn server_makes(apps: &Apps, app: &str) {
    let step = |name| format!(r#"{{"step":"{name}","app":"{app}","did":"created"}}"#);
    let steps = format!("{},{}", step("user"), step("login"));
    apps.server_says(&format!(
        r#"{{"version":1,"steps":[{steps}],"notes":[],"failed":null}}"#
    ));
}

// The rows of an add of `app`, with the rows the address makes before the server's and after.
fn rows(app: &str, before: &[&str], after: &[&str]) -> Vec<String> {
    let mut rows = vec![format!(
        "OnePassword create login key pair of {app} (private half in vault drydock)"
    )];
    rows.extend(before.iter().map(|row| row.to_string()));
    rows.extend([
        format!("Server create user {app}"),
        format!("Server create login {app}"),
    ]);
    rows.extend(after.iter().map(|row| row.to_string()));
    rows.push(format!("OnePassword record app {app} on orchard"));
    rows
}

#[test]
fn an_add_is_planned_with_the_rows_of_the_addresses_the_apply_makes() {
    let service = |name, verb, counts| format!(r#"Tailscale {verb} Service "{name}" ({counts})"#);
    let approve = |name| {
        format!(
            r#"Tailscale by hand approve orchard as host of Service "{name}", unless the tailnet's policy approves it"#
        )
    };
    let tally_title = "Add app tally to orchard (port 18080, private tally)";
    let cloudflare = |host, added| {
        format!(
            "Cloudflare create tunnel orchard, the route and DNS record {host} (add {added}, change 0, destroy 0)"
        )
    };
    let connector = "Server install tunnel connector";
    let wait = |name| format!(r#"Tailscale wait Service "{name}" answers"#);
    let loom = loom();
    let loom_found = LOOM.to_vec();
    let cases = [
        (
            "a private name",
            vec![(SERVICE_TALLY, "create")],
            tally(),
            tally_title,
            rows(
                "tally",
                &[
                    &service("tally", "create", "add 1, change 0, destroy 0"),
                    &approve("tally"),
                ],
                &[&wait("tally")],
            ),
        ),
        (
            "a Service that changes",
            vec![(SERVICE_TALLY, "update")],
            tally(),
            tally_title,
            rows(
                "tally",
                &[&service("tally", "change", "add 0, change 1, destroy 0")],
                &[&wait("tally")],
            ),
        ),
        (
            "a Service that is replaced",
            vec![(SERVICE_TALLY, "replace")],
            tally(),
            tally_title,
            rows(
                "tally",
                &[
                    &service("tally", "replace", "add 1, change 0, destroy 1"),
                    &approve("tally"),
                ],
                &[&wait("tally")],
            ),
        ),
        (
            "a public name",
            CLOUDFLARE.to_vec(),
            lantern(),
            "Add app lantern to orchard (port 18090, public lantern.example.test)",
            rows(
                "lantern",
                &[&cloudflare("lantern.example.test", 3)],
                &[connector],
            ),
        ),
        (
            "both names",
            loom_found,
            loom,
            "Add app loom to orchard (port 18100, private loom, public loom.example.test)",
            rows(
                "loom",
                &[
                    &service("loom", "create", "add 1, change 0, destroy 0"),
                    &cloudflare("loom.example.test", 3),
                    &approve("loom"),
                ],
                &[connector, &wait("loom")],
            ),
        ),
    ];
    for (case, found, action, title, want) in cases {
        let apps = Apps::new();
        apps.finds(&found);
        let Action::AddApp { app, .. } = &action else {
            unreachable!()
        };
        server_makes(&apps, app.as_str());

        let (plan, calls) = apps.plan(&action);

        let plan = plan.unwrap();
        let shown: Vec<String> = plan
            .steps
            .iter()
            .map(|s| format!("{:?} {} {}", s.account, s.verb, s.target))
            .collect();
        assert_eq!(shown, want, "{case}");
        assert_eq!(plan.title, title, "{case}");
        let undo = Some(format!(
            "remove app {app} from orchard, then purge its account and home"
        ));
        let (record, rest) = plan.steps.split_last().unwrap();
        assert!(
            record.undo.is_none() && rest.iter().all(|s| s.undo == undo),
            "{case}"
        );
        assert!(only_reads(&calls) && apps.world.applies() == 0, "{case}");
        assert!(!apps.world.recorded("tofu-args").contains("-out"), "{case}");
    }
}

#[test]
fn an_add_of_both_names_makes_them_in_one_apply() {
    let apps = Apps::new();
    apps.finds(&LOOM);
    server_makes(&apps, "loom");
    apps.world.set("apply-makes-token", "tok-9f2");

    let went = apps.add(&loom());

    assert_eq!(went.ending(), Ending::Done);
    assert_eq!(apps.world.applies(), 1);
}

#[test]
fn an_add_makes_its_address_first_then_the_server_does_its_part() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    let says = r#"{"@message":"Service tally: creation complete","type":"apply_complete"}"#;
    apps.world.set("tofu-says", &format!("{says}\n"));
    let (_, serial, _) = apps.outside_apps();

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done);
    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, by hand 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, Done"
    );
    assert_eq!(
        notes(&went.events)[0],
        r#"approve orchard as the host of Service "tally" in Tailscale's console, unless the tailnet's policy approves it automatically"#
    );
    let by_hand = went
        .events
        .iter()
        .position(|e| *e == Event::StepByHand { step: 2 });
    let after = &went.events[by_hand.unwrap() + 1..];
    assert!(matches!(&after[0], Event::Note { message } if message.starts_with("approve")));
    assert_eq!(after[1], Event::StepStarted { step: 3 });
    let told = Event::Output {
        step: 1,
        line: "Service tally: creation complete".to_owned(),
    };
    assert!(went.events.contains(&told));
    let apps_input =
        r#"TF_VAR_apps={"tally":{"port":18080,"private":"tally","public":null,"zone":null}}"#;
    assert!(apps.world.recorded("tofu-env").contains(apps_input));
    // The entry, the key, the apply, the state, and only then the server.
    assert_eq!(
        went.calls,
        [
            "op list",
            "op get",
            "op other",
            "ssh-add",
            "ssh probe",
            "ssh plan",
            "op edit",
            "op get",
            "op create",
            "op edit",
            "tofu apply",
            "op edit",
            "op other",
            "ssh probe",
            "ssh apply"
        ]
    );
    assert_eq!(apps.world.applies(), 1);
    assert_eq!(apps.outside_apps().1, serial + 1);
    assert!(!apps.world.server_folder_exists());
    assert!(!format!("{:?}{:?}", went.plan, went.events).contains("OpenTofu"));
}

#[test]
fn no_stop_is_asked_after_the_servers_call_of_an_add_with_no_wait() {
    let apps = Apps::new();
    apps.finds(&CLOUDFLARE);
    server_makes(&apps, "lantern");
    apps.world.set("apply-makes-token", "tok-9f2");

    let went = apps.go(&lantern(), &app_rig::stop_from(3));

    assert_eq!(went.ending(), Ending::Done);
}

#[test]
fn a_public_add_carries_the_tunnel_token_to_the_server_and_to_nothing_else() {
    let apps = Apps::new();
    apps.finds(&CLOUDFLARE);
    server_makes(&apps, "lantern");
    apps.world.set("apply-makes-token", "tok-9f2");

    let went = apps.add(&lantern());

    assert_eq!(went.ending(), Ending::Done);
    assert!(apps.sent("apply").contains(r#""tunnel_token":"tok-9f2""#));
    let tofu_and_server = |call: &&String| call.starts_with("tofu") || *call == "ssh apply";
    let order: Vec<_> = went.calls.iter().filter(tofu_and_server).collect();
    assert_eq!(
        order,
        ["tofu output", "tofu apply", "tofu output", "ssh apply"]
    );
    assert!(apps.world.recorded("tofu-env").contains(CLOUDFLARE_TOKEN));
    assert!(!apps.sent("plan").contains("tok-9f2"));
    let shown = format!(
        "{:?}{:?}{:?}{}{}",
        went.plan,
        went.events,
        apps.record(),
        apps.world.recorded("ssh-args"),
        apps.world.recorded("tofu-args")
    );
    assert!(
        !shown.contains("tok-9f2") && !shown.contains(CLOUDFLARE_TOKEN),
        "{shown}"
    );
    // The server and the state hold it all now, and nothing is left to do but the record.
    apps.server_says(r#"{"version":1,"steps":[],"notes":[],"failed":null}"#);
    assert_eq!(apps.plan(&lantern()).0.unwrap().steps.len(), 1);
}

#[test]
fn a_public_add_cut_before_its_server_call_is_finished_with_the_token_it_made() {
    // (the cut, what it sets, what mends it, the ask a stop is heard from, the applies of both
    // runs)
    type Cut = (&'static str, fn(&Apps), fn(&Apps), usize, usize);
    let cuts: [Cut; 4] = [
        ("a stop heard after the key", |_| (), |_| (), 1, 1),
        ("a stop heard after the apply", |_| (), |_| (), 2, 1),
        (
            "the apply fails",
            |apps| apps.world.set("apply-fails", "refused"),
            |apps| apps.world.unset("apply-fails"),
            9,
            2,
        ),
        (
            "a kill between the apply and the store",
            |apps| apps.fails(Fault::StateWrite),
            |_| (),
            9,
            1,
        ),
    ];
    for (cut, set, mend, stop_from, applies) in cuts {
        let apps = Apps::new();
        apps.finds(&CLOUDFLARE);
        server_makes(&apps, "lantern");
        apps.world.set("apply-makes-token", "tok-9f2");
        set(&apps);

        let cut_run = apps.go(&lantern(), &app_rig::stop_from(stop_from));
        mend(&apps);
        let again = apps.add(&lantern());

        assert_ne!(cut_run.ending(), Ending::Done, "{cut}");
        assert_eq!(again.ending(), Ending::Done, "{cut}");
        assert_eq!(apps.world.applies(), applies, "{cut}");
        assert!(
            apps.sent("apply").contains(r#""tunnel_token":"tok-9f2""#),
            "{cut}"
        );
    }
}

#[test]
fn an_add_cut_at_each_step_is_finished_by_running_it_again() {
    let service = r#"Service "tally" (add 1, change 0, destroy 0)"#;
    let done = "prepare, start 0, done 0, start 1, done 1, by hand 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, Done";
    // A knob set before the first run and unset before the second; the first row of the rerun's
    // plan; and the applies of both runs.
    let cuts = [
        (
            "a stop heard after the key",
            None,
            1,
            "prepare, start 0, done 0, start 6, done 6, Stopped",
            service,
            1,
        ),
        (
            "the Service is not made",
            Some(("apply-fails", "refused")),
            9,
            "prepare, start 0, done 0, start 1, failed 1, start 6, done 6, Failed",
            service,
            2,
        ),
        (
            "a stop heard after the Service",
            None,
            2,
            "prepare, start 0, done 0, start 1, done 1, start 6, done 6, Stopped",
            "user tally",
            1,
        ),
        (
            "the server's call fails",
            Some(("server-fails", "user")),
            9,
            "prepare, start 0, done 0, start 1, done 1, by hand 2, start 3, failed 3, start 6, done 6, Failed",
            "user tally",
            1,
        ),
        (
            "a stop heard after the server's call",
            None,
            3,
            "prepare, start 0, done 0, start 1, done 1, by hand 2, start 3, done 3, start 4, done 4, start 6, done 6, Stopped",
            WAIT,
            1,
        ),
        ("no cut: the add is done", None, 9, done, WAIT, 1),
    ];
    for (cut, knob, stop_from, first, from, applies) in cuts {
        let apps = Apps::new();
        apps.finds(&[(SERVICE_TALLY, "create")]);
        knob.iter().for_each(|(k, v)| apps.world.set(k, v));

        let cut_run = apps.go(&tally(), &app_rig::stop_from(stop_from));
        knob.iter().for_each(|(k, _)| apps.world.unset(k));
        let rerun = apps.plan(&tally()).0.unwrap();
        let again = apps.add(&tally());

        assert_eq!(story(&cut_run.events), first, "{cut}");
        assert_eq!(rerun.steps[0].target, from, "{cut}");
        assert_eq!(again.ending(), Ending::Done, "{cut}");
        assert_eq!(apps.world.applies(), applies, "{cut}");
        let leaves = apps.leaves();
        assert_eq!(
            (leaves.entry, leaves.items, leaves.user),
            (Entry::Key, 1, User::Active),
            "{cut}"
        );
        assert_eq!(apps.record().apps.len(), 1, "{cut}");
    }
}

#[test]
fn a_plan_shown_with_a_service_is_refused_once_opentofu_finds_none_to_make() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    let shown = apps.plan(&tally()).0.unwrap();
    apps.world.unset("plan-summary");
    let mark = apps.calls().len();

    let refused = apps.engine().run(&tally(), &shown, &mut |_| (), &|| false);

    assert_eq!(refused.unwrap_err().message, STALE);
    assert!(only_reads(&apps.calls_after(mark)));
    assert_eq!(apps.world.applies(), 0);
}

#[test]
fn a_public_add_whose_tunnel_cannot_be_started_fails_there_and_keeps_its_entry() {
    let steps = r#"{"step":"user","app":"lantern","did":"created"},{"step":"login","app":"lantern","did":"created"}"#;
    let connector = format!(
        r#"{{"version":1,"steps":[{steps}],"notes":[],"failed":{{"step":"tunnel-token","app":null,"message":"cloudflared could not start"}}}}"#
    );
    let head = "prepare, start 0, done 0, start 1, done 1, start 2";
    let rows = [
        (
            "no run token",
            None,
            None,
            format!("{head}, failed 2, start 5, done 5, Failed"),
            "OpenTofu's output has no run token for the tunnel of orchard: nothing was started on the server; run the same command again",
        ),
        (
            "the connector fails",
            Some("tok-9f2"),
            Some(connector),
            format!("{head}, done 2, start 3, done 3, start 4, failed 4, start 5, done 5, Failed"),
            "cloudflared could not start",
        ),
    ];
    for (case, token, says, want, message) in rows {
        let apps = Apps::new();
        apps.finds(&CLOUDFLARE);
        server_makes(&apps, "lantern");
        token
            .iter()
            .for_each(|t| apps.world.set("apply-makes-token", t));
        says.iter().for_each(|says| apps.apply_says(says));

        let went = apps.add(&lantern());

        assert_eq!(story(&went.events), want, "{case}");
        assert_eq!(what_failed(&went.events), message, "{case}");
        assert!(
            apps.record().apps.contains_key(&app_rig::app("lantern")),
            "{case}"
        );
    }
}

#[test]
fn a_private_add_beside_a_public_app_sends_no_token_when_the_state_holds_none() {
    let apps = Apps::holding(|record| {
        let public = Some("wiki.example.test".to_owned().try_into().unwrap());
        record.apps.insert(
            app_rig::app("wiki"),
            App {
                public,
                ..held_app(18090, None, true)
            },
        );
    });
    apps.finds(&[(SERVICE_TALLY, "create")]);

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done);
    assert!(apps.sent("apply").contains(r#""tunnel_token":null"#));
    assert_eq!(apps.world.applies(), 1);
}

#[test]
fn a_run_cut_between_its_apply_and_the_store_stores_what_it_left_and_does_not_make_the_service_again()
 {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.fails(Fault::StateWrite);
    let cut = apps.add(&tally());

    let rerun = apps.plan(&tally()).0.unwrap();
    let again = apps.add(&tally());

    assert_eq!(cut.ending(), Ending::Failed);
    assert_eq!(
        rerun.steps[0].target,
        "server orchard, left by an earlier run"
    );
    assert_eq!(rerun.steps[1].target, "user tally");
    assert_eq!(again.ending(), Ending::Done);
    assert_eq!(apps.world.applies(), 1);
    let leaves = apps.leaves();
    assert_eq!(
        (leaves.entry, leaves.items, leaves.user),
        (Entry::Key, 1, User::Active)
    );
    assert_eq!(apps.record().apps.len(), 1);
}

#[test]
fn a_failed_address_apply_halts_before_the_server_and_stores_the_state_it_moved() {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps.world.set("apply-fails", "Service refused");
    let (_, serial, _) = apps.outside_apps();

    let went = apps.add(&tally());

    assert_eq!(
        what_failed(&went.events),
        "tofu apply failed: Service refused"
    );
    assert!(!went.calls.contains(&"ssh apply".to_owned()));
    assert_eq!(apps.outside_apps().1, serial + 1);
    assert_eq!(apps.leaves().entry, Entry::Key);
}

#[test]
fn a_public_add_cut_at_its_server_call_is_finished_with_the_token_the_state_holds() {
    let apps = Apps::new();
    apps.finds(&CLOUDFLARE);
    server_makes(&apps, "lantern");
    apps.world.set("apply-makes-token", "tok-9f2");
    apps.world.set("server-fails", "user");
    assert_eq!(apps.add(&lantern()).ending(), Ending::Failed);
    apps.world.unset("server-fails");

    let rerun = apps.plan(&lantern()).0.unwrap();
    let again = apps.add(&lantern());

    // The server lists its own tunnel steps now, so the plan makes no row of the connector.
    assert!(rerun.steps.iter().all(|s| s.target != "tunnel connector"));
    assert_eq!(again.ending(), Ending::Done);
    assert_eq!(apps.world.applies(), 1);
    for sent in [apps.sent("plan"), apps.sent("apply")] {
        assert!(sent.contains(r#""tunnel_token":"tok-9f2""#));
    }
}

#[test]
fn a_public_add_is_planned_with_the_run_token_the_state_holds_and_without_the_connector_row() {
    let apps = Apps::new();
    apps.finds(&CLOUDFLARE);
    server_makes(&apps, "lantern");
    apps.world.set("run-token", "tok-9f2");
    let state = StateFile::parse(state_text(1, "line", "opaque").into_bytes()).unwrap();
    let row = Write {
        server: orchard_name(),
        record: apps.record(),
        state: Some(state),
    };
    apps.world.store().write(row).unwrap();

    let (plan, _) = apps.plan(&lantern());

    let plan = plan.unwrap();
    assert!(plan.steps.iter().all(|s| s.target != "tunnel connector"));
    assert!(apps.sent("plan").contains(r#""tunnel_token":"tok-9f2""#));
}
