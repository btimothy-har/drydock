//! What the engine of `server new` does that no other test of it holds: Vultr is asked about a
//! region a person gave and about the server's size, and its answers refuse a plan in one sentence; what a killed run left
//! is stored by a step of its own; what the apply says is reported, with no secret in it.

mod common;
mod engine_rig;
mod support;

use std::collections::BTreeSet;

use drydock::engine::event::{Ending, Event};
use engine_rig::{World, orchard, orchard_in, story, what_failed};
use serde_json::json;

const SERVERS: &str = "https://api.vultr.com/v2/instances?label=orchard&per_page=500";
const REGIONS: &str = "https://api.vultr.com/v2/regions?per_page=500";
const PLANS: &str = "https://api.vultr.com/v2/plans?per_page=500";
const BEARER: &str = "Authorization: Bearer vultr-value";
const REFUSED: &str = "Vultr refused the call or did not answer: check the API key and that this Mac's address is allowed in Vultr";
const NOT_A_LIST: &str = "Vultr's answer was not a list of servers";
const HOLDS: &str =
    r#"{"instances":[{"id":"i-77","label":"orchard"},{"id":"i-78","label":"orchard-2"}]}"#;
const HELD: &str = "Vultr already holds a server labelled orchard (id i-77), and no state, in 1Password or in the folder, holds it: it may be another vault's, left by a run, or made by hand. Choose another name, or remove it in Vultr if nothing uses it, then run again";

const VPCS: &str = "https://api.vultr.com/v2/vpcs?per_page=500";

// The list of networks: one of the settings' description in each of `regions`.
fn networks(regions: &[&str]) -> String {
    let list: Vec<_> = (regions.iter())
        .map(|region| json!({"id": region, "description": "private-net", "region": region}))
        .collect();
    json!({ "vpcs": list }).to_string()
}

// The arguments of the plans OpenTofu was asked for.
fn planned_with(world: &World, var: &str) -> bool {
    let args = world.recorded("tofu-args");
    args.split_whitespace()
        .any(|arg| arg == format!("-var={var}"))
}

// Vultr sells the regions sgp, ewr, ams (listed with no more than its id) and hnd, and the sizes
// vc2-1c-2gb (sgp, ewr, ams), vc2-2c-4gb (ewr) and vhf-1c-1gb (sgp), a plan of another family.
fn vultr_sells(world: &World) {
    // A network of the settings' description in each region but fra.
    world.set("curl-out.vpcs", &networks(&["sgp", "ewr", "ams", "hnd"]));
    world.set(
        "curl-out.regions",
        r#"{"regions":[{"id":"sgp"},{"id":"ewr"},{"id":"ams"},{"id":"hnd"},{"id":"fra"}]}"#,
    );
    world.set(
        "curl-out.plans",
        r#"{"plans":[{"id":"vc2-1c-2gb","locations":["sgp","ewr","ams","fra"]},{"id":"vc2-2c-4gb","locations":["ewr"]},{"id":"vhf-1c-1gb","locations":["sgp"]}]}"#,
    );
}

// What a plan is refused with, and nothing when it is made.
fn refusal(world: &World, region: Option<&str>, size: Option<&str>) -> String {
    let planned = world.engine().plan(&orchard_in(region, size));
    planned.err().map(|e| e.message).unwrap_or_default()
}

fn tofu_ran(world: &World) -> bool {
    !world.recorded("tofu-args").is_empty()
}

#[test]
fn a_region_or_size_vultr_does_not_sell_is_refused_in_the_plan_in_one_sentence_and_no_tofu_runs() {
    // (what the person gave, what the plan says; nothing when it is made)
    let rows = [
        (
            "a size in the settings' region",
            (None, Some("big")),
            r#"Vultr has no size "big" in region sgp"#,
        ),
        (
            "both wrong: the region is said",
            (Some("xyz"), Some("big")),
            r#"Vultr has no region "xyz""#,
        ),
        (
            "a size of another plan family sold there",
            (Some("sgp"), Some("vhf-1c-1gb")),
            "",
        ),
        (
            "a size of another plan family not sold there",
            (Some("ewr"), Some("vhf-1c-1gb")),
            r#"Vultr has no size "vhf-1c-1gb" in region ewr"#,
        ),
        (
            "the default size, not sold in the region given",
            (Some("hnd"), None),
            r#"Vultr has no size "vc2-1c-2gb" in region hnd"#,
        ),
        (
            "a region with no network",
            (Some("fra"), None),
            r#"no network described "private-net" in region fra (it is in ams, ewr, hnd, sgp): make one there at Vultr, with that description and a NAT gateway, or choose ams, ewr, hnd, sgp"#,
        ),
        (
            "a region Vultr lists with no more than its id",
            (Some("ams"), None),
            "",
        ),
    ];
    for (case, (region, size), said) in rows {
        let world = World::in_memory();
        vultr_sells(&world);

        let refused = refusal(&world, region, size);

        assert_eq!(refused, said, "{case}");
        assert_eq!(tofu_ran(&world), said.is_empty(), "{case}");
    }
}

