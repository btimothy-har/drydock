//! The Mac-to-server exchange, read and written as the two programs do.

use drydock_core::process::Secret;
use drydock_core::request::{Did, Outcome, Request, WireToken};
use serde_json::{Value, json};

const REQUEST: &str = include_str!("fixtures/request.json");
const OUTCOME: &str = include_str!("fixtures/outcome.json");

type Edit = fn(&mut Value);

fn edited(fixture: &str, edit: Edit) -> String {
    let mut value: Value = serde_json::from_str(fixture).unwrap();
    edit(&mut value);
    value.to_string()
}

#[test]
fn the_servers_sketched_result_reads_and_writes_back_unchanged() {
    let outcome = Outcome::parse(OUTCOME).unwrap();

    assert_eq!(outcome.steps.len(), 2);
    assert_eq!(outcome.steps[0].step.as_str(), "user");
    assert_eq!(outcome.steps[0].app.as_ref().unwrap().as_str(), "tally");
    assert_eq!(outcome.steps[0].did, Did::Created);
    assert_eq!(u32::from(outcome.steps[0].uid.unwrap()), 20001);
    assert_eq!(outcome.steps[1].step.as_str(), "baseline");
    assert_eq!(outcome.steps[1].app, None);
    assert_eq!(outcome.steps[1].did, Did::Unchanged);
    assert_eq!(outcome.steps[1].uid, None);
    assert_eq!(outcome.failed, None);
    assert_eq!(serde_json::to_string(&outcome).unwrap(), OUTCOME.trim_end());
}

#[test]
fn the_notes_of_a_result_are_read_as_text_lines() {
    let outcome = Outcome::parse(&edited(OUTCOME, |v| v["notes"] = json!(["a"]))).unwrap();

    assert_eq!(outcome.notes, ["a"]);
}

#[test]
fn a_failure_with_and_without_an_app_keeps_its_shape() {
    let with_app = r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"user","app":"tally","message":"useradd exited with status 9"}}"#;
    let without_app = r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"user","message":"useradd exited with status 9"}}"#;

    let failure = Outcome::parse(with_app).unwrap().failed.unwrap();
    assert_eq!(failure.step.as_str(), "user");
    assert_eq!(failure.app.unwrap().as_str(), "tally");
    assert_eq!(failure.message, "useradd exited with status 9");
    let outcome = Outcome::parse(without_app).unwrap();
    assert_eq!(outcome.failed.as_ref().unwrap().app, None);
    assert_eq!(serde_json::to_string(&outcome).unwrap(), without_app);
}

#[test]
fn a_result_breaking_a_rule_is_refused_and_the_error_names_the_cause() {
    let cases: [(&str, Edit, &str); 9] = [
        ("version 2", |v| v["version"] = json!(2), "version 2"),
        (
            "an unknown verb",
            |v| v["steps"][0]["did"] = json!("deleted"),
            "deleted",
        ),
        (
            "a uid below the range",
            |v| v["steps"][0]["uid"] = json!(19999),
            "19999",
        ),
        (
            "an upper-case step",
            |v| v["steps"][0]["step"] = json!("User"),
            "User",
        ),
        (
            "an upper-case app",
            |v| v["steps"][0]["app"] = json!("Tally"),
            "Tally",
        ),
        (
            "no failed key",
            |v| {
                v.as_object_mut().unwrap().remove("failed");
            },
            "failed",
        ),
        (
            "no notes key",
            |v| {
                v.as_object_mut().unwrap().remove("notes");
            },
            "notes",
        ),
        (
            "a note that is a number",
            |v| v["notes"] = json!([1]),
            "invalid type",
        ),
        (
            "an unknown key in a step",
            |v| v["steps"][0]["exit"] = json!(0),
            "exit",
        ),
    ];

    for (case, edit, named) in cases {
        let error = Outcome::parse(&edited(OUTCOME, edit)).unwrap_err();
        assert_eq!(error.code, 1, "{case}");
        assert!(error.message.contains(named), "{case}: {}", error.message);
    }
}

#[test]
fn the_request_reads_and_writes_back_unchanged_with_apps_in_name_order() {
    let request = Request::parse(REQUEST).unwrap();

    let names: Vec<&str> = request.apps.keys().map(|n| n.as_str()).collect();
    assert_eq!(names, ["lantern", "tally"]);
    let tally = &request.apps["tally"];
    assert_eq!(u32::from(tally.port), 18080);
    assert_eq!(tally.private.as_ref().unwrap().as_str(), "tally");
    let environment = tally.environment.as_ref().unwrap();
    assert_eq!(environment.as_str(), "6ijsqfxvdxlwjcpsx7yrzs3tka");
    assert_eq!(request.apps["lantern"].private, None);
    assert_eq!(request.tunnel_token, None);
    assert_eq!(serde_json::to_string(&request).unwrap(), REQUEST.trim_end());
}

#[test]
fn a_request_carries_the_services_of_an_app_which_may_share_its_port_but_no_other_apps() {
    let text = edited(REQUEST, |v| {
        v["apps"]["tally"]["services"] = json!({
            "docs": {"port": 18080, "private": null},
            "ui": {"port": 18099, "private": "tally-ui"},
        });
    });

    let request = Request::parse(&text).unwrap();

    let addresses: Vec<(u32, Option<&str>)> = (request.apps["tally"].addresses())
        .map(|(port, name)| (port.into(), name.map(|name| name.as_str())))
        .collect();
    assert_eq!(
        addresses,
        [
            (18080, Some("tally")),
            (18080, None),
            (18099, Some("tally-ui"))
        ]
    );
    assert_eq!(serde_json::to_value(&request).unwrap().to_string(), text);
    for (case, edit, said) in [
        (
            "the port of another app",
            (|v| {
                v["apps"]["tally"]["services"]["ui"]["port"] = v["apps"]["lantern"]["port"].clone()
            }) as Edit,
            "apps lantern and tally both use port",
        ),
        (
            "the private name of another app",
            |v| v["apps"]["lantern"]["private"] = json!("tally-ui"),
            "apps lantern and tally both use the private name tally-ui",
        ),
    ] {
        let refused = Request::parse(&edited(&text, edit)).unwrap_err();
        assert!(refused.message.starts_with(said), "{case}: {refused:?}");
    }
}

