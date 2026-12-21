//! `drydock-server plan` and `apply` on a scratch root, with stand-ins for `runuser`, `systemctl`
//! and the tool. The `runuser` stand-in runs its command as the current user and marks it
//! as run by `drydock`; every other stand-in refuses to run without that mark.

mod common;

use std::fs::{self, Permissions};
use std::os::unix::fs::{PermissionsExt, symlink};
use std::process::Command;

use common::platform_world::*;
use drydock_core::error::{Error, Result};
use drydock_server::{Ctx, Phase, Report};

#[test]
fn a_server_with_nothing_done_is_due_every_step_in_the_order_of_the_apply() {
    let world = World::new();

    assert_eq!(world.plan(), doc(&ALL_STEPS, NOT_FAILED));
}

#[test]
fn a_plan_changes_no_file() {
    let world = World::new();
    let before = world.snapshot();

    world.plan();

    assert_eq!(world.snapshot(), before);
}

#[test]
fn a_plan_reads_every_file_of_drydock_through_runuser() {
    let world = World::new();

    world.plan();

    let calls = world.calls("runuser");
    let paths = world.paths();
    let files = [
        paths.op_env(),
        paths.applied_commit(),
        paths.op_checked(),
        world.unit_link(),
    ];
    for file in files {
        let named = calls
            .iter()
            .any(|call| call.contains(file.to_str().unwrap()));
        assert!(named, "no runuser call names {file:?}: {calls:?}");
    }
}

#[test]
fn a_command_line_that_is_not_plan_or_apply_of_a_stage_is_a_usage_error() {
    let world = World::new();
    let rows: [(&str, &[&str]); 6] = [
        ("no command", &[]),
        ("an unknown command", &["frobnicate"]),
        ("plan without a stage", &["plan"]),
        (
            "a stage that is not absolute",
            &["plan", "--stage", "stage"],
        ),
        (
            "a stage with a parent folder",
            &["apply", "--stage", "/a/../b"],
        ),
        ("a stray argument", &["plan", "--stage", "/a", "extra"]),
    ];

    for (case, args) in rows {
        let run = world.run(args, "");
        assert_eq!(run.result.map_err(|e| e.code), Err(2), "{case}");
    }
}

#[test]
fn the_first_apply_reports_every_step_in_order_in_one_line_and_not_the_answer_of_1password() {
    let world = World::new();

    let run = world.apply(TOKEN);

    assert_eq!(run.document(), doc(&ALL_STEPS, NOT_FAILED));
    assert!(!run.out.contains(ANSWER));
}

#[test]
fn the_first_apply_leaves_the_bundle_the_tool_link_the_token_the_unit_and_both_markers() {
    let world = World::applied();
    let paths = world.paths();
    let bundle = paths.bundle_dir();

    assert_eq!(read(bundle.join("COMMIT")), format!("{SHA}\n"));
    assert_eq!(mode(bundle.join("setup.sh")), 0o755);
    let tool = fs::read_link(paths.tool_link()).unwrap();
    assert_eq!(tool, world.root().join("nix/store/abc-drydock"));
    assert_eq!(fs::read_link(paths.gcroot_link()).unwrap(), tool);
    assert_eq!(
        read(paths.op_env()),
        format!("OP_SERVICE_ACCOUNT_TOKEN={TOKEN}\n")
    );
    assert_eq!(mode(paths.op_env()), 0o600);
    assert_eq!(mode(paths.op_env().parent().unwrap()), 0o700);
    let unit = bundle.join("units/drydock-secrets.service");
    assert_eq!(fs::read_link(world.unit_link()).unwrap(), unit);
    assert!(world.wants_link().exists());
    assert_eq!(read(paths.applied_commit()), format!("{SHA}\n"));
    assert!(paths.op_checked().exists());
}

#[test]
fn a_second_plan_and_apply_report_no_step_and_change_no_file_and_run_nothing() {
    let world = World::applied();
    let before = world.snapshot();
    let ran = world.steps();

    let plan = world.plan();
    let apply = world.apply(TOKEN);

    assert_eq!(plan, doc(&[], NOT_FAILED));
    assert_eq!(apply.document(), doc(&[], NOT_FAILED));
    assert_eq!(world.snapshot(), before);
    assert_eq!(world.steps(), ran);
}

