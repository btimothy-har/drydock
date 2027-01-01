//! What a plan says back about the objects of the addresses: each object it creates, changes or
//! deletes, and each one found changed outside drydock. A stand-in `tofu` answers what the test
//! scripted.

mod common;
mod tofu_rig;

use std::fs;

use drydock::engine::plan::Verb;
use drydock::tofu::address::{Action, Resource, drift, machine_only, not_an_address};
use drydock::tofu::{Mode, Summary};
use tofu_rig::{ROUTE, SUMMARY_LINE, TALLY, TUNNEL, change, drifted, planned, record, world};

fn resource(addr: &str, action: Action) -> Resource {
    Resource {
        addr: addr.to_owned(),
        action,
    }
}

#[test]
fn a_plan_lists_each_object_it_creates_changes_or_deletes_and_each_one_found_changed_outside() {
    let world = world();
    let out = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{SUMMARY_LINE}\n",
        planned("tailscale_service.private[\"tally\"]", "create"),
        change(
            "planned_change",
            "data.cloudflare_zone.public[\"example.test\"]",
            "read"
        ),
        planned("tailscale_tailnet_key.join", "noop"),
        planned("vultr_instance.server", "update"),
        drifted("tailscale_service.private[\"wiki\"]", "update"),
        drifted("vultr_instance.server", "delete"),
    );
    world.reply("last", &out, "", 0);

    let summary = world.tofu("").plan(Mode::Apply).unwrap();

    let seen = |list: &[drydock::tofu::address::Resource]| {
        list.iter()
            .map(|r| format!("{} {:?}", r.addr, r.action))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        seen(&summary.resources),
        [
            "tailscale_service.private[\"tally\"] Create",
            "vultr_instance.server Update"
        ]
    );
    assert_eq!(
        seen(&summary.drift),
        [
            "tailscale_service.private[\"wiki\"] Update",
            "vultr_instance.server Delete"
        ]
    );
    assert_eq!((summary.add, summary.change), (1, 1));
}

#[test]
fn a_plans_counts_and_verb_follow_its_listed_objects_and_fall_back_to_its_totals() {
    let svc =
        |name: &str, action| resource(&format!("tailscale_service.private[\"{name}\"]"), action);
    let totals = |add, change, remove, resources| Summary {
        add,
        change,
        remove,
        resources,
        ..Summary::default()
    };
    let rows = [
        (
            "one created and one deleted is a change",
            totals(
                1,
                0,
                1,
                vec![svc("a", Action::Create), svc("b", Action::Delete)],
            ),
            "add 1, change 0, destroy 1",
            Verb::Change,
        ),
        (
            "all created",
            totals(
                2,
                0,
                0,
                vec![svc("a", Action::Create), svc("b", Action::Create)],
            ),
            "add 2, change 0, destroy 0",
            Verb::Create,
        ),
        (
            "all deleted",
            totals(
                0,
                0,
                2,
                vec![svc("a", Action::Delete), svc("b", Action::Delete)],
            ),
            "add 0, change 0, destroy 2",
            Verb::Remove,
        ),
        (
            "a replacement is an add and a destroy, and a replace",
            totals(1, 0, 1, vec![svc("a", Action::Replace)]),
            "add 1, change 0, destroy 1",
            Verb::Replace,
        ),
        (
            "a replaced object among others makes the row a replace",
            totals(
                2,
                0,
                1,
                vec![
                    resource("tailscale_tailnet_key.join", Action::Create),
                    resource("vultr_instance.server", Action::Replace),
                ],
            ),
            "add 2, change 0, destroy 1",
            Verb::Replace,
        ),
        (
            "no objects listed, only removals in the totals",
            totals(0, 0, 2, vec![]),
            "add 0, change 0, destroy 2",
            Verb::Remove,
        ),
        (
            "no objects listed, additions and removals in the totals",
            totals(1, 0, 1, vec![]),
            "add 1, change 0, destroy 1",
            Verb::Replace,
        ),
        (
            "no objects listed, only additions in the totals",
            totals(3, 0, 0, vec![]),
            "add 3, change 0, destroy 0",
            Verb::Create,
        ),
        (
            "no objects listed, a change in the totals",
            totals(2, 1, 0, vec![]),
            "add 2, change 1, destroy 0",
            Verb::Change,
        ),
    ];

    for (case, plan, counts, verb) in rows {
        assert_eq!(
            (plan.counts().as_str(), plan.verb()),
            (counts, verb),
            "{case}"
        );
    }
}

