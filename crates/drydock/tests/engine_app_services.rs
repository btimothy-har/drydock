//! The services of an app, each at an address of its own: what a change of some of them makes, what
//! it leaves as it is, what its plan says and what it refuses. Over the stand-in vault and the
//! small world of `app_rig::switching`.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::collections::BTreeMap;

use app_rig::switching::{
    At, BOTH, PRIVATE, PUBLIC, Service, WEB, change_web, switch_web, web_has, web_with,
};
use app_rig::{Apps, add, app, only_reads, stop_from};
use drydock::engine::event::Ending;
use drydock::engine::{Action, At as Wanted, ServiceAt};
use engine_rig::{orchard_name, what_failed};
use serde_json::Value;

const UI_HOST: &str = "web-ui.example.test";
const DOCS_HOST: &str = "web-docs.other.test";
const UI: Service = ("ui", 18081, (true, Some(UI_HOST)));
const AIR: Service = ("air", 18082, PRIVATE);
const DOCS: Service = ("docs", 18080, (false, Some(DOCS_HOST)));

fn done(apps: &Apps, action: &Action, case: &str) {
    let went = apps.add(action);
    let why = what_failed(&went.events);
    assert_eq!(went.ending(), Ending::Done, "{case}: {why}");
}

// The port each name leads to: by the last request the server took, and by the apps OpenTofu was
// last given, which its route is made from.
fn ports(apps: &Apps) -> (BTreeMap<String, u64>, BTreeMap<String, u64>) {
    let port = |it: &Value| it["port"].as_u64().unwrap();
    let name = |it: &Value, key: &str| it[key].as_str().map(str::to_owned);
    let request: Value = serde_json::from_str(&apps.sent("apply")).unwrap();
    let web = &request["apps"]["web"];
    let services = web["services"].as_object().into_iter().flatten();
    let private = (services.map(|(_, it)| it).chain([web]))
        .filter_map(|it| Some((name(it, "private")?, port(it))))
        .collect();
    let env = apps.world.recorded("tofu-env");
    let mut given = env
        .lines()
        .filter_map(|line| line.strip_prefix("TF_VAR_apps="));
    let given: Value = serde_json::from_str(given.next_back().unwrap()).unwrap();
    let public = (given.as_object().unwrap().values())
        .filter_map(|it| Some((name(it, "public")?, port(it))))
        .collect();
    (private, public)
}

fn to(pairs: &[(&str, u64)]) -> BTreeMap<String, u64> {
    (pairs.iter())
        .map(|(name, port)| ((*name).to_owned(), *port))
        .collect()
}

#[test]
fn each_address_leads_to_its_own_port_and_a_change_of_one_leaves_the_others() {
    let apps = web_has(BOTH, &[], false);
    let outside = apps.outside_apps().0;
    let set = |(name, port, at): Service| change_web(None, &[(name, Some((port, at)))]);

    done(&apps, &set(AIR), "air is added");
    apps.is_settled_with(BOTH, &[AIR], "air is added");
    done(&apps, &set(UI), "ui is added");
    apps.is_settled_with(BOTH, &[AIR, UI], "ui is added");
    let (private, public) = ports(&apps);
    assert_eq!(
        private,
        to(&[("web", 18080), ("web-air", 18082), ("web-ui", 18081)])
    );
    assert_eq!(public, to(&[(WEB, 18080), (UI_HOST, 18081)]));

    let ui = ("ui", 18081, PRIVATE);
    done(&apps, &set(ui), "ui goes private");
    apps.is_settled_with(BOTH, &[AIR, ui], "ui goes private");
    done(
        &apps,
        &set(DOCS),
        "docs shares the app's port, on another domain",
    );
    apps.is_settled_with(BOTH, &[AIR, DOCS, ui], "docs is added");
    assert_eq!(ports(&apps).1, to(&[(WEB, 18080), (DOCS_HOST, 18080)]));

    done(&apps, &switch_web(PRIVATE), "the app's own address changes");
    apps.is_settled_with(PRIVATE, &[AIR, DOCS, ui], "the app's own address changes");
    let again = add("web", Some(18080), Some("web"), None);
    done(&apps, &again, "the app is added again");
    apps.is_settled_with(PRIVATE, &[AIR, DOCS, ui], "the app is added again");

    done(&apps, &change_web(None, &[("air", None)]), "air is removed");
    apps.is_settled_with(PRIVATE, &[DOCS, ui], "air is removed");
    assert_eq!(apps.outside_apps().0, outside);
}

