//! `server new`, `server destroy` and `server update` as the plain command drives the engine: what
//! it accepts, what it prints and what it asks, and the words `drydock toolchain` accepts. Stand-ins for
//! `tofu`, `ssh` and `curl`; the store is in memory.

mod common;
mod engine_rig;
mod support;

use std::io::Cursor;

use common::runner_of;
use drydock::commands::server::{self, Request};
use drydock::commands::toolchain::{self, Toolchain};
use drydock::engine::event::Event;
use drydock::engine::plan::{Account, Plan, Step, StorageChoice, Verb};
use drydock::engine::{Action, AddressGiven, Mac};
use drydock_core::error::Error;
use drydock_core::types::{Package, Profile, ServerName, VolumeKind, VolumeName};
use engine_rig::destroy::destroy_orchard;
use engine_rig::outputs::CREATING;
use engine_rig::volume::holding_data;
use engine_rig::{World, orchard, orchard_in, orchard_name, story};

const NEW: &str = "usage: drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]";
const UPDATE: &str = "usage: drydock server update <name> [--dry-run] [--yes] [--json]";
const RESTART: &str = "usage: drydock server restart <name> [--dry-run] [--yes] [--json]";
const DESTROY: &str = "usage: drydock server destroy <name> [--purge] [--dry-run] [--yes] [--json]";
const EVERY: &str = "usage: drydock server new <name> [--region <region>] [--size <size>] [--storage <GB|volume> [--standard]] [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]\n       drydock server update <name> [--dry-run] [--yes] [--json]\n       drydock server restart <name> [--dry-run] [--yes] [--json]\n       drydock server destroy <name> [--purge] [--dry-run] [--yes] [--json]";

const PLAN: &str = "New server orchard (sgp, vc2-1c-2gb)\n\
    1. Vultr create server: orchard (add 2, change 0, destroy 0)\n\
    2. Tailscale wait orchard joins tailnet\n\
    3. orchard check admin login\n\
    4. orchard install drydock-server\n\
    5. orchard install toolchain: base, private · versions from 17 Dec\n\
    6. 1Password record server: orchard\n\
    Undo: drydock server destroy orchard\n";

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn update_orchard() -> Action {
    Action::Update {
        name: orchard_name(),
    }
}

fn restart_orchard() -> Action {
    Action::Restart {
        name: orchard_name(),
    }
}

// What `server new`, `server destroy` or `server update` printed and returned for `line`, answered `input` on a
// terminal (none: no terminal).
fn run(world: &World, line: &str, input: Option<&str>) -> (String, Result<(), Error>) {
    drive(world, &server::parse(&words(line)).unwrap(), input)
}

fn drive(world: &World, request: &Request, input: Option<&str>) -> (String, Result<(), Error>) {
    let mut out = Vec::new();
    let done = server::drive(
        request,
        &runner_of(&[]),
        &world.engine(),
        input.is_some(),
        &mut Cursor::new(input.unwrap_or("")),
        &mut out,
    );
    (String::from_utf8(out).unwrap(), done)
}

fn server_request(toolchain: Toolchain) -> Request {
    match toolchain {
        Toolchain::Server(request) => request,
        Toolchain::Mac(_) => panic!("a server's toolchain was asked"),
    }
}

#[test]
fn a_plan_names_each_distinct_undo_sentence_once_in_the_order_its_rows_give_them() {
    let step = |undo: Option<&str>| Step {
        account: Account::OnePassword,
        verb: Verb::Create,
        target: "a key".to_owned(),
        undo: undo.map(str::to_owned),
        server: None,
        footnote: None,
    };
    let plan = Plan {
        title: "Plan".to_owned(),
        steps: vec![
            step(Some("first")),
            step(None),
            step(Some("second")),
            step(Some("first")),
        ],
    };
    let name = ServerName::try_from("orchard".to_owned()).unwrap();

    assert_eq!(
        server::plan_lines(&plan, &name),
        "Plan\n\
         1. 1Password create a key\n\
         2. 1Password create a key\n\
         3. 1Password create a key\n\
         4. 1Password create a key\n\
         Undo: first; second"
    );
}

