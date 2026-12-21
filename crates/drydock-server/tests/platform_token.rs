//! The run token in `plan` and `apply`: a refused request does not repeat it, and it reaches no
//! argument, environment or output of a child, whatever the apply came to.

mod common;

use common::platform_world::{TOKEN, World, request};

#[test]
fn a_refused_request_names_no_token_it_carried_and_changes_nothing() {
    let rows = [
        ("a token outside the set", "a b", false),
        ("a good token beside an unknown key", TOKEN, true),
    ];

    for (case, token, unknown_key) in rows {
        let world = World::new();
        let before = world.snapshot();
        let mut text: serde_json::Value = serde_json::from_str(&request(Some(token))).unwrap();
        if unknown_key {
            text["extra"] = 1.into();
        }

        let run = world.command("apply", &text.to_string());

        let error = run.result.unwrap_err();
        assert_eq!(error.code, 2, "{case}");
        assert!(error.message.starts_with("request: "), "{case}");
        assert!(!error.message.contains(token), "{case}: {}", error.message);
        assert_eq!(run.out, "", "{case}");
        assert_eq!(world.snapshot(), before, "{case}");
    }
}

#[test]
fn the_token_is_in_no_argument_of_any_child() {
    let world = World::applied();

    assert!(!world.log("calls").contains(TOKEN));
}

#[test]
fn the_token_is_in_no_environment_of_any_child() {
    let world = World::applied();

    assert!(!world.log("env").contains(TOKEN));
}

#[test]
fn the_token_is_in_no_output_whatever_the_apply_came_to() {
    let rows = [
        ("the check passes", None),
        ("the check is refused", Some(("fail-check", ""))),
        ("the setup script fails", Some(("setup-exit", "3"))),
    ];

    for (case, flag) in rows {
        let world = World::new();
        if let Some((name, content)) = flag {
            world.flag(name, content);
        }

        let run = world.apply(TOKEN);

        assert!(!run.out.contains(TOKEN), "{case}");
    }
}

#[test]
fn a_plan_given_both_tokens_lists_the_same_steps_writes_nothing_and_prints_neither() {
    const TUNNEL_TOKEN: &str = "tun_tok-2.B_c=+/y";
    let world = World::new();
    let without = world.plan();
    let before = world.snapshot();
    let mut text: serde_json::Value = serde_json::from_str(&request(Some(TOKEN))).unwrap();
    text["tunnel_token"] = TUNNEL_TOKEN.into();

    let run = world.command("plan", &text.to_string());

    assert_eq!(run.result, Ok(0));
    assert_eq!(run.document(), without);
    assert_eq!(world.snapshot(), before);
    assert!(!run.out.contains(TOKEN) && !run.out.contains(TUNNEL_TOKEN));
}