#[test]
fn all_hosts_that_go_lose_their_dns_records_in_the_first_apply_and_nothing_else_changes_in_it() {
    let several = change_web(Some(PRIVATE), &[("ui", None), ("docs", None)]);
    for (case, action) in [
        ("a switch", several),
        ("a remove of the app", app_rig::remove_app("web", false)),
    ] {
        let apps = web_has(BOTH, &[AIR, DOCS, UI], false);
        let names = apps.names_up();

        let went = apps.go(&action, &stop_from(1));

        assert_eq!(went.ending(), Ending::Stopped, "{case}");
        assert_eq!(apps.hosts_up().len(), 0, "{case}");
        assert_eq!(apps.world.applies(), 1, "{case}");
        assert_eq!((apps.routes().len(), apps.names_up()), (3, names), "{case}");
        assert_eq!(apps.web(), web_with(BOTH, &[AIR, DOCS, UI]), "{case}");
        let first = &went.plan.steps[0].target;
        for host in [WEB, UI_HOST, DOCS_HOST] {
            assert!(first.contains(host), "{case}: {first}");
        }
        let private = "remove private address: web, web-air, web-ui";
        let shown = (went.plan.steps.iter()).map(|s| format!("{} {}", s.verb, s.target));
        let listed = shown.filter(|row| row.starts_with(private)).count();
        assert_eq!(listed, usize::from(case != "a switch"), "{case}");
    }
}

#[test]
fn a_plan_names_what_is_set_who_reaches_it_and_each_name_to_approve() {
    let apps = web_has(PRIVATE, &[("ui", 18081, PRIVATE)], false);
    let action = change_web(
        None,
        &[
            ("ui", None),
            ("air", Some((18082, PRIVATE))),
            ("docs", Some((18080, (true, Some(DOCS_HOST))))),
        ],
    );

    let (plan, calls) = apps.plan(&action);

    let plan = plan.unwrap();
    assert!(only_reads(&calls), "{calls:?}");
    assert_eq!(
        plan.title,
        "Change the addresses of app web on orchard (service air: port 18082, private web-air; service docs: port 18080, private web-docs, public web-docs.other.test; service ui: removed)"
    );
    let rows: Vec<String> = (plan.steps.iter())
        .map(|s| format!("{:?} {} {}", s.account, s.verb, s.target))
        .collect();
    assert_eq!(
        rows,
        [
            "Tailscale change private address: web-air, web-docs, web-ui (add 2, change 0, destroy 1)",
            "Cloudflare create address: web-docs.other.test (add 3, change 0, destroy 0)",
            "Server change app: web",
            "Tailscale wait answer from private address: web-air",
            "Tailscale wait answer from private address: web-docs",
            "OnePassword record app: web",
        ]
    );
    assert_eq!(
        plan.steps[0].footnote.as_deref(),
        Some("approve web-air in Tailscale if required; approve web-docs in Tailscale if required")
    );
    let tailnet = support::settings().tailnet;
    let policy = "The devices your tailnet's policy lets in can reach";
    assert_eq!(
        plan.steps.last().unwrap().footnote.clone().unwrap(),
        format!(
            "{policy} web-air at web-air.{tailnet}. Anyone on the Internet can reach web-docs at {DOCS_HOST}: drydock puts no login in front of it. {policy} web-docs at web-docs.{tailnet}. web-ui.{tailnet} stops working."
        )
    );
}

