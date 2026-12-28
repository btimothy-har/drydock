//! `server update` on a server as a machine: drydock's own program and setup, Ubuntu's packages,
//! Tailscale and the toolchain in one plan and one run, the word that keeps the new Tailscale, and
//! a server that is out of reach on the way. The server is a stand-in `ssh` whose answers a test
//! scripts (`engine_rig/system.rs`).

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::time::Duration;

use app_rig::{Apps, app, held_app, notes, row, stop_from, story};
use drydock::engine::Action;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step, Verb};
use drydock::recipe;
use drydock_core::process::Secret;
use drydock_core::types::EnvironmentId;
use engine_rig::system::{PINNED, pins};
use engine_rig::{REPLACE_MACHINE, orchard_name, what_failed};
use serde_json::Value;

const OLD: &str = "1.900.1";

const CHANGES_THE_MACHINE: &str = concat!(
    r#"{"type":"planned_change","change":{"resource":{"addr":"vultr_instance.server"},"action":"update"}}"#,
    "\n",
    r#"{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}"#,
);

const SETUP_DIFFERS: &str = r#"{"version":1,"steps":[{"step":"security-updates","app":null,"did":"created"},{"step":"sshd","app":null,"did":"unchanged"}],"notes":[],"failed":null}"#;

const TWO_PACKAGES: &str = r#"{"version":1,"packages":[{"name":"libc6","from":"2.42-1","to":"2.42-2"},{"name":"linux-image-7.0.0-10-generic","from":null,"to":"7.0.0-10.10"}],"unfinished":false,"blocked_by":[],"stale":null}"#;

fn update() -> Action {
    Action::Update {
        name: orchard_name(),
    }
}

// `orchard` with its toolchain installed and all else up to date.
fn up_to_date() -> Apps {
    let apps = Apps::new();
    let toolchain = Action::Toolchain {
        server: orchard_name(),
        profiles: None,
        packages: None,
    };
    assert_eq!(apps.add(&toolchain).ending(), Ending::Done);
    apps
}

// The same with an older Tailscale, whose update goes on as `going` says.
fn behind(going: &str) -> Apps {
    let apps = up_to_date();
    apps.world.set("tailscale-installed", OLD);
    apps.world.set("going", going);
    apps
}

fn system_calls(apps: &Apps) -> Vec<String> {
    let calls = apps.world.recorded("system-calls");
    calls.lines().map(str::to_owned).collect()
}

fn rows(plan: &Plan) -> Vec<(Account, Verb, &str)> {
    (plan.steps.iter())
        .map(|step| (step.account, step.verb, step.target.as_str()))
        .collect()
}

fn with_target<'p>(plan: &'p Plan, start: &str) -> &'p Step {
    (plan.steps.iter())
        .find(|step| step.target.starts_with(start))
        .unwrap_or_else(|| panic!("no row {start} in {:?}", plan.steps))
}

