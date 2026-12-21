//! What removing an app does with the app's addresses: the rows of its plan and the order of its
//! run. Over the stand-in vault, `tofu`, `curl` and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, INSTALL_FIRST, LANTERN, RECORD_LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, app, only_reads,
    remove_app, remove_tally, story,
};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use engine_rig::destroy::CLOUDFLARE_TOKEN;
use engine_rig::what_failed;

// A case: its name, how to make its world, what OpenTofu finds, the action and the rows wanted.
type Case<'a> = (
    &'a str,
    fn() -> Apps,
    Vec<(&'a str, &'a str)>,
    Action,
    Vec<String>,
);

#[test]
fn a_remove_is_planned_with_the_rows_of_the_addresses_the_apply_takes_down() {
    let cloudflare = |what: &str, counts: &str| format!("Cloudflare {what} ({counts})");
    let service = r#"Tailscale remove Service "tally" (add 0, change 0, destroy 1)"#;
    let last_out = cloudflare(
        &format!("remove tunnel orchard, the route and DNS record {LANTERN}"),
        "add 0, change 0, destroy 3",
    );
    let one_of_two = cloudflare(
        &format!("change the route and DNS record {LANTERN}"),
        "add 0, change 1, destroy 1",
    );
    let user = |app: &str| format!("Server remove user {app}");
    let record = |app: &str| format!("OnePassword record app {app} on orchard");
    let all_three = [
        (TUNNEL, "delete"),
        (ROUTE, "delete"),
        (RECORD_LANTERN, "delete"),
    ];
    let cases: [Case; 5] = [
        (
            "a private name",
            || Apps::added(),
            vec![(SERVICE_TALLY, "delete")],
            remove_tally(false),
            vec![service.to_owned(), user("tally"), record("tally")],
        ),
        (
            "the last public app: its connector is stopped first",
            || Apps::holding_public(&[("lantern", LANTERN)]),
            all_three.to_vec(),
            remove_app("lantern", false),
            vec![
                "Server remove tunnel connector".to_owned(),
                last_out,
                user("lantern"),
                record("lantern"),
            ],
        ),
        (
            "a public app while another stays: the tunnel stays running",
            || Apps::holding_public(&[("lantern", LANTERN), ("loom", "loom.example.test")]),
            vec![(ROUTE, "update"), (RECORD_LANTERN, "delete")],
            remove_app("lantern", false),
            vec![one_of_two, user("lantern"), record("lantern")],
        ),
        (
            "an app whose addresses are already gone",
            || Apps::holding_public(&[("lantern", LANTERN)]),
            vec![],
            remove_app("lantern", false),
            vec![user("lantern"), record("lantern")],
        ),
        (
            "a server without the build: its install follows the addresses",
            || {
                let apps = Apps::added();
                apps.server_never_ran();
                apps
            },
            vec![(SERVICE_TALLY, "delete")],
            remove_tally(false),
            vec![
                service.to_owned(),
                format!("Server install {INSTALL_FIRST}"),
                record("tally"),
            ],
        ),
    ];
    for (case, world, found, action, want) in cases {
        let apps = world();
        apps.finds(&found);

        let (plan, calls) = apps.plan(&action);

        let plan = plan.unwrap();
        let shown: Vec<String> = plan
            .steps
            .iter()
            .map(|s| format!("{:?} {} {}", s.account, s.verb, s.target))
            .collect();
        assert_eq!(shown, want, "{case}");
        assert!(plan.steps.iter().all(|s| s.undo.is_none()), "{case}");
        assert!(only_reads(&calls) && apps.world.applies() == 0, "{case}");
    }
}

#[test]
fn a_remove_takes_the_addresses_down_before_the_server_is_asked_and_the_entry_goes_last() {
    let all_three = [
        (TUNNEL, "delete"),
        (ROUTE, "delete"),
        (RECORD_LANTERN, "delete"),
    ];
    // Each case: its world, what OpenTofu finds, the app removed, the effects in the order they
    // happened, and the story of the steps.
    type Run<'a> = (
        &'a str,
        fn() -> Apps,
        Vec<(&'a str, &'a str)>,
        &'a str,
        Vec<&'a str>,
        &'a str,
    );
    let cases: [Run; 2] = [
        (
            "a private name",
            Apps::added,
            vec![(SERVICE_TALLY, "delete")],
            "tally",
            vec!["tofu apply", "op edit", "ssh apply", "op edit"],
            "prepare, start 0, done 0, start 1, done 1, start 2, done 2, Done",
        ),
        (
            "the last public app",
            || Apps::holding_public(&[("lantern", LANTERN)]),
            all_three.to_vec(),
            "lantern",
            vec!["ssh stop", "tofu apply", "op edit", "ssh apply", "op edit"],
            "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, Done",
        ),
    ];
    for (case, world, found, name, effects, told) in cases {
        let apps = world();
        apps.finds(&found);
        let action = remove_app(name, false);

        let went = apps.add(&action);

        // The state the apply wrote is stored once, right after it; the entry goes last.
        let effects_seen: Vec<&str> = went
            .calls
            .iter()
            .map(String::as_str)
            .filter(|call| ["ssh stop", "tofu apply", "op edit", "ssh apply"].contains(call))
            .collect();
        assert_eq!(effects_seen, effects, "{case}");
        assert_eq!(story(&went.events), told, "{case}");
        assert!(!apps.record().apps.contains_key(&app(name)), "{case}");
        assert_eq!(apps.outside_apps().1, 2, "{case}");
    }
}