#[test]
fn a_token_file_that_exists_is_never_rewritten() {
    let world = World::new();
    let op_env = world.paths().op_env();
    fs::create_dir_all(op_env.parent().unwrap()).unwrap();
    fs::write(&op_env, "OP_SERVICE_ACCOUNT_TOKEN=old-token\n").unwrap();

    let run = world.apply(TOKEN);

    let steps = [BUNDLE, TOOL_STEP, PROFILE, UNITS, OP_CHECK];
    assert_eq!(run.document(), doc(&steps, NOT_FAILED));
    assert_eq!(read(&op_env), "OP_SERVICE_ACCOUNT_TOKEN=old-token\n");
}

#[test]
fn a_replaced_token_is_due_with_its_proof_and_is_placed_and_proved_by_the_apply() {
    let world = World::applied();
    fs::remove_file(world.paths().op_env()).unwrap();

    let run = world.apply("ops_other-2");

    assert_eq!(run.document(), doc(&[OP_TOKEN, OP_CHECK], NOT_FAILED));
    assert!(world.paths().op_checked().exists());
    assert_eq!(world.plan(), doc(&[], NOT_FAILED));
}

#[test]
fn a_placed_token_voids_the_proof_even_when_the_check_then_refuses_it() {
    let world = World::applied();
    fs::remove_file(world.paths().op_env()).unwrap();
    world.flag("fail-check", "");

    let run = world.apply("ops_other-2");

    run.document();
    assert_eq!(world.plan(), doc(&[OP_CHECK], NOT_FAILED));
}

#[test]
fn a_token_folder_that_exists_with_a_looser_mode_is_made_private() {
    let world = World::new();
    let folder = world.paths().op_env().parent().unwrap().to_owned();
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, Permissions::from_mode(0o755)).unwrap();

    world.apply(TOKEN).ok();

    assert_eq!(mode(folder), 0o700);
}

#[test]
fn the_apply_runs_setup_then_enables_the_unit_then_asks_1password_each_as_drydock() {
    let world = World::applied();
    let root = world.root().display().to_string();
    let home = world.home().display().to_string();
    let uid = Command::new("id").arg("-u").output().unwrap().stdout;
    let uid = String::from_utf8(uid).unwrap();
    let runtime = format!("HOME={home} XDG_RUNTIME_DIR=/run/user/{}", uid.trim());
    let unit = format!("{root}/usr/local/lib/drydock/units/drydock-secrets.service");
    let path =
        format!("{home}/.nix-profile/bin:{root}/nix/var/nix/profiles/default/bin:/usr/bin:/bin");

    assert_eq!(
        world.steps(),
        [
            format!("setup.sh HOME={home} USER=drydock LOGNAME=drydock PATH={path}"),
            format!("systemctl --user daemon-reload {runtime}"),
            format!("systemctl --user enable {unit} {runtime}"),
            format!("drydock-server secrets check DRYDOCK_ROOT={root}"),
        ]
    );
}

#[test]
fn the_setup_script_is_given_nothing_on_its_standard_input() {
    let world = World::applied();

    assert_eq!(read(world.dir.join("log/setup-stdin")), "");
}

#[test]
fn a_garbage_collector_root_that_cannot_be_made_leaves_the_tool_link_unmade() {
    let world = World::new();
    let gcroots = world.root().join("nix/var/nix/gcroots");
    fs::remove_dir(&gcroots).unwrap();
    fs::write(&gcroots, "").unwrap();

    let run = world.apply(TOKEN);

    let (step, message) = run.failed();
    assert_eq!(step, "platform");
    assert!(message.contains("cannot link the tool"), "{message}");
    assert!(fs::symlink_metadata(world.paths().tool_link()).is_err());
}