#[test]
fn a_mistake_in_the_command_line_is_a_usage_error() {
    let rows = [
        ("", EVERY),
        ("destroy", DESTROY),
        ("destroy orchard --region sgp", DESTROY),
        ("new", NEW),
        ("new orchard extra", NEW),
        ("new orchard --purge", NEW),
        ("new orchard --standard", NEW),
        ("destroy orchard --storage 40", DESTROY),
        ("destroy orchard --standard", DESTROY),
        (
            "new orchard --storage pgdata --standard",
            "--standard is the kind of a new volume: give --storage its size in GB",
        ),
        (
            "new orchard --storage PG",
            "volume name \"PG\" must match [a-z][a-z0-9-]{0,31}",
        ),
        (
            "new Orchard",
            "server name \"Orchard\" must match [a-z][a-z0-9-]{0,30}",
        ),
        (
            "new orchard --region SGP",
            "vendor word \"SGP\" must be lowercase letters, digits and dashes",
        ),
        ("new orchard --base main", "unknown option --base"),
        ("destroy orchard --profile desk", DESTROY),
        ("new orchard --region --profile desk", NEW),
        ("update", UPDATE),
        ("update orchard --purge", UPDATE),
        ("update orchard --size vc2-2c-4gb", UPDATE),
        ("update orchard --standard", UPDATE),
        ("update orchard --package jq", UPDATE),
        ("restart", RESTART),
        ("restart orchard --purge", RESTART),
        ("restart orchard --size vc2-2c-4gb", RESTART),
    ];
    for (line, message) in rows {
        assert_eq!(
            server::parse(&words(line)),
            Err(Error::usage(message)),
            "{line}"
        );
    }
}

#[test]
fn the_words_of_a_server_command_make_the_request() {
    let new_with = |storage| Action::New {
        name: orchard_name(),
        region: None,
        size: None,
        storage: Some(storage),
        profiles: None,
        packages: None,
    };
    let rows = [
        (
            "new orchard --region ewr --size vc2-2c-4gb --dry-run --yes --json",
            orchard_in(Some("ewr"), Some("vc2-2c-4gb")),
            (true, true, true),
        ),
        (
            "new orchard --storage 40",
            new_with(StorageChoice::New {
                size_gb: 40,
                kind: VolumeKind::Performance,
            }),
            (false, false, false),
        ),
        (
            "new orchard --storage 40 --standard",
            new_with(StorageChoice::New {
                size_gb: 40,
                kind: VolumeKind::Standard,
            }),
            (false, false, false),
        ),
        (
            "new orchard --storage pgdata",
            new_with(StorageChoice::Existing(
                VolumeName::try_from("pgdata".to_owned()).unwrap(),
            )),
            (false, false, false),
        ),
        (
            "new orchard --profile desk --package jq --profile identity --yes",
            Action::New {
                name: orchard_name(),
                region: None,
                size: None,
                storage: None,
                profiles: Some(vec![Profile::Desk, Profile::Identity]),
                packages: Some(vec![Package::try_from("jq".to_owned()).unwrap()]),
            },
            (false, true, false),
        ),
        ("destroy orchard", destroy_orchard(), (false, false, false)),
        (
            "destroy orchard --purge --yes",
            Action::Destroy {
                name: orchard_name(),
                purge: true,
            },
            (false, true, false),
        ),
        (
            "update orchard --dry-run --yes --json",
            update_orchard(),
            (true, true, true),
        ),
        ("update orchard", update_orchard(), (false, false, false)),
        ("restart orchard", restart_orchard(), (false, false, false)),
    ];
    for (line, action, (dry_run, yes, json)) in rows {
        let wanted = Request {
            action,
            dry_run,
            yes,
            json,
        };
        assert_eq!(server::parse(&words(line)), Ok(wanted), "{line}");
    }
}