#[test]
fn a_read_vultr_fails_or_answers_with_no_list_or_a_server_of_the_name_refuses_the_plan_and_a_longer_label_is_no_match()
 {
    let longer = r#"{"instances":[{"id":"i-78","label":"orchard-2"}]}"#;
    // (what the person gave, what Vultr answers for its servers, what the plan says)
    let rows = [
        ("the regions cannot be read", Some("sgp"), None, REFUSED),
        ("the servers come as no list", None, Some("{}"), NOT_A_LIST),
        ("a server under a longer label", None, Some(longer), ""),
        ("a server no state names", None, Some(HOLDS), HELD),
    ];
    for (case, region, servers, said) in rows {
        let world = World::in_memory();
        if let Some(body) = servers {
            world.set("curl-out.instances", body);
        }

        let refused = refusal(&world, region, None);

        assert_eq!(refused, said, "{case}");
        assert_eq!(tofu_ran(&world), said.is_empty(), "{case}");
    }
}

#[test]
fn vultr_is_asked_for_a_region_only_when_one_was_given_for_the_size_always_and_for_the_servers_by_name()
 {
    // (what the person gave, the addresses asked)
    let rows = [
        ("nothing", (None, None), vec![SERVERS, PLANS, VPCS]),
        (
            "a region",
            (Some("ewr"), None),
            vec![SERVERS, REGIONS, PLANS, VPCS],
        ),
        (
            "a size",
            (None, Some("vc2-1c-2gb")),
            vec![SERVERS, PLANS, VPCS],
        ),
    ];
    for (case, (region, size), asked) in rows {
        let world = World::in_memory();
        vultr_sells(&world);
        world.records_curl();

        world.engine().plan(&orchard_in(region, size)).unwrap();

        // The creation also asks Tailscale for a machine of the name, which is not this test's.
        let urls: BTreeSet<_> = world
            .curl_urls()
            .into_iter()
            .filter(|url| url.starts_with("https://api.vultr.com/"))
            .collect();
        assert_eq!(
            urls,
            asked.iter().map(|url| url.to_string()).collect(),
            "{case}"
        );
        let keys = world.recorded("curl-stdin");
        assert!(keys.lines().any(|line| line == BEARER), "{case}");
    }
}

#[test]
fn a_server_the_store_holds_asks_vultr_for_its_network_alone_and_keeps_its_own_refusal() {
    let world = World::in_memory();
    world.go_half_way();
    world.records_curl();

    let again = refusal(&world, Some("sgp"), None);
    let changed = refusal(&world, Some("ewr"), None);

    assert_eq!(again, "");
    assert_eq!(
        changed,
        "orchard was started in region sgp, size vc2-1c-2gb; its region and size cannot be changed"
    );
    // The toolchain row reads main's pin with curl too, which is not this test's.
    assert!(
        !world
            .curl_urls()
            .iter()
            .any(|url| url.starts_with("https://api.vultr.com/") && url != VPCS)
    );
}

