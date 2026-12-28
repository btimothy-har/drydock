//! A state file the program cannot read, and standard input that is no request: both are
//! refused before anything changes.

mod common;

use std::fs;

use common::platform_world::{World as PlatformWorld, doc, fail, request};
use common::world::World;
use drydock_core::state::State;

const UNKNOWN_VERSION: &str = r#"{"version":2,"apps":{}}"#;
// What a program meets whose release knows fewer fields than the one that wrote the file.
const UNKNOWN_FIELD: &str = r#"{"version":1,"vault":null,"drydock_commit":"0000000000000000000000000000000000000000","cloudflare_hash":null,"apps":{"alpha":{"uid":20000,"secrets_item":null,"later":"x","private":[],"retired":false}}}"#;

#[test]
fn an_unreadable_state_is_a_failure_of_the_step_state_in_a_plan_and_an_apply_and_nothing_changes() {
    let rows = [
        ("plan", "plan", false, UNKNOWN_VERSION, "version 2"),
        ("apply", "apply", false, UNKNOWN_VERSION, "version 2"),
        (
            "plan by an ordinary user",
            "plan",
            true,
            UNKNOWN_VERSION,
            "version 2",
        ),
        (
            "apply over a field it does not know",
            "apply",
            false,
            UNKNOWN_FIELD,
            "`later`",
        ),
    ];
    for (case, command, ordinary, text, named) in rows {
        let world = PlatformWorld::new();
        if ordinary {
            world.flag("not-root", "");
        }
        let state = world.paths().state_file();
        fs::create_dir_all(state.parent().unwrap()).unwrap();
        fs::write(&state, text).unwrap();
        let before = world.snapshot();
        let message = State::load(&state).unwrap_err().message;
        assert!(
            message.starts_with(&state.display().to_string()),
            "{case}: {message}"
        );
        assert!(message.contains(named), "{case}: {message}");

        let run = world.command(command, &request());

        assert_eq!(run.result, Ok(0), "{case}");
        assert_eq!(run.document(), doc(&[], &fail("state", &message)), "{case}");
        assert_eq!(world.snapshot(), before, "{case}");
        assert_eq!(world.log("calls"), "", "{case}: a program was run");
    }
}

#[test]
#[rustfmt::skip]
fn standard_input_that_is_no_request_is_refused_by_plan_and_apply_saying_so() {
    let multibyte_over_the_limit = "é".repeat(524_289).into_bytes();
    let rows: &[(&str, &[u8], &str)] = &[
        ("nothing on standard input", b"", "request: standard input is empty; plan and apply read the request on standard input"),
        ("only a newline", b"\n", "request: standard input is empty; plan and apply read the request on standard input"),
        ("bytes that are not UTF-8", b"\xff\xfe{}", "request: standard input is not UTF-8 text"),
        ("one byte over the limit", &[b' '; 1_048_577], "request: larger than 1048576 bytes"),
        ("fewer characters than the limit but more bytes", &multibyte_over_the_limit, "request: larger than 1048576 bytes"),
    ];
    for command in ["plan", "apply"] {
        for (name, input, message) in rows {
            let world = World::new();
            let before = world.snapshot();

            let (result, out) = world.run(command, input);

            let error = result.unwrap_err();
            assert_eq!((error.code, error.message.as_str()), (2, *message), "{command}: {name}");
            assert_eq!(out, "", "{command}: {name}");
            assert_eq!(world.snapshot(), before, "{command}: {name}");
        }
    }
}