#[test]
fn the_words_of_a_toolchain_make_the_request_or_a_usage_error() {
    let usage = "usage: drydock toolchain (<server> | --local) [--profile <profile>]... [--package <name>]... [--dry-run] [--yes] [--json]";
    let server_of = |profiles, packages, (dry_run, yes, json)| {
        Toolchain::Server(Request {
            action: Action::Toolchain {
                server: orchard_name(),
                profiles,
                packages,
            },
            dry_run,
            yes,
            json,
        })
    };
    let mac_of = |profiles, (dry_run, yes, json)| {
        Toolchain::Mac(Request {
            action: Mac {
                profiles,
                packages: None,
                address: AddressGiven::Keep,
                user: "test1".to_owned(),
                home: "/home/test1".to_owned(),
                file: "/home/test1/.config/drydock/toolchain.json".into(),
            },
            dry_run,
            yes,
            json,
        })
    };
    let rows = [
        (
            "orchard --dry-run",
            Ok(server_of(None, None, (true, false, false))),
        ),
        (
            "orchard --package jq --yes --json",
            Ok(server_of(
                None,
                Some(vec![Package::try_from("jq".to_owned()).unwrap()]),
                (false, true, true),
            )),
        ),
        (
            "orchard --profile desk",
            Ok(server_of(
                Some(vec![Profile::Desk]),
                None,
                (false, false, false),
            )),
        ),
        (
            "--local --profile private --dry-run",
            Ok(mac_of(Some(vec![Profile::Private]), (true, false, false))),
        ),
        ("--local --yes", Ok(mac_of(None, (false, true, false)))),
        ("", Err(usage)),
        ("--local orchard", Err(usage)),
        ("orchard extra", Err(usage)),
        ("orchard -- --profile desk", Err(usage)),
        ("orchard --region sgp", Err("unknown option --region")),
        ("orchard --profile", Err("--profile needs a value")),
        (
            "orchard --profile web",
            Err(
                "profile \"web\" must be one of base, identity, development, desk, private, runtime, agents",
            ),
        ),
    ];
    let env = |name: &str| match name {
        "USER" => Some("test1".into()),
        "HOME" => Some("/home/test1".into()),
        _ => None,
    };
    for (line, wanted) in rows {
        let wanted = wanted.map_err(Error::usage);
        assert_eq!(toolchain::parse(&words(line), env), wanted, "{line}");
    }
}

#[test]
fn the_mac_is_refused_when_the_environment_does_not_say_whose_it_is() {
    let refused = "drydock cannot tell whose Mac this is: set USER, and HOME to an absolute path";
    for (user, home) in [
        (None, Some("/home/test1")),
        (Some("test1"), Some("home/test1")),
        (Some(""), Some("/home/test1")),
        (Some("test1"), None),
    ] {
        let env = |name: &str| match name {
            "USER" => user.map(Into::into),
            "HOME" => home.map(Into::into),
            _ => None,
        };

        let parsed = toolchain::parse(&words("--local"), env);

        assert_eq!(parsed, Err(Error::failure(refused)), "{user:?} {home:?}");
    }
}

#[test]
fn the_mac_keeps_its_lists_under_an_absolute_xdg_config_home_else_under_dot_config_of_home() {
    for (xdg, file) in [
        (Some("/x/cfg"), "/x/cfg/drydock/toolchain.json"),
        (None, "/home/test1/.config/drydock/toolchain.json"),
        (Some(""), "/home/test1/.config/drydock/toolchain.json"),
        (Some("rel"), "/home/test1/.config/drydock/toolchain.json"),
    ] {
        let env = |name: &str| match name {
            "USER" => Some("test1".into()),
            "HOME" => Some("/home/test1".into()),
            "XDG_CONFIG_HOME" => xdg.map(Into::into),
            _ => None,
        };

        let Ok(Toolchain::Mac(request)) = toolchain::parse(&words("--local"), env) else {
            panic!("a Mac's toolchain was asked: {xdg:?}");
        };

        assert_eq!(request.action.file, std::path::Path::new(file), "{xdg:?}");
    }
}

