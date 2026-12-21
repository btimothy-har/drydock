//! What the steps of an app's addresses are: the Service or the tunnel a plan names, and what the
//! owner must approve by hand. A stand-in `tofu` answers what the test scripted.

mod common;
mod tofu_rig;

use std::collections::BTreeMap;

use drydock::engine::plan::{Account, Step, Verb};
use drydock::model::{App, ServerFile};
use drydock::tofu::address::{define_public, define_service};
use drydock::tofu::{Mode, Summary};
use drydock_core::types::AppName;
use tofu_rig::{LANTERN, ROUTE, TALLY_WIKI, TUNNEL, WIKI, orchard, planned, record, world};

fn plan_of(lines: &[(&str, &str)]) -> Summary {
    let world = world();
    let out: Vec<String> = lines.iter().map(|(a, act)| planned(a, act)).collect();
    world.reply("last", &out.join("\n"), "", 0);
    world.tofu("").plan(Mode::Apply).unwrap()
}

fn step(verb: Verb, target: &str) -> Step {
    Step {
        account: Account::Tailscale,
        verb,
        target: target.to_owned(),
        undo: None,
    }
}

fn approve(name: &str) -> Step {
    step(
        Verb::ByHand,
        &format!(
            "approve orchard as host of Service \"{name}\", unless the tailnet's policy approves it"
        ),
    )
}

fn apps_of(apps: &str) -> BTreeMap<AppName, App> {
    ServerFile::parse(&format!(
        r#"{{"region":"sgp","size":"vc2-1c-1gb","image":"Ubuntu","apps":{{{apps}}}}}"#
    ))
    .unwrap()
    .apps
}

fn cloudflare(verb: Verb, target: &str) -> Step {
    Step {
        account: Account::Cloudflare,
        ..step(verb, target)
    }
}

#[test]
fn services_are_defined_in_one_step_and_each_new_one_needs_its_host_approved_by_hand() {
    let svc = |name: &str| format!("tailscale_service.private[\"{name}\"]");
    let rows = [
        (
            "one created",
            vec![(svc("tally"), "create")],
            vec![
                step(
                    Verb::Create,
                    "Service \"tally\" (add 1, change 0, destroy 0)",
                ),
                approve("tally"),
            ],
        ),
        (
            "two created, by name",
            vec![(svc("wiki"), "create"), (svc("tally"), "create")],
            vec![
                step(
                    Verb::Create,
                    "Service \"tally\", \"wiki\" (add 2, change 0, destroy 0)",
                ),
                approve("tally"),
                approve("wiki"),
            ],
        ),
        (
            "one deleted",
            vec![(svc("tally"), "delete")],
            vec![step(
                Verb::Remove,
                "Service \"tally\" (add 0, change 0, destroy 1)",
            )],
        ),
        (
            "one updated",
            vec![(svc("tally"), "update")],
            vec![step(
                Verb::Change,
                "Service \"tally\" (add 0, change 1, destroy 0)",
            )],
        ),
        (
            "one replaced",
            vec![(svc("tally"), "replace")],
            vec![
                step(
                    Verb::Replace,
                    "Service \"tally\" (add 1, change 0, destroy 1)",
                ),
                approve("tally"),
            ],
        ),
        (
            "one created and one deleted",
            vec![(svc("tally"), "create"), (svc("old"), "delete")],
            vec![
                step(
                    Verb::Change,
                    "Service \"old\", \"tally\" (add 1, change 0, destroy 1)",
                ),
                approve("tally"),
            ],
        ),
    ];

    for (case, resources, expected) in rows {
        let lines: Vec<(&str, &str)> = resources.iter().map(|(a, b)| (a.as_str(), *b)).collect();

        let steps = define_service(&orchard(), &plan_of(&lines), &apps_of(TALLY_WIKI));

        assert_eq!(steps, expected, "{case}");
    }
    assert_eq!(
        define_service(&orchard(), &Summary::default(), &apps_of(TALLY_WIKI)),
        vec![]
    );
}