#[test]
fn a_region_or_server_vultr_changed_after_the_plan_was_shown_ends_the_run_in_its_preparation() {
    // (what Vultr answers after the plan was shown, what the person gave, what the run says)
    let rows = [
        (
            "a region Vultr stopped selling",
            ("curl-out.regions", r#"{"regions":[{"id":"sgp"}]}"#),
            Some("ewr"),
            r#"Vultr has no region "ewr""#,
        ),
        (
            "a server Vultr came to hold",
            ("curl-out.instances", HOLDS),
            None,
            "Vultr already holds a server labelled orchard (id i-77)",
        ),
    ];
    for (case, (call, answer), region, said) in rows {
        let world = World::in_memory();
        world.vultr_lists();
        let engine = world.engine();
        let action = orchard_in(region, None);
        let shown = engine.plan(&action).unwrap();
        world.set(call, answer);
        let mut events = Vec::new();

        let refused = engine
            .run(&action, &shown, &mut |event| events.push(event), &|| false)
            .unwrap_err();

        assert!(
            refused.message.contains(said),
            "{case}: {}",
            refused.message
        );
        assert_eq!(events, [Event::Preparing], "{case}");
        assert_eq!(world.applies(), 0, "{case}");
    }
}

#[test]
fn a_plan_over_a_state_a_killed_run_left_looks_for_no_server_says_the_same_twice_and_stores_nothing()
 {
    let world = World::in_memory();
    world.records_curl();
    world.leave_next_state();
    let engine = world.engine();

    let plan = engine.plan(&orchard()).unwrap();
    let again = engine.plan(&orchard()).unwrap();

    assert_eq!(again, plan);
    assert!(
        !world
            .curl_urls()
            .iter()
            .any(|url| url.starts_with("https://api.vultr.com/") && url != VPCS),
        "no look for a server of that name"
    );
    assert!(world.row().is_none());
}

#[test]
fn what_a_killed_run_left_is_in_the_store_when_its_step_is_done_and_not_before() {
    let world = World::in_memory();
    world.go_half_way();
    world.leave_next_state();
    let engine = world.engine();
    let plan = engine.plan(&orchard()).unwrap();
    let mut serials = Vec::new();
    let mut watch = |event: Event| {
        if matches!(
            event,
            Event::StepStarted { step: 0 } | Event::StepDone { step: 0 }
        ) {
            serials.push(world.row().unwrap().state_serial);
        }
    };

    engine
        .run(&orchard(), &plan, &mut watch, &|| false)
        .unwrap();

    assert_eq!(serials, [1, 2]);
    assert!(!world.server_folder_exists());
}

#[test]
fn a_rest_that_cannot_follow_what_a_killed_run_left_fails_the_step_after_it_and_does_nothing_more()
{
    type Spoil = fn(&World, &mut drydock::engine::plan::Plan);
    // (what goes wrong after the record, what the failed step says)
    let rows: [(&str, Spoil, &str); 3] = [
        (
            "a rest that is not the plan shown",
            |_, shown| shown.steps[1].target = "other".into(),
            "the plan changed",
        ),
        (
            "a plan that cannot be made again",
            |world, _| world.plans_fail(),
            "tofu plan failed",
        ),
        (
            "a plan that cannot be kept for the apply",
            |world, _| world.saved_plans_fail(),
            "tofu plan failed",
        ),
    ];
    for (case, spoil, said) in rows {
        let world = World::in_memory();
        world.go_half_way();
        world.leave_next_state();
        let engine = world.engine();
        let mut shown = engine.plan(&orchard()).unwrap();
        spoil(&world, &mut shown);
        let mut events = Vec::new();

        let ending = engine.run(&orchard(), &shown, &mut |e| events.push(e), &|| false);

        assert_eq!(ending.unwrap(), Ending::Failed, "{case}");
        assert_eq!(
            story(&events),
            "start 0, done 0, start 1, failed 1, Failed",
            "{case}"
        );
        assert!(
            what_failed(&events).contains(said),
            "{case}: {}",
            what_failed(&events)
        );
        assert_eq!(
            world.row().unwrap().state_serial,
            2,
            "{case}: what was left is stored"
        );
    }
}

// The `-json` lines of an apply, one message each. A `diagnostic` is an error and a `warning`
// is a diagnostic of that severity.
fn says(messages: &[(&str, &str)]) -> String {
    let line = |(kind, text): &(&str, &str)| match *kind {
        "diagnostic" => {
            json!({"@message": text, "type": kind, "diagnostic": {"severity": "error"}})
        }
        "warning" => {
            json!({"@message": text, "type": "diagnostic", "diagnostic": {"severity": "warning"}})
        }
        _ => json!({"@message": text, "type": kind}),
    };
    let lines = messages.iter().map(|m| line(m).to_string());
    lines.collect::<Vec<_>>().join("\n")
}

// What step 0 started, said and ended with.
fn step_zero(events: &[Event]) -> Vec<String> {
    let said = |event: &Event| match event {
        Event::StepStarted { step: 0 } => Some("start".to_owned()),
        Event::Output { step: 0, line } => Some(line.clone()),
        Event::StepDone { step: 0 } => Some("done".to_owned()),
        Event::StepFailed { step: 0, .. } => Some("failed".to_owned()),
        _ => None,
    };
    events.iter().filter_map(said).collect()
}

#[test]
fn the_step_that_applies_reports_what_the_apply_said_between_its_start_and_its_end() {
    let ends_well = [
        ("apply_start", "x: Creating..."),
        ("version", "OpenTofu 1.8.0"),
        ("apply_complete", "x: Creation complete"),
    ];
    // (what the apply prints, whether it fails, what the step reported)
    let rows = [
        (
            "an apply that ends well",
            &ends_well[..],
            false,
            vec!["start", "x: Creating...", "x: Creation complete", "done"],
        ),
        (
            "an apply that fails",
            &[("diagnostic", "Error: no")],
            true,
            vec!["start", "Error: no", "failed"],
        ),
        (
            "an apply that warns and fails",
            &[
                ("warning", "Warning: Applied changes may be incomplete"),
                ("diagnostic", "Error: no"),
            ],
            true,
            vec!["start", "Error: no", "failed"],
        ),
    ];
    for (case, prints, fails, reported) in rows {
        let world = World::in_memory();
        world.apply_prints(&says(prints));
        if fails {
            world.set("apply-fails", "no");
        }

        let ran = world.go(&|| false);

        assert_eq!(step_zero(&ran.events), reported, "{case}");
    }
}

#[test]
fn no_token_the_apply_handles_and_no_credential_is_in_any_event_or_plan_of_a_run() {
    let world = World::in_memory();
    world.apply_prints(&format!(
        "{}\n{}\n{}",
        r#"{"@message":"Outputs: 1","type":"outputs","outputs":{"tunnel_run_token":{"sensitive":true,"value":"tok-8f3a"}}}"#,
        r#"{"@message":"Error: no","type":"diagnostic","diagnostic":{"severity":"error","summary":"no","detail":"tok-8f3a"}}"#,
        r#"{"@message":"x: Creating...","type":"apply_start","hook":{"resource":{"addr":"x"},"token":"tok-8f3a"}}"#,
    ));

    let ran = world.go(&|| false);

    assert_eq!(
        step_zero(&ran.events),
        ["start", "Error: no", "x: Creating...", "done"]
    );
    let everything = serde_json::to_string(&(&ran.plan, &ran.events)).unwrap();
    for secret in [
        "tok-8f3a",
        "vultr-value",
        "client-id-value",
        "client-secret-value",
        "private-login-key",
        "tskey-api-tok123",
    ] {
        assert!(!everything.contains(secret), "{secret}");
    }
}

fn lines(events: Vec<Event>) -> Vec<String> {
    let line = |event| match event {
        Event::Output { line, .. } => line,
        other => panic!("not a line: {other:?}"),
    };
    events.into_iter().map(line).collect()
}

#[test]
fn only_the_last_two_hundred_lines_of_a_step_are_reported_led_by_the_count_left_out() {
    let said = (1..=250).map(|n| format!("line {n}")).collect();

    let reported = lines(Event::output(0, said));

    assert_eq!(reported.len(), 201);
    assert_eq!(reported[..2], ["… 50 earlier lines", "line 51"]);
    assert_eq!(reported[200], "line 250");
}

#[test]
fn blank_lines_are_dropped_and_control_characters_are_replaced() {
    let said = ["bell\u{7} ring", "", "   "].map(String::from).to_vec();

    assert_eq!(lines(Event::output(0, said)), ["bell? ring"]);
}

#[test]
fn a_server_is_planned_with_its_own_region_and_the_network_looked_up_in_it() {
    for (asked, region) in [(None, "sgp"), (Some("ewr"), "ewr")] {
        let world = World::in_memory();
        vultr_sells(&world);

        assert_eq!(refusal(&world, asked, None), "");

        assert!(
            planned_with(&world, &format!("region={region}")),
            "{region}"
        );
        assert!(planned_with(&world, "network_by_region=true"), "{region}");
    }
}

#[test]
fn a_list_that_says_no_networks_region_refuses_no_server_and_the_description_alone_is_looked_up() {
    let world = World::in_memory();
    vultr_sells(&world);
    world.set(
        "curl-out.vpcs",
        r#"{"vpcs":[{"id":"v1","description":"private-net"}]}"#,
    );

    assert_eq!(refusal(&world, Some("ewr"), None), "");

    assert!(planned_with(&world, "network_by_region=false"));
}