#[test]
fn an_absolute_xdg_config_home_that_is_not_utf8_is_still_where_the_lists_are_kept() {
    use std::os::unix::ffi::OsStringExt;
    let dir = std::ffi::OsString::from_vec(b"/x/cfg\xff".to_vec());
    let env = |name: &str| match name {
        "USER" => Some("test1".into()),
        "HOME" => Some("/home/test1".into()),
        "XDG_CONFIG_HOME" => Some(dir.clone()),
        _ => None,
    };

    let Ok(Toolchain::Mac(request)) = toolchain::parse(&words("--local"), env) else {
        panic!("a Mac's toolchain was asked");
    };

    let wanted = std::path::Path::new(&dir).join("drydock/toolchain.json");
    assert_eq!(request.action.file, wanted);
}

#[test]
fn a_dry_run_prints_the_plan_as_lines_or_as_one_json_line_and_changes_nothing() {
    let world = World::in_memory();

    let (text, _) = run(&world, "new orchard --dry-run --yes", None);
    let (json, _) = run(&world, "new orchard --dry-run --json", None);

    let plan = world.engine().plan(&orchard()).unwrap();
    assert_eq!(text, PLAN);
    assert_eq!(json, format!("{}\n", serde_json::to_string(&plan).unwrap()));
    assert_eq!(world.applies(), 0);
    assert!(world.row().is_none());
    let rows: serde_json::Value = serde_json::from_str(&json).unwrap();
    let switch = (rows["steps"].as_array().unwrap().iter())
        .find(|row| row["target"].as_str().unwrap().starts_with("toolchain"))
        .unwrap();
    assert_eq!(switch["account"], "server");
}

#[test]
fn an_update_with_nothing_to_change_says_so_in_a_plain_run_asks_nothing_and_succeeds() {
    let world = World::in_memory();
    world.go(&|| false);
    let applies = world.applies();

    // On a terminal with no input: a question would be answered no, and its text printed.
    let (text, done) = run(&world, "update orchard", Some(""));
    let (json, json_done) = run(&world, "update orchard --json", Some(""));

    assert_eq!(done, Ok(()));
    assert_eq!(json_done, Ok(()));
    assert_eq!(
        text,
        "Update server orchard (sgp, vc2-1c-2gb)\n\
         1. orchard check packages: up to date\n\
         2. orchard check tailscale: 1.900.2 (unchanged)\n\
         3. orchard check toolchain: base, private · versions from 17 Dec (unchanged)\n\
         nothing to change\n"
    );
    let plan: Plan = serde_json::from_str(&json).expect("the plan alone");
    assert!(plan.changes_nothing());
    assert_eq!(world.applies(), applies);
}

#[test]
fn a_restart_asks_its_own_question_and_a_no_leaves_the_server_running() {
    let world = World::in_memory();
    world.go(&|| false);
    world.set("after-reboot", "new\n");

    let (no, _) = run(&world, "restart orchard", Some("n\n"));
    let after_no = world.recorded("system-calls");
    let (yes, done) = run(&world, "restart orchard", Some("y\n"));

    assert_eq!(
        no,
        "Restart server orchard\n\
         1. orchard restart the machine: its apps go down for a moment\n\
         2. orchard wait answers after its start\n\
         Restart orchard now? Its apps go down for a moment. [y/N] Nothing was done.\n"
    );
    assert_eq!(after_no, "");
    assert_eq!(done, Ok(()));
    assert!(yes.ends_with("2/2 done\nfinished: done\n"), "{yes}");
    assert_eq!(world.recorded("system-calls"), "reboot\n");
}