#[test]
fn one_plan_and_one_run_bring_the_whole_server_up_to_date() {
    let apps = Apps::new();
    apps.server_says(SETUP_DIFFERS);
    apps.world.set("package-list", TWO_PACKAGES);
    apps.world.set("tailscale-installed", OLD);
    apps.world.set(
        "going",
        "updating preparing\nupdated installing\nupdated waiting\nupdated updated\n",
    );
    apps.world.set("plan-summary", CHANGES_THE_MACHINE);
    apps.world.set("apply-settles", "");

    let went = apps.add(&update());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    let server = |verb, target| (Account::Server, verb, target);
    assert_eq!(
        rows(&went.plan),
        [
            server(Verb::Change, "drydock's setup (service: security updates)"),
            server(Verb::Change, "packages: 2 to update"),
            server(Verb::Change, "tailscale: 1.900.1 → 1.900.2"),
            server(Verb::Record, "lists: ~/.config/drydock/toolchain.json"),
            server(
                Verb::Install,
                "toolchain: base, private · versions from 17 Dec"
            ),
            (
                Account::Vultr,
                Verb::Change,
                "server: orchard (add 0, change 1, destroy 0)"
            ),
            (Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
    assert_eq!(
        with_target(&went.plan, "packages").footnote.as_deref(),
        Some("libc6 2.42-1 → 2.42-2, linux-image-7.0.0-10-generic 7.0.0-10.10 (new)")
    );
    assert_eq!(
        with_target(&went.plan, "server: orchard (")
            .footnote
            .as_deref(),
        Some("Vultr may restart orchard for this: its apps then go down for a moment")
    );
    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, start 5, done 5, start 6, done 6, Done"
    );
    assert!(notes(&went.events).contains(&"orchard runs Tailscale 1.900.2".to_owned()));

    // What was behind is current now, so the same plan finds nothing.
    apps.server_says(r#"{"version":1,"steps":[],"notes":[],"failed":null}"#);
    apps.world.unset("package-list");
    let again = apps.plan(&update()).0.unwrap();
    assert_eq!(
        rows(&again),
        [
            server(Verb::Check, "packages: up to date"),
            server(Verb::Check, "tailscale: 1.900.2 (unchanged)"),
            server(
                Verb::Check,
                "toolchain: base, private · versions from 17 Dec (unchanged)"
            ),
        ]
    );
    assert!(again.changes_nothing());
}

#[test]
fn a_run_stopped_after_a_part_is_finished_by_the_same_command() {
    let apps = Apps::new();
    apps.server_says(SETUP_DIFFERS);
    apps.world.set("tailscale-installed", OLD);
    apps.world
        .set("going", "unchanged waiting\nunchanged updated\n");

    // Asked before each part: the setup runs, and the stop is heard before the packages.
    let stopped = apps.go(&update(), &stop_from(1));
    apps.server_says(r#"{"version":1,"steps":[],"notes":[],"failed":null}"#);
    let finished = apps.add(&update());

    assert_eq!(story(&stopped.events), "prepare, start 0, done 0, Stopped");
    assert_eq!(finished.ending(), Ending::Done);
    assert_eq!(
        (finished.plan.steps.iter())
            .map(|step| step.verb)
            .collect::<Vec<_>>(),
        [Verb::Check, Verb::Change, Verb::Record, Verb::Install]
    );
    assert_eq!(system_calls(&apps), ["start 1.900.2", "keep 1.900.2"]);
}

#[test]
fn a_recipe_that_would_replace_the_machine_is_left_out_and_said_so_at_the_end_while_the_rest_runs()
{
    let apps = behind("unchanged waiting\nunchanged updated\n");
    apps.world.set("plan-summary", REPLACE_MACHINE);

    let went = apps.add(&update());

    let last = went.plan.steps.last().unwrap();
    assert_eq!((last.account, last.verb), (Account::Vultr, Verb::ByHand));
    let said = "orchard differs from this drydock's recipe in what only a new machine can change: an update never replaces the machine, so this part is left out; to have it, run drydock server destroy orchard, then drydock server new orchard";
    assert_eq!(last.footnote.as_deref(), Some(said));
    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, start 2, done 2, by hand 3, Done"
    );
    assert_eq!(notes(&went.events).last().unwrap(), said);
    assert_eq!(apps.world.applies(), 0);
    assert_eq!(apps.world.recorded("tailscale-installed").trim(), PINNED);
}

#[test]
fn the_word_is_sent_once_the_server_waits_for_it_and_over_a_login_of_its_own() {
    let apps = behind(
        "unchanged installing\noffline\noffline\nunchanged checking\nunchanged waiting\nunchanged updated\n",
    );

    let went = apps.add(&update());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    assert_eq!(system_calls(&apps), ["start 1.900.2", "keep 1.900.2"]);
    let args = apps.world.recorded("ssh-args");
    let word = args.lines().find(|call| call.contains("system keep"));
    assert!(
        word.is_some_and(|call| !call.contains("system status")),
        "{word:?}"
    );
}

#[test]
fn the_same_command_after_a_cut_follows_the_update_under_way_and_sends_its_word() {
    let apps = behind("unchanged waiting\nunchanged updated\n");
    apps.world.set("under-way", PINNED);

    let went = apps.add(&update());

    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
    assert_eq!(
        rows(&went.plan)[0],
        (
            Account::Server,
            Verb::Wait,
            "the update under way (Ubuntu's packages, tailscale 1.900.2)"
        )
    );
    assert_eq!(
        system_calls(&apps),
        ["keep 1.900.2"],
        "none was started beside it"
    );
}

// The person takes a while to say yes, and the update ends before the run looks at it again.
#[test]
fn an_update_under_way_that_ended_before_the_yes_is_told_with_its_end() {
    let apps = behind("unchanged checking\nunchanged restored nobody logged in\n");
    apps.world.set("under-way", PINNED);

    let went = apps.add(&update());

    assert_eq!(
        story(&went.events),
        "prepare, start 0, failed 0, start 1, done 1, Failed"
    );
    assert_eq!(system_calls(&apps), [""; 0]);
}

#[test]
fn a_dropped_connection_is_made_again_and_says_that_the_old_tailscale_was_put_back_and_why() {
    let apps = behind(
        "updated installing\noffline\noffline\nupdated restoring\nupdated restored it did not come back to the tailnet\n",
    );
    apps.world.set("start-unheard", "");

    let went = apps.add(&update());

    assert_eq!(system_calls(&apps), ["start 1.900.2"], "it is started once");
    assert_eq!(
        what_failed(&went.events),
        "Tailscale 1.900.1 was put back in place of 1.900.2: it did not come back to the tailnet"
    );
    // The packages were updated, and the toolchain still has its turn.
    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, failed 1, start 2, done 2, Failed"
    );
}

#[test]
fn a_server_that_does_not_answer_again_ends_the_run_and_nothing_more_is_begun_on_it() {
    let apps = behind("offline\n");
    apps.world.set("plan-summary", CHANGES_THE_MACHINE);
    let mut engine = apps.engine();
    engine.update_window = Duration::ZERO;
    let plan = engine.plan(&update()).unwrap();
    let mut events = Vec::new();

    let ending = engine.run(&update(), &plan, &mut |event| events.push(event), &|| false);

    assert_eq!(ending, Ok(Ending::Failed));
    assert_eq!(
        what_failed(&events),
        "No response from orchard. Check it is online, then run again\norchard did not answer again in time. It goes on by itself, and puts the old Tailscale back when nobody logs in: run the same command again"
    );
    assert_eq!(
        apps.world.applies(),
        0,
        "Vultr may restart it for the apply"
    );
}

#[test]
fn a_stop_while_the_server_updates_itself_ends_the_run_and_says_that_it_goes_on() {
    let apps = behind("unchanged checking\n");

    // Heard at the first look, after the setup's and the system's turn were asked for.
    let went = apps.go(&update(), &stop_from(1));

    assert_eq!(went.ending(), Ending::Stopped);
    assert_eq!(
        what_failed(&went.events),
        "stopped while orchard updates itself: it goes on, and the same command follows it; without a login of drydock within 10 minutes of the change it puts the old Tailscale back"
    );
}

#[test]
fn mains_pin_is_taken_when_it_is_well_formed_and_5_days_old_and_else_the_carried_one_with_the_reason()
 {
    let carried: Value = {
        let (_, bytes) = recipe::files()
            .iter()
            .find(|(name, _)| *name == "pins.json")
            .unwrap();
        serde_json::from_slice(bytes).unwrap()
    };
    let carried = (carried.as_array().unwrap().iter())
        .find(|pin| pin["name"] == "tailscale_package")
        .unwrap()["version"]
        .as_str()
        .unwrap()
        .to_owned();
    let kept =
        |why: &str| format!("tailscale: 0.0.1 → {carried} ({why}: the one this drydock carries)");
    let refused = kept("main's pin was refused (it names no version with its release date)");
    // (case, what main holds, the row)
    let rows = [
        (
            "old enough",
            Some(pins("1.900.7", "2026-01-02")),
            "tailscale: 0.0.1 → 1.900.7".to_owned(),
        ),
        (
            "released in a year to come",
            Some(pins("1.900.7", "9000-01-02")),
            kept("main's pin was refused (it is under 5 days old)"),
        ),
        ("out of reach", None, kept("main could not be reached")),
        (
            "a page instead of the file",
            Some("<html>".to_owned()),
            refused.clone(),
        ),
        (
            "a version that is none",
            Some(pins("1.900.7; reboot", "2026-01-02")),
            refused.clone(),
        ),
        (
            "a day that is none",
            Some(pins("1.900.7", "2026-02-30")),
            refused,
        ),
    ];
    let apps = up_to_date();
    apps.world.set("tailscale-installed", "0.0.1");
    for (case, main, target) in rows {
        match main {
            Some(pins) => apps.world.set("curl-out.pins", &pins),
            None => apps.world.unset("curl-out.pins"),
        }

        let plan = apps.plan(&update()).0.unwrap();

        assert_eq!(with_target(&plan, "tailscale").target, target, "{case}");
    }
}

#[test]
fn a_pin_is_taken_once_five_whole_days_have_passed_since_the_day_of_its_release() {
    // Days before today, by the clock the program reads, and whether main's pin is taken.
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let apps = up_to_date();
    apps.world.set("tailscale-installed", "0.0.1");
    for (days, taken) in [(5, false), (6, true)] {
        // A Mac's date, else Linux's.
        let asked = "date -u -r $1 +%F 2>/dev/null || date -u -d @$1 +%F";
        let day = std::process::Command::new("sh")
            .args(["-c", asked, "sh", &(now - days * 86_400).to_string()])
            .output()
            .unwrap();
        let day = String::from_utf8(day.stdout).unwrap();
        apps.world
            .set("curl-out.pins", &pins("1.900.7", day.trim()));

        let plan = apps.plan(&update()).0.unwrap();

        let target = &with_target(&plan, "tailscale").target;
        assert_eq!(target.contains("1.900.7"), taken, "{days} days: {target}");
    }
}

#[test]
fn a_tailscale_newer_than_the_pin_is_left_as_it_is() {
    let apps = up_to_date();
    apps.world.set("tailscale-installed", "1.900.10");

    let plan = apps.plan(&update()).0.unwrap();

    assert_eq!(
        with_target(&plan, "tailscale"),
        &row(
            Account::Server,
            Verb::Check,
            "tailscale: 1.900.10 (newer than drydock's 1.900.2, left as it is)",
            None
        )
    );
}

#[test]
fn a_package_that_blocks_ubuntus_is_named_before_the_yes_with_what_to_do_and_the_rest_is_updated() {
    let list = |blocked_by: &str| {
        format!(
            r#"{{"version":1,"packages":[],"unfinished":true,"blocked_by":{blocked_by},"stale":null}}"#
        )
    };
    let lacks = "what owner-tool depends on is not installed, so no package of Ubuntu's is updated on orchard, not by its daily security updates either: on orchard, install what is missing (sudo apt-get check names it) or remove it with sudo apt-get remove owner-tool, then run this again";
    let owner_tool = r#"["owner-tool"]"#;
    // (case, the packages whose dependencies are not met, those apt would remove, who is named, what
    // the row says)
    let rows = [
        (
            "unmet dependencies",
            owner_tool,
            owner_tool,
            "owner-tool",
            lacks.to_owned(),
        ),
        (
            "unmet dependencies apt finds no way out of",
            owner_tool,
            "[]",
            "owner-tool",
            lacks.to_owned(),
        ),
        (
            "unmet dependencies whose repair would remove another package",
            owner_tool,
            r#"["other"]"#,
            "owner-tool, other",
            format!(
                "{lacks}; apt would also have to remove other, for good or for a moment, which drydock never does"
            ),
        ),
        (
            "a conflict",
            "[]",
            owner_tool,
            "owner-tool",
            "apt would have to remove owner-tool, for good or for a moment, which drydock never does, so it updates no package of Ubuntu's on orchard: on orchard, look at what sudo apt-get dist-upgrade would do and settle it there, then run this again".to_owned(),
        ),
    ];
    for (case, unmet, blocked_by, named, said) in rows {
        let apps = Apps::new();
        apps.world.set("tailscale-installed", OLD);
        apps.world.set(
            "going",
            "failed waiting no package was updated\nfailed updated no package was updated\n",
        );
        apps.world.set("package-list", &list(blocked_by));
        apps.world.set("unmet", unmet);

        let went = apps.add(&update());

        let blocked = with_target(&went.plan, "packages");
        assert_eq!(
            blocked.target,
            format!("packages: blocked by {named}"),
            "{case}"
        );
        assert_eq!(blocked.verb, Verb::ByHand, "{case}");
        assert_eq!(blocked.footnote.as_ref(), Some(&said), "{case}");
        assert_eq!(
            story(&went.events),
            "prepare, by hand 0, start 1, done 1, start 2, done 2, start 3, done 3, Done",
            "{case}"
        );
        assert!(notes(&went.events).contains(&said), "{case}");
        assert_eq!(apps.world.recorded("tailscale-installed").trim(), PINNED);
        assert!(!apps.world.recorded("marker").is_empty(), "{case}");
    }
}

#[test]
fn a_package_whose_missing_dependency_can_be_installed_blocks_nothing() {
    let apps = behind("updated waiting\nupdated updated\n");
    apps.world.set("unmet", r#"["owner-tool"]"#);
    apps.world.set(
        "package-list",
        r#"{"version":1,"packages":[{"name":"needed","from":null,"to":"2"}],"unfinished":true,"blocked_by":[],"stale":null}"#,
    );

    let went = apps.add(&update());

    let packages = with_target(&went.plan, "packages");
    assert_eq!(packages.verb, Verb::Change);
    assert_eq!(packages.target, "packages: 1 to update");
    assert_eq!(
        packages.footnote.as_deref(),
        Some("what owner-tool lacks is installed first; needed 2 (new)")
    );
    assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
}

#[test]
fn what_differs_at_vultr_is_applied_to_a_server_that_does_not_answer_and_the_rest_is_said_to_be_left()
 {
    let apps = up_to_date();
    apps.world.set("plan-summary", CHANGES_THE_MACHINE);
    apps.world.set("under-way", PINNED);
    apps.world.set("going", "offline\n");

    let went = apps.add(&update());

    assert_eq!(
        rows(&went.plan),
        [
            (
                Account::Server,
                Verb::ByHand,
                "the server itself: left as it is"
            ),
            (
                Account::Vultr,
                Verb::Change,
                "server: orchard (add 0, change 1, destroy 0)"
            ),
            (Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
    let said = "drydock could not look at orchard, so its setup, its packages, Tailscale and its toolchain are left out: No response from orchard. Check it is online, then run again";
    assert_eq!(went.plan.steps[0].footnote.as_deref(), Some(said));
    assert_eq!(
        story(&went.events),
        "prepare, by hand 0, start 1, done 1, start 2, done 2, Done"
    );
    assert_eq!(notes(&went.events).last().unwrap(), said);
    assert_eq!(apps.world.applies(), 1);
}

#[test]
fn a_server_that_does_not_answer_and_differs_in_nothing_at_vultr_has_no_plan() {
    let apps = up_to_date();
    apps.world.set("under-way", PINNED);
    apps.world.set("going", "offline\n");

    let refused = apps.plan(&update()).0.unwrap_err();

    assert_eq!(
        refused.message,
        "No response from orchard. Check it is online, then run again"
    );
}

#[test]
fn toolchain_lists_that_cannot_be_read_leave_only_the_toolchain_out() {
    let apps = behind("unchanged waiting\nunchanged updated\n");
    apps.world.set("server-lists", "{not json");
    apps.world.set("plan-summary", CHANGES_THE_MACHINE);

    let went = apps.add(&update());

    let toolchain = with_target(&went.plan, "toolchain");
    assert_eq!(
        (toolchain.verb, toolchain.target.as_str()),
        (Verb::ByHand, "toolchain: left as it is")
    );
    let said = toolchain.footnote.clone().unwrap();
    assert!(
        said.contains("orchard:~/.config/drydock/toolchain.json"),
        "{said}"
    );
    assert_eq!(
        story(&went.events),
        "prepare, start 0, done 0, start 1, done 1, by hand 2, start 3, done 3, start 4, done 4, Done"
    );
    assert_eq!(notes(&went.events).last().unwrap(), &said);
    assert_eq!(apps.world.applies(), 1);
}

#[test]
fn a_package_update_that_fails_is_told_on_its_row_and_tailscale_goes_on() {
    let apps = behind("failed waiting apt could not\nfailed updated apt could not\n");
    apps.world.set("package-list", TWO_PACKAGES);

    let went = apps.add(&update());

    assert_eq!(what_failed(&went.events), "apt could not");
    assert_eq!(
        story(&went.events),
        "prepare, start 0, failed 0, start 1, done 1, start 2, done 2, Failed"
    );
}

#[test]
fn without_the_current_program_nothing_that_needs_it_is_tried_and_the_toolchain_is_still_switched()
{
    let apps = up_to_date();
    apps.server_holds_another_build();
    apps.world.set("old-program", "");
    apps.ssh_call_fails("build", 1, "no space left on device");

    let went = apps.add(&update());

    assert_eq!(
        rows(&went.plan)[..3],
        [
            (Account::Server, Verb::Install, "drydock-server"),
            (Account::Server, Verb::Change, "packages: all of Ubuntu's"),
            (
                Account::Server,
                Verb::Change,
                "tailscale: 1.900.2 (which version runs now is not known)"
            ),
        ]
    );
    assert_eq!(
        story(&went.events),
        "prepare, start 0, failed 0, start 1, failed 1, start 2, failed 2, start 3, done 3, Failed"
    );
    assert!(what_failed(&went.events).contains("no space left on device"));
    let failures: Vec<&str> = (went.events.iter())
        .filter_map(|event| match event {
            Event::StepFailed { step: 1.., message } => Some(message.as_str()),
            _ => None,
        })
        .collect();
    let needs = "not done: it needs the current drydock-server, which the server does not have";
    assert_eq!(failures, [needs, needs]);
    assert_eq!(system_calls(&apps), [""; 0]);
}

#[test]
fn a_setup_that_fails_leaves_the_packages_and_tailscale_their_turn() {
    let apps = behind("unchanged waiting\nunchanged updated\n");
    apps.server_says(SETUP_DIFFERS);
    apps.apply_fails_at("security-updates");

    let went = apps.add(&update());

    assert_eq!(
        story(&went.events),
        "prepare, start 0, failed 0, start 1, done 1, start 2, done 2, start 3, done 3, Failed"
    );
}

#[test]
fn an_apps_kept_token_goes_with_the_apply_only_to_a_server_that_lacks_it() {
    const TOKEN: &str = "ops_made-up-token-1";
    // (case, the token the server keeps, the one it is sent)
    let rows = [
        ("a server made again", "", Value::from(TOKEN)),
        ("a server that has it", "ops_made-up-token-0", Value::Null),
    ];
    for (case, held, sent) in rows {
        let apps = Apps::holding(|record| {
            let mut entry = held_app(18080, Some("tally"), true);
            entry.environment = Some(EnvironmentId::try_from("envtally".to_owned()).unwrap());
            record.apps.insert(app("tally"), entry);
        });
        let token = Secret::token(TOKEN.to_owned()).unwrap();
        (apps.engine())
            .keep_token(&orchard_name(), &app("tally"), token)
            .unwrap();
        apps.world.set("server-token", held);

        let went = apps.add(&update());

        assert_eq!(went.ending(), Ending::Done, "{}", what_failed(&went.events));
        let request: Value = serde_json::from_str(&apps.sent("apply")).unwrap();
        let tally = &request["apps"]["tally"];
        assert_eq!(tally["environment_token"], sent, "{case}");
        assert_eq!(tally["environment"], "envtally", "{case}");
        let kept = if held.is_empty() { TOKEN } else { held };
        assert_eq!(apps.world.recorded("server-token"), kept, "{case}");
    }
}

#[test]
fn a_restart_that_is_due_after_the_run_is_said_and_not_done() {
    let apps = behind("updated waiting\nupdated updated\n");
    apps.world.set("restart-due", r#"["libc6"]"#);

    let went = apps.add(&update());

    assert_eq!(
        notes(&went.events).last().unwrap(),
        "orchard needs a restart (libc6): drydock server restart orchard does it"
    );
    assert_eq!(system_calls(&apps), ["start 1.900.2", "keep 1.900.2"]);
}