#[test]
fn a_new_machine_needs_the_host_of_every_private_service_approved_changed_or_not() {
    let svc = |name: &str| format!("tailscale_service.private[\"{name}\"]");
    let machine = || ("vultr_instance.server".to_owned(), "create");
    let rows = [
        (
            "no Service in the plan",
            TALLY_WIKI,
            vec![machine()],
            vec![approve("tally"), approve("wiki")],
        ),
        (
            "one Service created",
            TALLY_WIKI,
            vec![machine(), (svc("tally"), "create")],
            vec![
                step(
                    Verb::Create,
                    "Service \"tally\" (add 1, change 0, destroy 0)",
                ),
                approve("tally"),
                approve("wiki"),
            ],
        ),
        (
            "one Service only updated",
            TALLY_WIKI,
            vec![machine(), (svc("wiki"), "update")],
            vec![
                step(
                    Verb::Change,
                    "Service \"wiki\" (add 0, change 1, destroy 0)",
                ),
                approve("tally"),
                approve("wiki"),
            ],
        ),
        (
            "one Service replaced",
            TALLY_WIKI,
            vec![machine(), (svc("tally"), "replace")],
            vec![
                step(
                    Verb::Replace,
                    "Service \"tally\" (add 1, change 0, destroy 1)",
                ),
                approve("tally"),
                approve("wiki"),
            ],
        ),
        (
            "a Service of a removed app deleted",
            WIKI,
            vec![machine(), (svc("tally"), "delete")],
            vec![
                step(
                    Verb::Remove,
                    "Service \"tally\" (add 0, change 0, destroy 1)",
                ),
                approve("wiki"),
            ],
        ),
        ("no private app", LANTERN, vec![machine()], vec![]),
    ];

    for (case, apps, resources, expected) in rows {
        let lines: Vec<(&str, &str)> = resources.iter().map(|(a, b)| (a.as_str(), *b)).collect();

        let steps = define_service(&orchard(), &plan_of(&lines), &apps_of(apps));

        assert_eq!(steps, expected, "{case}");
    }
}

#[test]
fn the_public_address_is_defined_in_one_step_naming_what_it_makes() {
    let rows = [
        (
            "everything made for one host",
            vec![
                (TUNNEL.to_owned(), "create"),
                (ROUTE.to_owned(), "create"),
                (record("lantern.example.test"), "create"),
            ],
            Some(cloudflare(
                Verb::Create,
                "tunnel orchard, the route and DNS record lantern.example.test (add 3, change 0, destroy 0)",
            )),
        ),
        (
            "a second host",
            vec![
                (record("lantern2.example.test"), "create"),
                (ROUTE.to_owned(), "update"),
            ],
            Some(cloudflare(
                Verb::Change,
                "the route and DNS record lantern2.example.test (add 1, change 1, destroy 0)",
            )),
        ),
        (
            "everything removed",
            vec![
                (TUNNEL.to_owned(), "delete"),
                (ROUTE.to_owned(), "delete"),
                (record("lantern.example.test"), "delete"),
            ],
            Some(cloudflare(
                Verb::Remove,
                "tunnel orchard, the route and DNS record lantern.example.test (add 0, change 0, destroy 3)",
            )),
        ),
        (
            "two records",
            vec![
                (record("b.example.test"), "create"),
                (record("a.example.test"), "create"),
            ],
            Some(cloudflare(
                Verb::Create,
                "DNS records a.example.test and b.example.test (add 2, change 0, destroy 0)",
            )),
        ),
        (
            "three records",
            vec![
                (record("c.example.test"), "create"),
                (record("a.example.test"), "create"),
                (record("b.example.test"), "create"),
            ],
            Some(cloudflare(
                Verb::Create,
                "DNS records a.example.test, b.example.test and c.example.test (add 3, change 0, destroy 0)",
            )),
        ),
        (
            "only the machine changes",
            vec![("vultr_instance.server".to_owned(), "create")],
            None,
        ),
    ];

    for (case, resources, expected) in rows {
        let lines: Vec<(&str, &str)> = resources.iter().map(|(a, b)| (a.as_str(), *b)).collect();

        let step = define_public(&orchard(), &plan_of(&lines));

        assert_eq!(step, expected, "{case}");
    }
    assert_eq!(define_public(&orchard(), &Summary::default()), None);
}