#[test]
fn a_toolchain_dry_run_prints_its_plan_as_lines_or_json_and_switches_nothing() {
    let world = World::in_memory();
    world.go(&|| false);
    let switches = || {
        (world.recorded("install-calls").lines())
            .filter(|call| *call == "toolchain")
            .count()
    };
    let before = switches();
    let dry_run = |line| {
        drive(
            &world,
            &server_request(toolchain::parse(&words(line), |_| None).unwrap()),
            None,
        )
    };

    let ((text, done), (json, _)) = (
        dry_run("orchard --dry-run"),
        dry_run("orchard --dry-run --json"),
    );

    assert_eq!(done, Ok(()));
    assert_eq!(
        text,
        "Toolchain of server orchard\n1. orchard check toolchain: base, private · versions from 17 Dec (unchanged)\n"
    );
    let rows: serde_json::Value = serde_json::from_str(&json).unwrap();
    assert_eq!(rows["steps"][0]["account"], "server");
    assert_eq!(switches(), before);
}

#[test]
fn a_yes_runs_the_plan_and_prints_each_step_and_how_to_log_in() {
    let world = World::in_memory();

    let (out, done) = run(&world, "new orchard --yes", None);

    assert_eq!(done, Ok(()));
    let steps = "prepare\n\
        1/6 Vultr create server: orchard (add 2, change 0, destroy 0)\n1/6 done\n\
        2/6 Tailscale wait orchard joins tailnet\n2/6 done\n\
        3/6 orchard check admin login\n3/6 done\n\
        4/6 orchard install drydock-server\n4/6 done\n\
        5/6 orchard install toolchain: base, private · versions from 17 Dec\n5/6 done\n\
        6/6 1Password record server: orchard\n6/6 done\n\
        note: to log in, run ssh admin@orchard\nfinished: done\n";
    assert_eq!(out, format!("{PLAN}{steps}"));
}

#[test]
fn a_json_run_prints_the_plan_and_then_each_event_as_a_line() {
    let (out, done) = run(&World::in_memory(), "new orchard --yes --json", None);

    assert_eq!(done, Ok(()));
    let mut lines = out.lines();
    let plan: Plan = serde_json::from_str(lines.next().unwrap()).unwrap();
    let events: Vec<Event> = lines.map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(plan.steps.len(), 6);
    assert_eq!(events[0], Event::Preparing);
    assert_eq!(
        story(&events),
        "start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, Done"
    );
}

// What `new orchard --yes` printed, the apply saying a line or nothing; one world at a time, as
// the stand-ins allow.
fn yes_run(says: bool, json: bool) -> String {
    let world = World::in_memory();
    if says {
        world.apply_prints(CREATING);
    }
    run(
        &world,
        &format!("new orchard --yes{}", if json { " --json" } else { "" }),
        None,
    )
    .0
}

#[test]
fn what_a_program_said_in_a_step_is_an_event_in_json_and_no_line_in_a_plain_run() {
    let output = r#"{"event":"output","step":0,"line":"vultr_instance.server: Creating..."}"#;

    assert_eq!(yes_run(true, false), yes_run(false, false));
    assert!(yes_run(true, true).contains(output));
}

#[test]
fn a_step_that_fails_is_reported_with_its_control_characters_replaced_and_the_run_is_an_error() {
    // What the vendor said, as the JSON text the apply's stand-in prints, and the line printed.
    let rows = [
        (
            "a plain reason",
            "the vendor said no",
            "1/6 failed: tofu apply failed: the vendor said no\n",
        ),
        (
            "a reason with an escape character",
            r"the vendor said \u001b[31mno",
            "1/6 failed: tofu apply failed: the vendor said ?[31mno\n",
        ),
    ];
    for (case, said, printed) in rows {
        let world = World::in_memory();
        world.set("apply-fails", said);

        let (out, done) = run(&world, "new orchard --yes", None);

        assert!(out.contains(printed), "{case}: {out}");
        assert!(out.ends_with("finished: failed\n"), "{case}: {out}");
        let again = "the run failed: run the same command again to finish it";
        assert_eq!(done, Err(Error::failure(again)), "{case}");
    }
}

