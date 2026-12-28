//! The token of each app's service account in `plan` and `apply`, and the note of an app whose
//! secrets do not come: the tokens phase with the platform and the users phase, on a scratch root.

mod common;

use std::fs;

use common::platform_world::{ALL_STEPS, KEY, NOT_FAILED, Run, World, doc, fail, mode, read};
use drydock_core::error::Error;
use drydock_core::request::Outcome;
use drydock_core::types::AppName;
use drydock_server::{Ctx, PHASES, Phase, Report};
use serde_json::{Value, json};

const TOKEN: &str = "ops_tok-1.A_b=+/z";
const OTHER_TOKEN: &str = "ops_tok-2.C_d=+/y";

fn app(name: &str) -> AppName {
    name.to_owned().try_into().unwrap()
}

fn step(app: &str, did: &str) -> String {
    format!(r#"{{"step":"app-token","app":"{app}","did":"{did}"}}"#)
}

/// A request for the named apps, each with an Environment unless `without` one, and its token.
fn request(apps: &[(&str, Option<&str>)], without: &[&str]) -> String {
    let apps: serde_json::Map<String, Value> = apps
        .iter()
        .enumerate()
        .map(|(n, (app, token))| {
            let environment = (!without.contains(app)).then(|| format!("env{app}"));
            let wanted = json!({
                "login_key": KEY, "port": 18080 + n, "private": null,
                "environment": environment, "environment_token": token,
            });
            ((*app).to_owned(), wanted)
        })
        .collect();
    json!({"version": 1, "apps": apps, "tunnel_token": null, "storage": null}).to_string()
}

/// A server whose platform is done, with alpha and zulu live in its state, each with an
/// Environment, and their secrets folders made and empty.
fn server() -> World {
    let world = World::applied();
    set_state(&world, &["alpha", "zulu"]);
    for app in ["alpha", "zulu"] {
        let folder = world.paths().secrets_dir().join(format!("app-{app}"));
        fs::create_dir_all(folder).unwrap();
    }
    world
}

fn set_state(world: &World, with_environment: &[&str]) {
    let state = include_str!("../../drydock-core/tests/fixtures/state.json");
    let mut state: Value = serde_json::from_str(state).unwrap();
    for app in with_environment {
        state["apps"][app]["environment"] = json!(format!("env{app}"));
    }
    let file = world.paths().state_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, state.to_string()).unwrap();
}

fn run(world: &World, command: &str, request: &str) -> Run {
    let tokens = PHASES.iter().find(|p| p.name == "app-tokens").unwrap();
    let tokens = Phase {
        name: tokens.name,
        plan: tokens.plan,
        apply: tokens.apply,
    };
    world.command_with(&[tokens], command, request)
}

fn outcome(run: &Run) -> Outcome {
    Outcome::parse(&run.document()).unwrap()
}

fn steps(run: &Run) -> Vec<String> {
    let steps = outcome(run).steps;
    steps
        .iter()
        .map(|s| serde_json::to_string(s).unwrap())
        .collect()
}

fn put_token(world: &World, name: &str, token: &str) {
    let file = world.paths().app_token(&app(name));
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, format!("{token}\n")).unwrap();
}

/// As the unit does for an app it could read.
fn put_secrets(world: &World, name: &str) {
    let folder = world.paths().secrets_dir().join(format!("app-{name}"));
    fs::write(folder.join("secrets.env"), "").unwrap();
}

#[test]
fn a_token_is_placed_when_it_is_missing_or_differs_and_one_not_sent_leaves_the_file() {
    // the case, the token on the server, the token sent, the step planned and done, the token after
    let rows = [
        ("missing", None, Some(TOKEN), Some("created"), TOKEN),
        ("the same", Some(TOKEN), Some(TOKEN), None, TOKEN),
        (
            "another",
            Some(TOKEN),
            Some(OTHER_TOKEN),
            Some("changed"),
            OTHER_TOKEN,
        ),
        ("none sent", Some(TOKEN), None, None, TOKEN),
    ];
    for (case, held, sent, did, after) in rows {
        let world = server();
        if let Some(held) = held {
            put_token(&world, "alpha", held);
        }
        put_token(&world, "zulu", TOKEN);
        let request = request(&[("alpha", sent), ("zulu", None)], &[]);
        let before = world.snapshot();

        let planned = run(&world, "plan", &request);
        assert_eq!(world.snapshot(), before, "{case}: a plan changed something");
        let applied = run(&world, "apply", &request);

        let want: Vec<String> = did.iter().map(|did| step("alpha", did)).collect();
        assert_eq!(steps(&planned), want, "{case}");
        assert_eq!(steps(&applied), want, "{case}");
        let file = world.paths().app_token(&app("alpha"));
        assert_eq!(read(&file), format!("{after}\n"), "{case}");
        assert_eq!(
            steps(&run(&world, "plan", &request)),
            Vec::<String>::new(),
            "{case}"
        );
    }
}