#[test]
fn a_request_with_tokens_writes_them_back_but_never_prints_them() {
    let text = edited(REQUEST, |v| {
        v["tunnel_token"] = json!("eyJh.b-c_d==");
        v["apps"]["tally"]["environment_token"] = json!("ops_abc123");
    });

    let request = Request::parse(&text).unwrap();

    let debug = format!("{request:?}");
    assert!(!debug.contains("eyJh") && !debug.contains("ops_abc123"));
    assert!(debug.contains("WireToken(..)"));
    let written: Value = serde_json::to_value(&request).unwrap();
    assert_eq!(written["tunnel_token"], "eyJh.b-c_d==");
    assert_eq!(written["apps"]["tally"]["environment_token"], "ops_abc123");
}

#[test]
fn a_request_with_a_volume_reads_and_writes_back_and_a_null_storage_is_none() {
    let none = Request::parse(REQUEST).unwrap();
    let text = edited(REQUEST, |v| {
        v["storage"] = json!({"volume": "pgdata", "serial": "sgp-0123456789abcd"});
    });

    let request = Request::parse(&text).unwrap();

    let storage = request.storage.as_ref().unwrap();
    assert_eq!(storage.volume.as_str(), "pgdata");
    assert_eq!(storage.serial.as_str(), "sgp-0123456789abcd");
    assert_eq!(
        serde_json::to_value(&request).unwrap()["storage"],
        json!({"volume": "pgdata", "serial": "sgp-0123456789abcd"})
    );
    assert_eq!(none.storage, None);
}

#[test]
fn a_secret_becomes_a_wire_token_only_when_it_is_a_token_and_the_error_never_repeats_it() {
    let good = Secret::token("ops_eyJ.abc-123".to_owned()).unwrap();
    let bad = Secret::text("has a space".to_owned()).unwrap();

    let sent = WireToken::from_secret(&good).unwrap();
    let error = WireToken::from_secret(&bad).unwrap_err();

    assert_eq!(
        serde_json::to_string(&sent).unwrap(),
        r#""ops_eyJ.abc-123""#
    );
    assert_eq!(
        error.message,
        "a token must be one or more of A-Za-z0-9._=+/-"
    );
}

#[test]
fn a_malformed_token_is_refused_without_repeating_it() {
    let text = edited(REQUEST, |v| v["tunnel_token"] = json!("has space"));

    let error = Request::parse(&text).unwrap_err();

    assert!(!error.message.contains("has space"), "{}", error.message);
}

#[test]
fn a_request_breaking_a_rule_is_refused_and_the_error_names_the_cause() {
    let cases: [(&str, Edit, &str); 14] = [
        (
            "a port below the range",
            |v| v["apps"]["tally"]["port"] = json!(9999),
            "9999",
        ),
        (
            "an upper-case app name",
            |v| {
                let tally = v["apps"]["tally"].take();
                v["apps"]["Tally"] = tally;
            },
            "Tally",
        ),
        (
            "a public name on an app",
            |v| v["apps"]["tally"]["public"] = json!("tally.example.test"),
            "public",
        ),
        ("a routes key", |v| v["routes"] = json!([]), "routes"),
        (
            "no Environment token key",
            |v| {
                let tally = v["apps"]["tally"].as_object_mut().unwrap();
                tally.remove("environment_token");
            },
            "environment_token",
        ),
        (
            "no storage key",
            |v| {
                v.as_object_mut().unwrap().remove("storage");
            },
            "storage",
        ),
        (
            "an empty disk serial",
            |v| v["storage"] = json!({"volume": "pgdata", "serial": ""}),
            "disk serial",
        ),
        (
            "a disk serial of 21 characters",
            |v| v["storage"] = json!({"volume": "pgdata", "serial": "a".repeat(21)}),
            "disk serial",
        ),
        (
            "an unknown key in the storage",
            |v| v["storage"] = json!({"volume": "pgdata", "serial": "S1", "mount": true}),
            "mount",
        ),
        ("version 2", |v| v["version"] = json!(2), "version 2"),
        (
            "an Environment id that op could take for an option",
            |v| v["apps"]["tally"]["environment"] = json!("--reveal"),
            "Environment id",
        ),
        (
            "two apps on one port",
            |v| v["apps"]["lantern"]["port"] = json!(18080),
            "apps lantern and tally both use port 18080",
        ),
        (
            "two apps on one private name",
            |v| v["apps"]["lantern"]["private"] = json!("tally"),
            "apps lantern and tally both use the private name tally",
        ),
        (
            "the Cloudflare API token",
            |v| v["cloudflare_api_token"] = json!("x"),
            "cloudflare_api_token",
        ),
    ];

    for (case, edit, named) in cases {
        let error = Request::parse(&edited(REQUEST, edit)).unwrap_err();
        assert_eq!(error.code, 1, "{case}");
        assert!(error.message.contains(named), "{case}: {}", error.message);
    }
}