#[test]
fn only_the_first_service_of_a_vault_says_what_the_other_macs_need() {
    let said =
        "every other Mac that uses it needs drydock 0.11 or newer. Run drydock update there.";
    let air = change_web(None, &[("air", Some((18082, PRIVATE)))]);
    let rows: [(&str, &[Service], &Action, bool); 3] = [
        ("the first", &[], &air, true),
        ("one more", &[UI], &air, false),
        ("no service", &[], &switch_web(PUBLIC), false),
    ];
    for (case, services, action, says) in rows {
        let plan = web_has(PRIVATE, services, false).plan(action).0.unwrap();
        let note = plan.steps.last().unwrap().footnote.clone().unwrap();
        assert_eq!(note.ends_with(said), says, "{case}: {note}");
    }
}

#[test]
fn a_service_with_no_port_given_gets_a_free_one_and_keeps_it() {
    let apps = web_has(PRIVATE, &[], false);
    let air = |at: At| Action::SwitchApp {
        server: orchard_name(),
        app: app("web"),
        own: None,
        services: BTreeMap::from([(
            "air".to_owned().try_into().unwrap(),
            Some(ServiceAt {
                port: None,
                at: Wanted {
                    private: at.0,
                    public: at.1.map(|host| host.to_owned().try_into().unwrap()),
                },
            }),
        )]),
    };

    done(&apps, &air(PRIVATE), "added");
    let port = apps.web().services["air"].port;
    done(&apps, &air((true, Some("web-air.example.test"))), "changed");

    assert_ne!(port, apps.web().port);
    assert_eq!(apps.web().services["air"].port, port);
}

#[test]
fn a_change_of_services_that_cannot_be_made_is_refused_and_changes_nothing() {
    let set = |name, port, at| change_web(None, &[(name, Some((port, at)))]);
    let rows = [
        (
            "no address",
            set("ui", 18081, (false, None)),
            "service ui of web needs an address: leave private or public on, or remove the service",
        ),
        (
            "another port",
            set("air", 18083, PRIVATE),
            "service air of web has port 18082: its port changes only when you remove it first",
        ),
        (
            "the port of another app",
            set("ui", 18090, PRIVATE),
            "apps shop and web both use port 18090",
        ),
        (
            "a removal of a service that is not there",
            change_web(None, &[("ui", None)]),
            "web has no service ui on orchard",
        ),
        (
            "a name that is too long",
            set("abcdefghijklmnopqrstuvwxyzab", 18081, PRIVATE),
            "the name web-abcdefghijklmnopqrstuvwxyzab has 32 characters, and a name has at most 31",
        ),
        (
            "a host that is not the service's",
            set("ui", 18081, (false, Some(WEB))),
            "service ui of app web is called web, which is not its name",
        ),
        (
            "an app with services and no address of its own",
            change_web(Some((false, None)), &[]),
            "web needs an address: leave private or public on, or remove the app",
        ),
    ];
    for (case, action, said) in rows {
        let apps = web_has(PRIVATE, &[AIR], true);
        let before = apps.record();

        let (plan, calls) = apps.plan(&action);

        assert_eq!(plan.unwrap_err().message, said, "{case}");
        assert!(only_reads(&calls), "{case}: {calls:?}");
        assert_eq!(apps.record(), before, "{case}");
    }
}

// The service has left the record by then, and only the wait is left to do.
#[test]
fn a_change_whose_private_name_does_not_answer_yet_is_run_again_though_its_service_is_gone() {
    let apps = web_has(PUBLIC, &[AIR], false);
    apps.service_says(
        &[drydock::engine::Service::NameUnresolved],
        std::time::Duration::ZERO,
    );
    let action = change_web(Some(PRIVATE), &[("air", None)]);

    assert_eq!(apps.add(&action).ending(), Ending::Failed);
    apps.is_settled(PRIVATE, "the host is not approved yet");

    done(&apps, &action, "again");
    apps.is_settled(PRIVATE, "again");
}

#[test]
fn a_server_with_another_build_gets_this_one_with_its_first_service() {
    let apps = web_has(PRIVATE, &[], false);
    apps.server_holds_another_build();

    let went = apps.add(&change_web(None, &[("air", Some((18082, PRIVATE)))]));

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let at = |call: &str| went.calls.iter().position(|c| c == call);
    assert!(at("ssh stage").is_some() && at("ssh stage") < at("ssh apply"));
    apps.is_settled_with(PRIVATE, &[AIR], "the program came along");
}