#[test]
fn a_remove_whose_step_fails_halts_there_and_keeps_the_entry() {
    // Each case: its world, how it is made to fail, what OpenTofu finds, the app removed, the
    // story, what the failure begins with, and the state's serial the row holds afterwards.
    type Fails<'a> = (
        &'a str,
        fn() -> Apps,
        fn(&Apps),
        Vec<(&'a str, &'a str)>,
        &'a str,
        &'a str,
        &'a str,
        u64,
    );
    let cases: [Fails; 2] = [
        (
            "the vendor refuses to destroy the Service",
            Apps::added,
            |apps| {
                apps.world
                    .set("apply-fails", "Tailscale refuses to delete the Service")
            },
            vec![(SERVICE_TALLY, "delete")],
            "tally",
            "prepare, start 0, failed 0, start 2, done 2, Failed",
            "tofu apply failed:",
            2,
        ),
        (
            "the connector cannot be stopped",
            || Apps::holding_public(&[("lantern", LANTERN)]),
            |apps| apps.ssh_call_fails("stop", 1, "sudo: a password is required"),
            vec![
                (TUNNEL, "delete"),
                (ROUTE, "delete"),
                (RECORD_LANTERN, "delete"),
            ],
            "lantern",
            "prepare, start 0, failed 0, start 3, done 3, Failed",
            "the tunnel could not be stopped on the server",
            1,
        ),
    ];
    for (case, world, breaks, found, name, told, begins, serial) in cases {
        let apps = world();
        apps.finds(&found);
        breaks(&apps);

        let went = apps.add(&remove_app(name, false));

        assert_eq!(story(&went.events), told, "{case}");
        assert!(what_failed(&went.events).starts_with(begins), "{case}");
        assert!(!went.calls.contains(&"ssh apply".to_owned()), "{case}");
        assert!(apps.record().apps.contains_key(&app(name)), "{case}");
        assert_eq!(apps.outside_apps().1, serial, "{case}");
    }
}

#[test]
fn a_plan_shown_with_a_service_to_take_down_is_refused_once_opentofu_finds_none() {
    let apps = Apps::added();
    apps.finds(&[(SERVICE_TALLY, "delete")]);
    let shown = apps.plan(&remove_tally(false)).0.unwrap();
    apps.world.unset("plan-summary");
    let mark = apps.calls().len();

    let refused = apps
        .engine()
        .run(&remove_tally(false), &shown, &mut |_| (), &|| false);

    assert_eq!(
        refused.unwrap_err().message,
        "the plan changed since it was shown; nothing was done: open it again"
    );
    assert!(only_reads(&apps.calls_after(mark)));
    assert_eq!(apps.world.applies(), 0);
}

#[test]
fn the_last_public_apps_remove_gives_opentofu_the_cloudflare_account_and_token_and_the_server_none()
{
    let apps = Apps::holding_public(&[("lantern", LANTERN)]);
    apps.finds(&[
        (TUNNEL, "delete"),
        (ROUTE, "delete"),
        (RECORD_LANTERN, "delete"),
    ]);

    let went = apps.add(&remove_app("lantern", false));

    assert_eq!(went.ending(), Ending::Done);
    let tofu = apps.world.recorded("tofu-args");
    assert!(tofu.contains("-var=cloudflare_account_id=example-account"));
    let env = apps.world.recorded("tofu-env");
    assert!(env.contains(CLOUDFLARE_TOKEN));
    assert!(
        env.contains("TF_VAR_apps={}"),
        "OpenTofu is given the apps that stay"
    );
    assert!(apps.sent("plan").contains(r#""tunnel_token":null"#));
    assert!(apps.sent("apply").contains(r#""tunnel_token":null"#));
    let shown = format!(
        "{:?}{:?}{:?}{}{}",
        went.plan,
        went.events,
        apps.record(),
        apps.world.recorded("ssh-args"),
        tofu
    );
    assert!(
        !shown.contains("the-run-token") && !shown.contains(CLOUDFLARE_TOKEN),
        "{shown}"
    );
}

#[test]
fn a_remove_beside_another_public_app_asks_the_server_with_the_token_the_state_holds() {
    let apps = Apps::holding_public(&[("lantern", LANTERN), ("loom", "loom.example.test")]);
    apps.finds(&[(ROUTE, "update"), (RECORD_LANTERN, "delete")]);

    let went = apps.add(&remove_app("lantern", false));

    assert_eq!(went.ending(), Ending::Done);
    let carries = r#""tunnel_token":"the-run-token""#;
    assert!(apps.sent("plan").contains(carries));
    assert!(apps.sent("apply").contains(carries));
    assert!(!went.calls.contains(&"ssh stop".to_owned()));
    let env = apps.world.recorded("tofu-env");
    assert!(
        env.contains(r#""loom""#) && !env.contains("lantern"),
        "{env}"
    );
}