#[test]
fn the_machine_is_what_is_left_when_the_address_objects_are_taken_out_of_a_plan() {
    let machine = "vultr_instance.server";
    let rows = [
        ("created", Action::Create, (1, 0, 0), true),
        ("updated", Action::Update, (0, 1, 0), false),
        ("deleted", Action::Delete, (0, 0, 1), false),
        ("replaced", Action::Replace, (1, 0, 1), true),
    ];
    for (case, action, (add, change, remove), machine_made) in rows {
        let plan = Summary {
            add: 4,
            change: 1,
            remove: 2,
            machine_made,
            resources: vec![
                resource("tailscale_service.private[\"tally\"]", Action::Create),
                resource(machine, action),
                resource(&record("lantern.example.test"), Action::Create),
                resource(TUNNEL, Action::Update),
                resource(ROUTE, Action::Delete),
            ],
            drift: vec![resource(machine, Action::Update)],
        };

        assert_eq!(
            machine_only(&plan),
            Summary {
                add,
                change,
                remove,
                machine_made,
                resources: vec![resource(machine, action)],
                drift: vec![resource(machine, Action::Update)],
            },
            "{case}"
        );
        assert_eq!(
            not_an_address(&plan).map(|r| r.addr.as_str()),
            Some(machine),
            "{case}"
        );
    }
}

#[test]
fn a_plan_of_address_objects_only_has_no_object_that_is_not_one() {
    let plan = Summary {
        resources: vec![
            resource("tailscale_service.private[\"tally\"]", Action::Create),
            resource(TUNNEL, Action::Create),
        ],
        ..Summary::default()
    };

    assert_eq!(not_an_address(&plan), None);
    assert_eq!(machine_only(&plan), Summary::default());
}

#[test]
fn drift_is_one_line_per_object_found_changed_outside_drydock() {
    let world = world();
    let out = [
        drifted("tailscale_service.private[\"tally\"]", "update"),
        drifted("tailscale_service.private[\"wiki\"]", "delete"),
        drifted("vultr_instance.server", "update"),
        drifted("tailscale_tailnet_key.join", "delete"),
        drifted(&record("lantern.example.test"), "update"),
        drifted(&record("lantern.example.test"), "delete"),
        drifted(TUNNEL, "update"),
        drifted(TUNNEL, "delete"),
        drifted(ROUTE, "update"),
        drifted(ROUTE, "delete"),
    ]
    .join("\n");
    world.reply("last", &out, "", 0);

    let summary = world.tofu("").plan(Mode::Apply).unwrap();

    assert_eq!(
        drift(&summary),
        [
            "Tailscale Service tally was edited in the admin console",
            "Tailscale Service wiki was deleted in the admin console",
            "vultr_instance.server was changed outside drydock",
            "tailscale_tailnet_key.join was deleted outside drydock",
            "Cloudflare record lantern.example.test was edited in the dashboard (its content now differs from what OpenTofu made)",
            "Cloudflare record lantern.example.test was deleted in the dashboard",
            "Cloudflare tunnel orchard was edited in the dashboard",
            "Cloudflare tunnel orchard was deleted in the dashboard",
            "Cloudflare route list of orchard was edited in the dashboard",
            "Cloudflare route list of orchard was deleted in the dashboard",
        ]
    );
    assert_eq!(drift(&Summary::default()), Vec::<String>::new());
}

const SERVICE: &str = r#"tailscale_service.private["tally"]"#;

#[test]
fn a_planned_change_of_a_kind_the_reader_does_not_know_fails_the_plan_and_noop_and_read_do_not() {
    let unknown = ["move", "remove", "import", "forget"];
    for action in unknown {
        let world = world();
        world.reply(
            "last",
            &format!("{}\n{SUMMARY_LINE}", planned(SERVICE, action)),
            "",
            0,
        );

        let error = world.tofu("").plan(Mode::Apply).unwrap_err();

        assert_eq!(
            error.message,
            format!(
                "the plan holds a change of a kind drydock does not know, `{action}` of svc:tally: nothing was applied"
            ),
            "{action}"
        );
    }

    let world = world();
    let out = format!(
        "{}\n{}\n{SUMMARY_LINE}",
        planned("data.vultr_region.sgp", "read"),
        planned(SERVICE, "noop")
    );
    world.reply("last", &out, "", 0);

    let summary = world.tofu("").plan(Mode::Apply).unwrap();

    assert!(summary.resources.is_empty());
}

#[test]
fn an_object_that_already_exists_is_named_as_its_vendor_names_it() {
    let rows = [
        (
            "a Service",
            r#"tailscale_service.private[\"tally\"]"#,
            "svc:tally",
        ),
        (
            "a record",
            r#"cloudflare_dns_record.public[\"lantern.example.test\"]"#,
            "lantern.example.test",
        ),
        (
            "a tunnel",
            r#"cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]"#,
            "tunnel orchard",
        ),
    ];

    for (case, address, named) in rows {
        let world = world();
        let out = format!(
            r#"{{"type":"diagnostic","diagnostic":{{"severity":"error","summary":"creating","detail":"{named} already exists","address":"{address}"}}}}"#
        );
        world.reply("last", &out, "", 1);

        fs::write(world.state.with_extension("tfplan"), "plan").unwrap();

        let error = world.tofu(TALLY).apply(&mut Vec::new()).unwrap_err();

        assert_eq!(
            error.message,
            format!(
                "`{named}` already exists, and this server's state does not hold it: it is another server's, was left by an earlier run of this server that did not finish, or was made by hand. Find which in the vendor's console or its dashboard: for another server's, choose another name; for one left by a run or made by hand that nothing uses, remove it. Then run again"
            ),
            "{case}"
        );
    }
}