#[test]
fn a_placed_token_is_private_to_drydock_and_starts_the_count_of_its_own_app_again() {
    let world = server();
    let tries = |name: &str| world.paths().secrets_tries(&app(name));
    fs::create_dir_all(world.paths().secrets_guard_dir()).unwrap();
    fs::write(tries("alpha"), "1\n").unwrap();
    fs::write(tries("zulu"), "1\n").unwrap();
    put_token(&world, "zulu", TOKEN);

    run(
        &world,
        "apply",
        &request(&[("alpha", Some(TOKEN)), ("zulu", Some(TOKEN))], &[]),
    )
    .ok();

    let file = world.paths().app_token(&app("alpha"));
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    assert!(!tries("alpha").exists());
    assert!(tries("zulu").exists());
}

#[test]
fn a_missing_token_that_is_not_sent_is_planned_and_then_noted_and_the_other_app_goes_on() {
    let world = server();
    let request = request(&[("alpha", None), ("zulu", Some(TOKEN))], &[]);

    let planned = run(&world, "plan", &request);
    let applied = run(&world, "apply", &request);

    assert_eq!(
        steps(&planned),
        [step("alpha", "created"), step("zulu", "created")]
    );
    assert_eq!(steps(&applied), [step("zulu", "created")]);
    let notes = outcome(&applied).notes;
    assert_eq!(notes.len(), 1, "{notes:?}");
    assert!(
        notes[0].starts_with("alpha: the server has no token"),
        "{notes:?}"
    );
}

#[test]
fn an_app_that_goes_or_loses_its_environment_loses_its_token() {
    let rows = [
        ("the app goes", request(&[("zulu", None)], &[])),
        (
            "its Environment goes",
            request(&[("alpha", None), ("zulu", None)], &["alpha"]),
        ),
    ];
    for (case, request) in rows {
        let world = server();
        put_token(&world, "alpha", TOKEN);
        put_token(&world, "zulu", TOKEN);

        let planned = run(&world, "plan", &request);
        let applied = run(&world, "apply", &request);

        assert_eq!(steps(&planned), [step("alpha", "removed")], "{case}");
        assert_eq!(steps(&applied), [step("alpha", "removed")], "{case}");
        assert!(!world.paths().app_token(&app("alpha")).exists(), "{case}");
        assert!(world.paths().app_token(&app("zulu")).exists(), "{case}");
        assert_eq!(
            steps(&run(&world, "plan", &request)),
            Vec::<String>::new(),
            "{case}"
        );
    }
}

#[test]
fn a_token_left_by_an_apply_that_stopped_before_the_app_was_recorded_is_removed_by_the_next() {
    let world = World::applied();
    let tokens = PHASES.iter().find(|p| p.name == "app-tokens").unwrap();
    let phases = [
        Phase {
            name: tokens.name,
            plan: tokens.plan,
            apply: tokens.apply,
        },
        Phase {
            name: "users",
            plan: |_, _| Ok(()),
            apply: |_, _| Err(Error::failure("no way")),
        },
    ];
    world.command_with(&phases, "apply", &request(&[("alpha", Some(TOKEN))], &[]));
    let folder = world.paths().app_tokens_dir();
    // As a write that was killed leaves it.
    fs::write(folder.join(".tmp.abc123"), TOKEN).unwrap();
    assert!(folder.join("alpha").exists());
    let without = request(&[], &[]);

    let planned = run(&world, "plan", &without);
    let applied = run(&world, "apply", &without);

    assert_eq!(steps(&planned), [step("alpha", "removed")]);
    assert_eq!(steps(&applied), [step("alpha", "removed")]);
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 0);
}

