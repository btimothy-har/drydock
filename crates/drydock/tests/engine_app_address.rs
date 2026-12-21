//! What an add makes of the app's addresses: the rows of its plan and the title. Over the
//! stand-in vault, `tofu`, `curl` and a stand-in `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{
    Apps, RECORD_LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, add, lantern, only_reads, tally,
};
use drydock::engine::Action;
use drydock::store::{StateFile, Write};
use engine_rig::{orchard_name, state_text};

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
const NOT_ADDRESSED: &str =
    "This action does not make the address: the app will not answer by its name.";
const STALE: &str = "the plan changed since it was shown; nothing was done: open it again";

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
                &[],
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
                &[],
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
                &[],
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
                &[connector],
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
        assert_eq!(plan.title, format!("{title}\n{NOT_ADDRESSED}"), "{case}");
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