#[test]
fn a_setup_script_that_fails_stops_the_apply_with_no_marker_and_no_unit_started() {
    let world = World::new();
    world.flag("setup-exit", "3");

    let run = world.apply(TOKEN);

    let failed = fail("platform", "setup.sh failed (exit 3)");
    assert_eq!(run.document(), doc(&[BUNDLE, TOOL_STEP, OP_TOKEN], &failed));
    assert!(!world.paths().applied_commit().exists());
    assert!(world.calls("systemctl").is_empty());
    assert_eq!(world.plan(), doc(&[PROFILE, UNITS, OP_CHECK], NOT_FAILED));
}

#[test]
fn a_failed_setup_script_names_the_end_of_what_it_said_on_stderr_in_the_error() {
    let numbered: String = (1..=25).map(|n| format!("line {n}\n")).collect();
    let last_20: Vec<String> = (6..=25).map(|n| format!("line {n}")).collect();
    let rows = [
        (
            "one line",
            b"home-manager: no space left\n".to_vec(),
            "home-manager: no space left".to_owned(),
        ),
        (
            "more than 20 lines",
            numbered.into_bytes(),
            last_20.join("\n"),
        ),
        (
            "more than 2000 bytes",
            [vec![b'a'; 1000], vec![b'b'; 2000]].concat(),
            "b".repeat(2000),
        ),
        (
            "bytes that are not utf-8",
            b"bad \xff byte\n".to_vec(),
            "bad \u{fffd} byte".to_owned(),
        ),
        ("nothing", Vec::new(), String::new()),
    ];

    for (case, stderr, tail) in rows {
        let world = World::new();
        world.flag("setup-exit", "3");
        world.flag("setup-stderr", stderr);

        let run = world.apply(TOKEN);

        let said = if tail.is_empty() {
            "setup.sh failed (exit 3)".to_owned()
        } else {
            format!("setup.sh failed (exit 3)\n{tail}")
        };
        let steps = [BUNDLE, TOOL_STEP, OP_TOKEN];
        let want = doc(&steps, &fail("platform", &said));
        assert_eq!(run.document(), want, "{case}");
    }
}

#[test]
fn a_check_that_dies_with_only_an_error_on_stderr_is_the_failure_op_check_in_one_line() {
    let world = World::new();
    world.flag("error-check", "");

    let run = world.apply(TOKEN);

    let failed = r#"{"step":"op-check","message":"secrets check failed (exit 1)\ndrydock-server: cannot read op.env"}"#;
    let line = format!("{}\n", doc(&ALL_STEPS[..5], failed));
    assert_eq!((run.result, run.out), (Ok(0), line));
    assert_eq!(world.plan(), doc(&[OP_CHECK], NOT_FAILED));
}

#[test]
fn a_profile_without_op_after_the_switch_is_refused() {
    let world = World::new();
    world.flag("no-op", "");

    let run = world.apply(TOKEN);

    let failed = fail("platform", "the profile has no op");
    assert_eq!(run.document(), doc(&[BUNDLE, TOOL_STEP, OP_TOKEN], &failed));
    assert!(!world.paths().applied_commit().exists());
    assert!(world.calls("systemctl").is_empty());
}

#[test]
fn an_apply_writes_the_token_and_the_marker_through_runuser() {
    let world = World::applied();
    let paths = world.paths();
    let calls = world.calls("runuser");

    for file in [paths.op_env(), paths.applied_commit()] {
        let file = file.to_str().unwrap();
        let written = calls
            .iter()
            .any(|call| call.contains(file) && call.contains("mktemp"));
        assert!(written, "no runuser call writes {file}: {calls:?}");
    }
}

#[test]
fn a_link_planted_at_the_marker_is_replaced_and_what_it_points_at_is_not_written() {
    let world = World::new();
    let victim = world.root().join("victim");
    fs::write(&victim, "keep\n").unwrap();
    let marker = world.paths().applied_commit();
    fs::create_dir_all(marker.parent().unwrap()).unwrap();
    symlink(&victim, &marker).unwrap();

    let run = world.apply(TOKEN);

    run.ok();
    assert_eq!(read(&victim), "keep\n");
    assert_eq!(read(&marker), format!("{SHA}\n"));
    assert!(!fs::symlink_metadata(&marker).unwrap().is_symlink());
}