#[test]
fn a_size_vultr_does_not_sell_is_refused_with_its_sentence_alone() {
    let world = World::in_memory();
    world.vultr_lists();

    let (out, done) = run(&world, "new orchard --size big --yes", None);

    let refused = "Vultr has no size \"big\" in region sgp";
    assert_eq!((out.as_str(), done), ("", Err(Error::failure(refused))));
    assert_eq!(world.applies(), 0);
}

#[test]
fn with_no_yes_and_no_question_to_ask_the_plan_is_shown_and_nothing_is_done() {
    // The words, the answer on a terminal (none: no terminal) and the lines the plan has. A
    // `--json` run is never asked, even on a terminal.
    for (line, terminal, lines) in [
        ("new orchard", None, 8),
        ("new orchard --json", Some("y\n"), 1),
    ] {
        let world = World::in_memory();

        let (out, done) = run(&world, line, terminal);

        let refusal =
            "nothing was done: there is no terminal to ask \"Do this?\"; run it with --yes";
        assert_eq!(done, Err(Error::failure(refusal)), "{line}");
        assert_eq!(out.lines().count(), lines, "{line}: {out}");
        assert_eq!(world.applies(), 0, "{line}");
    }
}

#[test]
fn on_a_terminal_a_new_is_asked_yes_or_no_and_a_destroy_for_the_servers_name() {
    // The words, the world the question is asked in, the question, the answer, and the last
    // line printed: the run's ending when it went on, else that nothing was done.
    type Made = fn(World) -> World;
    let rows: [(&str, Made, &str, &str, &str); 4] = [
        (
            "new orchard",
            |w| w,
            "Do this? [y/N] ",
            "n\n",
            "Nothing was done.",
        ),
        (
            "new orchard",
            |w| w,
            "Do this? [y/N] ",
            "y\n",
            "finished: done",
        ),
        (
            "destroy orchard",
            World::made_for_a_destroy,
            "Type orchard to remove it: ",
            "yes\n",
            "Nothing was done.",
        ),
        (
            "destroy orchard",
            World::made_for_a_destroy,
            "Type orchard to remove it: ",
            "orchard\n",
            "finished: done",
        ),
    ];
    for (line, made, question, answer, last) in rows {
        let world = made(World::in_memory());

        let (out, done) = run(&world, line, Some(answer));

        let (_, after) = out.split_once(question).expect(&out);
        assert_eq!(done, Ok(()), "{line} {answer:?}");
        assert_eq!(after.lines().last(), Some(last), "{line} {answer:?}");
    }
}

#[test]
fn a_purge_goes_on_only_when_the_volumes_name_is_typed_on_a_terminal_whatever_yes_says() {
    let rows = [
        (
            "--yes with no terminal",
            None,
            Err(Error::failure(
                "nothing was done: data is removed only when its name is typed on a terminal, and --yes does not stand in for it",
            )),
            true,
        ),
        ("another name typed", Some("dat\n"), Ok(()), true),
        ("its name typed", Some("data\n"), Ok(()), false),
    ];
    for (case, input, result, kept) in rows {
        let world = holding_data();

        let (out, done) = run(&world, "destroy orchard --purge --yes", input);

        assert_eq!(done, result, "{case}");
        assert_eq!(
            out.contains("Type data to delete the volume and all data on it: "),
            input.is_some(),
            "{case}"
        );
        assert_eq!(world.data_row().is_some(), kept, "{case}");
        assert_eq!(world.row().is_some(), kept, "{case}");
    }
}

#[test]
fn a_destroy_after_a_killed_new_lists_the_server_it_left_behind_as_its_first_row() {
    let world = World::in_memory().ready_to_destroy();
    world.leave_a_killed_new();

    let (out, done) = run(&world, "destroy orchard --dry-run", None);

    assert_eq!(done, Ok(()));
    assert_eq!(
        out.lines().nth(1),
        Some("1. 1Password record server: orchard (left by an earlier run)")
    );
}
