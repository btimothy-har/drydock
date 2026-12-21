//! The run token of a server's tunnel, read from the server's state with `tofu output`. A
//! stand-in `tofu` answers what the test scripted.

mod common;
mod tofu_rig;

use std::fs;

use drydock_core::process::{Cmd, Program, Secret};
use tofu_rig::{LANTERN, World, world};

// What a secret holds, seen as a `tofu` child's environment: the only way out of a `Secret`.
fn reveal(world: &World, secret: &Secret) -> String {
    let cmd = Cmd::new(Program::Tofu)
        .env_secret("TF_VAR_seen", secret)
        .unwrap();
    world.runner.run(cmd).unwrap();
    let count = world.recorded("count");
    let env = world.recorded(&format!("env.{}", count.trim()));
    let line = env.lines().find_map(|l| l.strip_prefix("TF_VAR_seen="));
    line.unwrap().to_owned()
}

#[test]
fn the_run_token_is_read_from_the_servers_state_and_goes_in_no_argument() {
    let outputs = |value: &str| {
        format!(
            r#"{{"server_name":{{"sensitive":false,"type":"string","value":"orchard"}},"tunnel_run_token":{{"sensitive":true,"type":"string","value":{value}}}}}"#
        )
    };
    let rows = [
        ("a token", outputs("\"eyJhIjoiYiJ9\""), Some("eyJhIjoiYiJ9")),
        ("null: no public app", outputs("null"), None),
        (
            "no such output",
            r#"{"server_name":{"value":"orchard"}}"#.to_owned(),
            None,
        ),
    ];

    for (case, out, expected) in rows {
        let world = world();
        fs::write(&world.state, "{}").unwrap();
        world.reply("1", &out, "", 0);
        world.reply("last", "", "", 0);

        let token = world.tofu(LANTERN).run_token().unwrap();

        assert_eq!(
            token.as_ref().map(|t| reveal(&world, t)).as_deref(),
            expected,
            "{case}"
        );
        let argv = world.recorded("argv.1");
        let state = format!("-state={}", world.state.display());
        assert_eq!(
            argv.lines().collect::<Vec<_>>(),
            ["output", "-json", "-no-color", state.as_str()],
            "{case}"
        );
    }
}

#[test]
fn there_is_no_run_token_and_no_tofu_before_the_state_exists() {
    let world = world();

    let token = world.tofu(LANTERN).run_token().unwrap();

    assert!(token.is_none());
    assert!(world.standins.recorded("count").is_none());
}

#[test]
fn a_failed_output_or_a_value_that_is_no_token_is_an_error_that_never_repeats_the_value() {
    let bad_value =
        r#"{"tunnel_run_token":{"sensitive":true,"type":"string","value":"s3cr3t value"}}"#;
    let rows = [
        (
            "tofu fails",
            "",
            "Error: boom\n",
            1,
            "tofu output failed: Error: boom",
        ),
        (
            "not a token",
            bad_value,
            "",
            0,
            "a token must be one or more of A-Za-z0-9._=+/-",
        ),
    ];

    for (case, out, err, status, expected) in rows {
        let world = world();
        fs::write(&world.state, "{}").unwrap();
        world.reply("last", out, err, status);

        let error = world.tofu(LANTERN).run_token().unwrap_err();

        assert_eq!(error.message, expected, "{case}");
    }
}