#[test]
fn an_apply_with_no_token_supplied_while_it_is_due_reports_no_step_and_writes_nothing() {
    let world = World::new();
    let before = world.snapshot();

    let run = world.apply("");

    let failed = fail("op-token", "the op token is needed and not supplied");
    assert_eq!(run.document(), doc(&[], &failed));
    assert_eq!(world.snapshot(), before);
}

#[test]
fn the_op_token_and_its_check_are_due_only_when_the_request_or_the_state_names_a_vault() {
    struct Row {
        case: &'static str,
        request_vault: Option<&'static str>,
        state_vault: Option<&'static str>,
        placed: bool,
        proved: bool,
        token: bool,
        plan: &'static [&'static str],
        apply: &'static [&'static str],
        failed: String,
    }
    const BOTH: &[&str] = &[OP_TOKEN, OP_CHECK];
    let not_supplied = fail("op-token", "the op token is needed and not supplied");
    let row = |case, request_vault, state_vault, placed, proved, token, plan, apply| Row {
        case,
        request_vault,
        state_vault,
        placed,
        proved,
        token,
        plan,
        apply,
        failed: NOT_FAILED.to_owned(),
    };
    let mut rows = vec![
        row(
            "no vault, nothing placed",
            None,
            None,
            false,
            false,
            false,
            &[],
            &[],
        ),
        row(
            "no vault, a token file",
            None,
            None,
            true,
            false,
            false,
            &[],
            &[],
        ),
        row(
            "a vault and a token",
            Some("ops"),
            None,
            false,
            false,
            true,
            BOTH,
            BOTH,
        ),
        row(
            "only the state names it",
            None,
            Some("ops"),
            false,
            false,
            true,
            BOTH,
            BOTH,
        ),
        row(
            "a vault, placed, not proved",
            Some("ops"),
            None,
            true,
            false,
            false,
            &[OP_CHECK],
            &[OP_CHECK],
        ),
        row(
            "a vault, placed and proved",
            Some("ops"),
            None,
            true,
            true,
            false,
            &[],
            &[],
        ),
    ];
    let mut refused = row(
        "a vault and no token",
        Some("ops"),
        None,
        false,
        false,
        false,
        BOTH,
        &[],
    );
    refused.failed = not_supplied;
    rows.push(refused);
    for row in rows {
        let world = World::applied();
        let paths = world.paths();
        for (file, kept) in [
            (paths.op_env(), row.placed),
            (paths.op_checked(), row.proved),
        ] {
            if !kept {
                fs::remove_file(file).unwrap();
            }
        }
        if let Some(vault) = row.state_vault {
            let state = serde_json::json!({
                "version": 1, "vault": vault, "drydock_commit": SHA,
                "cloudflare_hash": null, "tunnel_applied": null, "apps": {},
            });
            fs::create_dir_all(paths.state_file().parent().unwrap()).unwrap();
            fs::write(paths.state_file(), state.to_string()).unwrap();
        }
        let request = request_naming(row.request_vault, row.token.then_some(TOKEN));
        let checks = |world: &World| {
            let own = world.calls("drydock-server");
            own.iter()
                .filter(|call| call.contains("secrets check"))
                .count()
        };
        let before = checks(&world);

        let plan = world.command("plan", &request);
        let apply = world.command("apply", &request);

        let case = row.case;
        assert_eq!(plan.document(), doc(row.plan, NOT_FAILED), "{case}");
        assert_eq!(apply.document(), doc(row.apply, &row.failed), "{case}");
        let ran = checks(&world) - before;
        assert_eq!(ran, usize::from(row.apply.contains(&OP_CHECK)), "{case}");
    }
}

#[test]
fn a_check_that_fails_with_output_is_the_failure_op_check_and_leaves_only_it_due() {
    let refused = "1Password did not answer: it refused the token, the network is down or op failed; if it refused the token, replace it: run sudo rm /home/drydock/.config/drydock/op.env on the server, then apply again";
    let rows = [
        ("1Password refuses", "fail-check", refused),
        (
            "1Password throttles",
            "throttle-check",
            "1Password is limiting requests; try again later",
        ),
    ];

    for (case, flag, said) in rows {
        let world = World::new();
        world.flag(flag, "");

        let run = world.apply(TOKEN);

        let want = doc(&ALL_STEPS[..5], &fail("op-check", said));
        assert_eq!(run.document(), want, "{case}");
        assert_eq!(world.plan(), doc(&[OP_CHECK], NOT_FAILED), "{case}");
    }
}