#[test]
fn the_apply_starts_the_secrets_unit_last_when_an_app_with_a_token_has_no_secrets_file() {
    type Setup = fn(&World);
    let rows: [(&str, Setup, bool); 4] = [
        (
            "an app has no file",
            |world| put_secrets(world, "zulu"),
            true,
        ),
        (
            "every app has its file",
            |world| {
                put_secrets(world, "alpha");
                put_secrets(world, "zulu");
            },
            false,
        ),
        (
            "no app has an Environment",
            |world| set_state(world, &[]),
            false,
        ),
        (
            "the app without a file has no token",
            |world| {
                put_secrets(world, "zulu");
                fs::remove_file(world.paths().app_token(&app("alpha"))).unwrap();
            },
            false,
        ),
    ];
    for (case, setup, starts) in rows {
        let world = server();
        put_token(&world, "alpha", TOKEN);
        put_token(&world, "zulu", TOKEN);
        setup(&world);
        let phase = Phase {
            name: "writes",
            plan: |_, _| Ok(()),
            apply: |ctx: &Ctx, _: &mut Report| {
                fs::write(ctx.paths.root().join("phase-ran"), "").unwrap();
                Ok(())
            },
        };

        world
            .command_with(&[phase], "apply", &common::platform_world::request())
            .ok();

        let started = if starts { "yes\n" } else { "" };
        assert_eq!(world.log("start-after-phase"), started, "{case}");
    }
}

#[test]
fn secrets_that_do_not_come_are_a_note_naming_the_app_and_not_a_failure() {
    let rows = [
        ("75", "the server tries again every 10 minutes"),
        ("74", "the server does not try again by itself"),
    ];
    for (status, said) in rows {
        let world = server();
        put_token(&world, "alpha", TOKEN);
        put_token(&world, "zulu", TOKEN);
        put_secrets(&world, "zulu");
        world.flag("start-fails", "");
        world.flag("main-status", format!("{status}\n"));

        let applied = outcome(&world.apply());

        assert_eq!(applied.failed, None, "{status}");
        assert_eq!(applied.notes.len(), 1, "{status}: {:?}", applied.notes);
        let note = &applied.notes[0];
        assert!(
            note.starts_with("alpha: ") && note.contains(said),
            "{status}: {note}"
        );
    }
}

#[test]
fn a_secrets_unit_that_cannot_run_is_a_failure_of_the_step_secrets() {
    for status in ["1", "203"] {
        let world = server();
        put_token(&world, "alpha", TOKEN);
        world.flag("start-fails", "");
        world.flag("main-status", format!("{status}\n"));

        let applied = world.apply();

        let failed = fail("secrets", "systemctl start drydock-secrets.service failed");
        assert_eq!(applied.document(), doc(&[], &failed), "{status}");
    }
}

#[test]
fn a_server_without_secrets_gets_no_step_note_or_file_for_them_and_starts_no_unit() {
    let world = World::new();
    let request = request(&[("alpha", None)], &["alpha"]);

    let applied = run(&world, "apply", &request);

    assert_eq!(applied.document(), doc(&ALL_STEPS, NOT_FAILED));
    assert!(!world.paths().app_tokens_dir().exists());
    assert_eq!(world.log("start-after-phase"), "");
}

#[test]
fn a_token_is_in_no_argument_environment_or_output_and_in_no_file_but_its_own() {
    let world = server();
    put_token(&world, "alpha", OTHER_TOKEN);
    let request = request(&[("alpha", Some(TOKEN)), ("zulu", Some(TOKEN))], &[]);

    let planned = run(&world, "plan", &request);
    let applied = run(&world, "apply", &request);

    for text in [
        &planned.out,
        &applied.out,
        &world.log("calls"),
        &world.log("env"),
    ] {
        assert!(!text.contains(TOKEN) && !text.contains(OTHER_TOKEN));
    }
    let holding: Vec<String> = world
        .snapshot()
        .into_iter()
        .filter(|(_, what)| what.contains(TOKEN))
        .map(|(path, _)| path)
        .collect();
    let folder = "home/drydock/.config/drydock/app-tokens";
    assert_eq!(
        holding,
        [format!("{folder}/alpha"), format!("{folder}/zulu")]
    );
}

#[test]
fn a_refused_request_repeats_no_token_it_carried_and_changes_nothing() {
    for (case, token, extra) in [
        ("a token outside the set", "a b", false),
        ("a good token beside an unknown key", TOKEN, true),
    ] {
        let world = server();
        let before = world.snapshot();
        let mut text: Value =
            serde_json::from_str(&request(&[("alpha", Some(token))], &[])).unwrap();
        if extra {
            text["extra"] = 1.into();
        }

        let run = run(&world, "apply", &text.to_string());

        let error = run.result.unwrap_err();
        assert_eq!(error.code, 2, "{case}");
        assert!(!error.message.contains(token), "{case}: {}", error.message);
        assert_eq!((run.out.as_str(), world.snapshot()), ("", before), "{case}");
    }
}
