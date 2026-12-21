//! What `drydock-server plan` and `apply` print as a whole: one document, whatever the phases did.

mod common;

use std::fs;

use common::platform_world::{TOKEN, World, request};
use drydock_core::error::Error;
use drydock_core::request::{Did, Outcome};
use drydock_server::{Ctx, Phase, Report};

const CONVERGED: &str = r#"{"version":1,"steps":[],"notes":[],"failed":null}"#;
const BEFORE_CHECK: &str = r#"{"step":"bundle","did":"changed"},{"step":"tool","did":"changed"},{"step":"op-token","did":"created"},{"step":"profile","did":"changed"},{"step":"units","did":"changed"}"#;

fn platform_steps() -> String {
    format!(r#"{BEFORE_CHECK},{{"step":"op-check","did":"changed"}}"#)
}

// A phase that is due until its first apply, then converged.
fn due(ctx: &Ctx, name: &str) -> bool {
    !ctx.stage.join(name).exists()
}

fn done(ctx: &Ctx, name: &str) {
    fs::write(ctx.stage.join(name), "").unwrap();
}

fn plan_users(ctx: &Ctx, report: &mut Report) -> drydock_core::error::Result<()> {
    if due(ctx, "users-done") {
        report.step("tools", Did::Changed);
        report.step("sshd", Did::Changed);
    }
    Ok(())
}

fn apply_users(ctx: &Ctx, report: &mut Report) -> drydock_core::error::Result<()> {
    plan_users(ctx, report)?;
    done(ctx, "users-done");
    Ok(())
}

fn plan_tunnel(ctx: &Ctx, report: &mut Report) -> drydock_core::error::Result<()> {
    if due(ctx, "tunnel-done") {
        report.step("tunnel-token", Did::Created);
    }
    Ok(())
}

fn apply_tunnel(ctx: &Ctx, report: &mut Report) -> drydock_core::error::Result<()> {
    plan_tunnel(ctx, report)?;
    done(ctx, "tunnel-done");
    Ok(())
}

fn users_then_tunnel() -> [Phase; 2] {
    [
        Phase {
            name: "users",
            plan: plan_users,
            apply: apply_users,
        },
        Phase {
            name: "tunnel",
            plan: plan_tunnel,
            apply: apply_tunnel,
        },
    ]
}

// A users phase that does one step, then fails.
fn users_that_fails() -> [Phase; 2] {
    fn fails(_: &Ctx, report: &mut Report) -> drydock_core::error::Result<()> {
        report.step("tools", Did::Changed);
        Err(Error::failure("no way"))
    }
    let [_, tunnel] = users_then_tunnel();
    [
        Phase {
            name: "users",
            plan: fails,
            apply: fails,
        },
        tunnel,
    ]
}

fn document(steps: &str, failed: &str) -> String {
    format!(
        r#"{{"version":1,"steps":[{steps}],"notes":[],"failed":{failed}}}{}"#,
        "\n"
    )
}

#[test]
fn plan_and_apply_print_one_compact_line_that_reads_back_unchanged_and_exit_0() {
    type Setup = fn() -> World;
    let rows: [(&str, &str, Setup, bool); 4] = [
        ("converged plan", "plan", World::applied, false),
        ("converged apply", "apply", World::applied, false),
        ("fresh plan", "plan", World::new, false),
        (
            "failed apply",
            "apply",
            || {
                let world = World::new();
                world.flag("fail-check", "");
                world
            },
            true,
        ),
    ];
    for (case, command, setup, fails) in rows {
        let world = setup();

        let run = world.command(command, &request(fails.then_some(TOKEN)));

        assert_eq!(run.result, Ok(0), "{case}");
        let line = run.out.strip_suffix('\n').unwrap();
        assert!(!line.contains('\n'), "{case}: {}", run.out);
        let outcome = Outcome::parse(line).unwrap();
        assert_eq!(outcome.failed.is_some(), fails, "{case}");
        assert_eq!(serde_json::to_string(&outcome).unwrap(), line, "{case}");
    }
}

#[test]
fn a_request_that_cannot_be_read_exits_2_with_nothing_on_standard_output() {
    let rows = [
        ("empty input", ""),
        ("unknown field", r#"{"version":1,"apps":{},"extra":1}"#),
    ];
    for (case, input) in rows {
        for command in ["plan", "apply"] {
            let world = World::new();

            let run = world.command(command, input);

            assert_eq!(run.result.unwrap_err().code, 2, "{case} {command}");
            assert_eq!(run.out, "", "{case} {command}");
        }
    }
}

#[test]
fn a_plan_and_the_apply_after_it_print_the_steps_of_the_platform_users_and_tunnel_in_order_and_the_next_plan_prints_none()
 {
    let world = World::new();
    let steps = format!(
        r#"{},{{"step":"tools","did":"changed"}},{{"step":"sshd","did":"changed"}},{{"step":"tunnel-token","did":"created"}}"#,
        platform_steps()
    );
    let want = document(&steps, "null");
    let request = request(Some(TOKEN));

    let planned = world.command_with(&users_then_tunnel(), "plan", &request);
    let applied = world.command_with(&users_then_tunnel(), "apply", &request);
    let after = world.command_with(&users_then_tunnel(), "plan", &request);

    assert_eq!((planned.result, planned.out), (Ok(0), want.clone()));
    assert_eq!((applied.result, applied.out), (Ok(0), want));
    assert_eq!((after.result, after.out), (Ok(0), format!("{CONVERGED}\n")));
}

#[test]
fn the_first_failure_ends_the_run_and_keeps_the_steps_before_it() {
    let platform_steps = platform_steps();
    let failed = r#"{"step":"users","message":"no way"}"#;
    let steps = format!(r#"{platform_steps},{{"step":"tools","did":"changed"}}"#);
    for command in ["plan", "apply"] {
        let world = World::new();

        let run = world.command_with(&users_that_fails(), command, &request(Some(TOKEN)));

        assert_eq!(
            (run.result, run.out),
            (Ok(0), document(&steps, failed)),
            "{command}"
        );
    }
}

// A phase that leaves the journal as the stage's `journal-text` says (a folder when there is a
// `journal-is-folder`), and then fails when there is a `fails`.
fn leaves_the_journal(ctx: &Ctx, _: &mut Report) -> drydock_core::error::Result<()> {
    let journal = ctx.paths.journal();
    fs::create_dir_all(journal.parent().unwrap()).unwrap();
    if ctx.stage.join("journal-is-folder").exists() {
        fs::create_dir(&journal).unwrap();
    } else {
        fs::copy(ctx.stage.join("journal-text"), &journal).unwrap();
    }
    if ctx.stage.join("fails").exists() {
        return Err(Error::failure("no way"));
    }
    Ok(())
}

fn journal_phase() -> [Phase; 1] {
    [Phase {
        name: "users",
        plan: |_, _| Ok(()),
        apply: leaves_the_journal,
    }]
}

#[test]
fn an_apply_compacts_the_journal_whether_or_not_it_failed() {
    const OPEN_B: &str = "starting a\ndone a\nstarting b\n";
    const CLOSED: &str = "starting a\ndone a\n";
    // The journal the phase leaves, whether it fails, and the journal afterwards.
    let rows: [(&str, &str, bool, Option<&str>); 4] = [
        (
            "a failed run keeps its open step",
            OPEN_B,
            true,
            Some("starting b\n"),
        ),
        (
            "a run that went through keeps its open step",
            OPEN_B,
            false,
            Some("starting b\n"),
        ),
        ("a failed run with nothing open", CLOSED, true, None),
        (
            "a run that went through with nothing open",
            CLOSED,
            false,
            None,
        ),
    ];
    for (case, text, fails, want) in rows {
        let world = World::new();
        fs::write(world.stage().join("journal-text"), text).unwrap();
        if fails {
            fs::write(world.stage().join("fails"), "").unwrap();
        }

        let run = world.command_with(&journal_phase(), "apply", &request(Some(TOKEN)));

        let failed = Outcome::parse(&run.document()).unwrap().failed;
        assert_eq!(
            failed.map(|f| f.message),
            fails.then(|| "no way".to_owned()),
            "{case}"
        );
        assert_eq!(
            fs::read_to_string(world.paths().journal()).ok().as_deref(),
            want,
            "{case}"
        );
    }
}

#[test]
fn a_journal_that_cannot_be_compacted_fails_the_apply_unless_something_failed_first() {
    // Whether a phase fails first, and the failure: its step and the start of its message
    // (the journal's path when none is given).
    let rows: [(bool, &str, Option<&str>); 2] =
        [(false, "journal", None), (true, "users", Some("no way"))];
    for (fails, step, message) in rows {
        let world = World::new();
        fs::write(world.stage().join("journal-is-folder"), "").unwrap();
        if fails {
            fs::write(world.stage().join("fails"), "").unwrap();
        }

        let run = world.command_with(&journal_phase(), "apply", &request(Some(TOKEN)));

        let path = world.paths().journal().display().to_string();
        let (got_step, got_message) = run.failed();
        assert_eq!(got_step, step);
        assert!(
            got_message.starts_with(message.unwrap_or(&path)),
            "{got_message}"
        );
    }
}

#[test]
fn a_plan_leaves_the_journal_as_it_was_whoever_runs_it() {
    for not_root in [false, true] {
        let world = World::new();
        if not_root {
            world.flag("not-root", "");
        }
        let path = world.paths().journal();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, "starting a\ndone a\nstarting b\n").unwrap();

        world.command_with(&users_then_tunnel(), "plan", &request(Some(TOKEN)));

        assert_eq!(
            fs::read_to_string(&path).unwrap(),
            "starting a\ndone a\nstarting b\n",
            "not root: {not_root}"
        );
    }
}