#[test]
fn a_new_commit_replaces_the_bundle_switches_the_profile_and_reloads_the_units_after_the_swap() {
    let world = World::new();
    let stale = world.stage().join("tree/stale");
    fs::write(&stale, "").unwrap();
    world.apply(TOKEN).ok();
    fs::remove_file(&stale).unwrap();
    world.set_commit(OTHER_SHA);
    let paths = world.paths();

    let run = world.apply("");

    assert_eq!(run.document(), doc(&[BUNDLE, PROFILE, UNITS], NOT_FAILED));
    assert_eq!(lines(&world.log("reload-sees")), [SHA, OTHER_SHA]);
    assert_eq!(
        read(paths.bundle_dir().join("COMMIT")),
        format!("{OTHER_SHA}\n")
    );
    assert!(!paths.bundle_dir().join("stale").exists());
    assert_eq!(read(paths.applied_commit()), format!("{OTHER_SHA}\n"));
}

#[test]
fn the_bundle_has_no_special_bits_and_no_write_for_group_or_other_but_is_readable() {
    let world = World::new();
    let tree = world.stage().join("tree");
    let rows: [(&str, bool, u32, u32); 6] = [
        ("setuid", false, 0o4755, 0o755),
        ("group write", false, 0o664, 0o644),
        ("world write", false, 0o666, 0o644),
        ("owner only", false, 0o600, 0o644),
        ("owner only executable", false, 0o700, 0o755),
        ("sticky and world writable folder", true, 0o1777, 0o755),
    ];
    // Nix's build sandbox refuses to make a setuid file; that row then runs only outside it.
    let mut made = Vec::new();
    for (name, dir, from, want) in rows {
        let path = tree.join(name.replace(' ', "-"));
        if dir {
            fs::create_dir(&path).unwrap();
        } else {
            fs::write(&path, "").unwrap();
        }
        match fs::set_permissions(&path, Permissions::from_mode(from)) {
            Ok(()) => made.push((name, want)),
            Err(_) if from & 0o4000 != 0 => {}
            Err(error) => panic!("{name}: {error}"),
        }
    }

    world.apply(TOKEN).ok();

    for (name, want) in made {
        let installed = world.paths().bundle_dir().join(name.replace(' ', "-"));
        assert_eq!(mode(installed), want, "{name}");
    }
}

#[test]
fn a_link_named_commit_in_the_tree_is_not_followed_by_the_write_of_the_commit() {
    let world = World::new();
    let victim = world.root().join("victim");
    fs::write(&victim, "keep\n").unwrap();
    symlink(&victim, world.stage().join("tree/COMMIT")).unwrap();

    world.apply(TOKEN).ok();

    assert_eq!(read(&victim), "keep\n");
    let commit = world.paths().bundle_dir().join("COMMIT");
    assert!(fs::symlink_metadata(&commit).unwrap().is_file());
    assert_eq!(read(commit), format!("{SHA}\n"));
}

