//! Secrets that come from 1Password's items: any non-empty text, and a JSON template on
//! standard input that has them filled in.

mod common;

use common::{Standins, mac_running};
use drydock_core::process::{Cmd, Program, Secret};
use serde_json::json;

const VALUE: &str = "pass \"phrase\" \\ with\nlines";

#[test]
fn a_secret_text_is_any_non_empty_text() {
    let rows = [
        ("text of several lines", "a b\nc\n", true),
        ("empty", "", false),
    ];
    for (case, value, accepted) in rows {
        assert_eq!(Secret::text(value.to_owned()).is_ok(), accepted, "{case}");
    }
}

#[test]
fn a_template_with_its_secrets_filled_in_reaches_the_child_on_stdin_only() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\nd=${0%/*}\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/argv\"\ncat >\"$d/stdin\"\n",
    );
    let secret = Secret::text(VALUE.to_owned()).unwrap();
    let template =
        json!({"title": "t", "fields": [{"label": "token", "value": ""}], "note": "kept"});

    let cmd = Cmd::new(Program::Op)
        .arg("item")
        .stdin_json(template, &[("/fields/0/value", &secret)])
        .unwrap();
    mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    let sent: serde_json::Value =
        serde_json::from_str(&standins.recorded("stdin").unwrap()).unwrap();
    assert_eq!(
        sent,
        json!({"title": "t", "fields": [{"label": "token", "value": VALUE}], "note": "kept"})
    );
    assert_eq!(standins.recorded("argv").unwrap(), "item\n");
}

#[test]
fn a_fill_that_does_not_point_at_a_text_in_the_template_is_refused_without_the_value() {
    let secret = Secret::text(VALUE.to_owned()).unwrap();
    let template = json!({"count": 3});
    let rows = [("a missing place", "/nope"), ("a number", "/count")];

    for (case, pointer) in rows {
        let error = Cmd::new(Program::Op)
            .stdin_json(template.clone(), &[(pointer, &secret)])
            .unwrap_err();

        assert_eq!(error.code, 1, "{case}");
        assert!(error.message.contains(pointer), "{case}");
        assert!(!error.message.contains("phrase"), "{case}");
    }
}

#[test]
fn a_secret_that_is_not_text_is_refused_as_a_fill() {
    let standins = Standins::new();
    let op = standins.script("op", "#!/bin/sh\nprintf '\\377\\376'\n");
    let secret = mac_running("DRYDOCK_OP", op)
        .run_secret(Cmd::new(Program::Op))
        .unwrap();

    let error = Cmd::new(Program::Op)
        .stdin_json(json!({"a": ""}), &[("/a", &secret)])
        .unwrap_err();

    assert_eq!(error.message, "a secret filled into a template is not text");
}