#[test]
fn a_tree_that_is_a_link_or_lacks_a_file_of_a_drydock_tree_is_refused_and_nothing_is_written() {
    let rows: [(&str, Change); 3] = [
        ("a link", |world| {
            let tree = world.stage().join("tree");
            fs::rename(&tree, world.stage().join("real")).unwrap();
            symlink(world.stage().join("real"), tree).unwrap();
        }),
        ("no setup script", |world| {
            fs::remove_file(world.stage().join("tree/setup.sh")).unwrap();
        }),
        ("no unit", |world| {
            let unit = world.stage().join("tree/units/drydock-secrets.service");
            fs::remove_file(unit).unwrap();
        }),
    ];

    for (case, spoil) in rows {
        let world = World::new();
        spoil(&world);
        let before = world.snapshot();

        let run = world.apply(TOKEN);

        let (step, message) = run.failed();
        assert_eq!(step, "platform", "{case}");
        assert!(
            message.contains("is not a drydock tree"),
            "{case}: {message}"
        );
        assert!(run.document().contains(r#""steps":[]"#), "{case}");
        assert_eq!(world.snapshot(), before, "{case}");
    }
}

#[test]
fn a_tool_that_is_not_in_the_store_is_refused_and_nothing_is_written() {
    let world = World::new();
    let before = world.snapshot();
    let stage = world.stage();
    let args = ["apply", "--stage", stage.to_str().unwrap()];

    let run = world.run_from(
        &world.root().join("usr/bin/drydock-server"),
        &args,
        &request(Some(TOKEN)),
    );

    let (step, message) = run.failed();
    assert_eq!(step, "platform");
    assert!(message.contains("is not in the Nix store"), "{message}");
    assert_eq!(world.snapshot(), before);
}

#[test]
fn a_runuser_that_fails_is_a_platform_failure_and_not_a_plan() {
    let world = World::new();
    world.flag("runuser-fails", "");

    let run = world.command("plan", &request(None));

    let failed = fail("platform", "cannot run a check as drydock");
    assert_eq!(run.document(), doc(&[], &failed));
}

#[test]
fn a_stage_without_a_commit_is_a_platform_failure_of_the_plan_and_no_phase_runs() {
    let world = World::new();
    fs::remove_file(world.stage().join("COMMIT")).unwrap();
    let phase = Phase {
        name: "later",
        plan: writes_a_file,
        apply: writes_a_file,
    };

    let run = world.command_with(&[phase], "plan", &request(None));

    let failed = fail("platform", "the stage has no COMMIT");
    assert_eq!(run.document(), doc(&[], &failed));
    assert!(!world.root().join("phase-ran").exists());
}

#[test]
fn a_plan_lists_only_what_is_due_in_the_order_of_the_apply() {
    let rows: [(&str, Change, &[&str]); 12] = [
        (
            "a new commit is staged",
            |w| w.set_commit(OTHER_SHA),
            &[BUNDLE, PROFILE, UNITS],
        ),
        (
            "the bundle is of another commit",
            |w| {
                fs::write(w.paths().bundle_dir().join("COMMIT"), OTHER_SHA).unwrap();
            },
            &[BUNDLE, UNITS],
        ),
        (
            "the tool link points elsewhere",
            |w| {
                fs::remove_file(w.paths().tool_link()).unwrap();
                symlink("/elsewhere", w.paths().tool_link()).unwrap();
            },
            &[TOOL_STEP],
        ),
        (
            "the tool link is gone",
            |w| fs::remove_file(w.paths().tool_link()).unwrap(),
            &[TOOL_STEP],
        ),
        (
            "the garbage collector root is gone",
            |w| fs::remove_file(w.paths().gcroot_link()).unwrap(),
            &[TOOL_STEP],
        ),
        (
            "the garbage collector root points elsewhere",
            |w| {
                fs::remove_file(w.paths().gcroot_link()).unwrap();
                symlink("/elsewhere", w.paths().gcroot_link()).unwrap();
            },
            &[TOOL_STEP],
        ),
        (
            "the token file is gone",
            |w| {
                fs::remove_file(w.paths().op_env()).unwrap();
            },
            &[OP_TOKEN, OP_CHECK],
        ),
        (
            "the profile marker holds another commit",
            |w| {
                fs::write(w.paths().applied_commit(), OTHER_SHA).unwrap();
            },
            &[PROFILE],
        ),
        (
            "op is not executable in the profile",
            |w| {
                let op = w.home().join(".nix-profile/bin/op");
                fs::set_permissions(op, Permissions::from_mode(0o644)).unwrap();
            },
            &[PROFILE],
        ),
        (
            "the unit is not linked",
            |w| fs::remove_file(w.unit_link()).unwrap(),
            &[UNITS],
        ),
        (
            "the unit is linked but not enabled",
            |w| fs::remove_file(w.wants_link()).unwrap(),
            &[UNITS],
        ),
        (
            "the proof marker is gone",
            |w| {
                fs::remove_file(w.paths().op_checked()).unwrap();
            },
            &[OP_CHECK],
        ),
    ];

    for (case, change, due) in rows {
        let world = World::applied();
        change(&world);

        assert_eq!(world.plan(), doc(due, NOT_FAILED), "{case}");
    }
}

fn writes_a_file(ctx: &Ctx, _: &mut Report) -> Result<()> {
    fs::write(ctx.paths.root().join("phase-ran"), "")
        .map_err(|_| Error::failure("cannot write the file"))
}

fn plans_nothing(_: &Ctx, _: &mut Report) -> Result<()> {
    Ok(())
}

fn refuses(_: &Ctx, _: &mut Report) -> Result<()> {
    Err(Error::failure("no way"))
}

// A state with the live apps alpha and zulu, whose secrets are not fetched yet.
fn with_apps_without_secrets(world: &World) {
    let state = include_str!("../../drydock-core/tests/fixtures/state.json");
    let file = world.paths().state_file();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(file, state).unwrap();
}

#[test]
fn an_apply_starts_the_secrets_unit_as_drydock_after_every_phase_when_an_app_has_no_secrets() {
    let world = World::new();
    with_apps_without_secrets(&world);
    let phase = Phase {
        name: "writes",
        plan: plans_nothing,
        apply: writes_a_file,
    };

    let run = world.command_with(&[phase], "apply", &request(Some(TOKEN)));

    assert_eq!(run.document(), doc(&ALL_STEPS, NOT_FAILED));
    let home = world.home().display().to_string();
    let uid = String::from_utf8(Command::new("id").arg("-u").output().unwrap().stdout).unwrap();
    let start = format!(
        "systemctl --user start drydock-secrets.service HOME={home} XDG_RUNTIME_DIR=/run/user/{}",
        uid.trim()
    );
    assert_eq!(world.steps().last(), Some(&start));
    assert_eq!(world.log("start-after-phase"), "yes\n");
}

#[test]
fn an_apply_starts_nothing_when_every_app_has_its_secrets() {
    let world = World::new();
    with_apps_without_secrets(&world);
    for app in ["alpha", "zulu"] {
        let folder = world.paths().secrets_dir().join(format!("app-{app}"));
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("secrets.env"), "").unwrap();
    }

    world.apply(TOKEN).ok();

    assert!(world.log("start-after-phase").is_empty());
}

#[test]
fn an_apply_starts_nothing_when_there_is_no_vault_or_no_app_has_a_secrets_item() {
    type Edit = fn(&mut serde_json::Value);
    let rows: [(&str, Edit); 2] = [
        ("no app has an item", |state| {
            for app in state["apps"].as_object_mut().unwrap().values_mut() {
                app["secrets_item"] = serde_json::Value::Null;
            }
        }),
        ("no vault", |state| state["vault"] = serde_json::Value::Null),
    ];
    for (case, edit) in rows {
        let world = World::new();
        with_apps_without_secrets(&world);
        let file = world.paths().state_file();
        let mut state = serde_json::from_str(&read(&file)).unwrap();
        edit(&mut state);
        fs::write(&file, state.to_string()).unwrap();

        world.apply(TOKEN).ok();

        assert!(world.log("start-after-phase").is_empty(), "{case}");
    }
}

#[test]
fn an_apply_of_a_server_with_an_app_and_no_vault_asks_for_no_token_at_any_step() {
    let world = World::new();
    with_apps_without_secrets(&world);
    let file = world.paths().state_file();
    let mut state: serde_json::Value = serde_json::from_str(&read(&file)).unwrap();
    state["vault"] = serde_json::Value::Null;
    for app in state["apps"].as_object_mut().unwrap().values_mut() {
        app["secrets_item"] = serde_json::Value::Null;
    }
    fs::write(&file, state.to_string()).unwrap();
    let mut text: serde_json::Value = serde_json::from_str(&request_naming(None, None)).unwrap();
    text["apps"]["alpha"] = serde_json::json!({
        "login_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee app-alpha",
        "port": 18080,
        "private": null,
        "secrets_item": null,
    });

    let run = world.command("apply", &text.to_string());

    let steps = [BUNDLE, TOOL_STEP, PROFILE, UNITS];
    assert_eq!(run.document(), doc(&steps, NOT_FAILED));
    assert!(world.calls("drydock-server").is_empty());
    assert!(world.log("start-after-phase").is_empty());
}

#[test]
fn a_request_written_over_several_lines_is_read_to_its_end() {
    let world = World::new();
    let pretty = serde_json::to_string_pretty(
        &serde_json::from_str::<serde_json::Value>(&request(None)).unwrap(),
    )
    .unwrap();

    let run = world.command("plan", &pretty);

    assert_eq!(run.document(), world.plan());
}

#[test]
fn a_request_of_exactly_the_size_limit_is_planned() {
    let world = World::new();
    let valid = request(None);
    let padded = format!("{valid}{}", " ".repeat(1_048_576 - valid.len()));

    let run = world.command("plan", &padded);

    assert_eq!(run.result, Ok(0));
    assert_eq!(run.document(), world.plan());
}

#[test]
fn names_with_a_dash_after_the_first_character_are_accepted() {
    let world = World::new();
    let mut text: serde_json::Value = serde_json::from_str(&request(None)).unwrap();
    text["vault"] = "srv-orchard".into();
    text["apps"]["tally"] = serde_json::json!({
        "login_key": "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee app-tally",
        "port": 18080,
        "private": null,
        "secrets_item": "app-tally",
    });

    world.command("plan", &text.to_string()).ok();
}

#[test]
fn a_secrets_unit_that_fails_is_a_failure_of_the_step_secrets_and_keeps_the_steps() {
    let waiting = fail(
        "secrets",
        "waiting for 1Password, it tries again every 10 minutes",
    );
    let fetch = fail(
        "secrets",
        "could not fetch the secrets of an app; see the unit's log as drydock on the server",
    );
    let start = fail("secrets", "systemctl start drydock-secrets.service failed");
    let rows = [
        ("75", waiting),
        ("74", fetch),
        ("1", start.clone()),
        ("203", start),
    ];
    for (status, failed) in rows {
        let world = World::new();
        with_apps_without_secrets(&world);
        world.flag("start-fails", "");
        world.flag("main-status", format!("{status}\n"));

        let run = world.apply(TOKEN);

        assert_eq!(run.document(), doc(&ALL_STEPS, &failed), "status {status}");
    }
}

#[test]
fn a_failing_phase_names_itself_and_stops_the_run() {
    let rows = [
        (
            "plan",
            "plan",
            "tunnel",
            refuses as fn(&Ctx, &mut Report) -> Result<()>,
            writes_a_file as fn(&Ctx, &mut Report) -> Result<()>,
        ),
        ("apply", "apply", "users", plans_nothing, refuses),
    ];
    for (case, command, name, plan, apply) in rows {
        let world = World::new();
        with_apps_without_secrets(&world);
        let failing = Phase { name, plan, apply };
        let later = Phase {
            name: "later",
            plan: plans_nothing,
            apply: writes_a_file,
        };

        let run = world.command_with(&[failing, later], command, &request(Some(TOKEN)));

        let want = doc(&ALL_STEPS, &fail(name, "no way"));
        assert_eq!(run.document(), want, "{case}");
        assert!(!world.root().join("phase-ran").exists(), "{case}");
        assert!(world.log("start-after-phase").is_empty(), "{case}");
    }
}

#[test]
fn a_platform_check_that_fails_ends_the_apply_before_any_phase() {
    let world = World::new();
    with_apps_without_secrets(&world);
    world.flag("throttle-check", "");
    let phase = Phase {
        name: "later",
        plan: plans_nothing,
        apply: writes_a_file,
    };

    let run = world.command_with(&[phase], "apply", &request(Some(TOKEN)));

    assert_eq!(run.failed().0, "op-check");
    assert!(!world.root().join("phase-ran").exists());
    assert!(world.log("start-after-phase").is_empty());
}
