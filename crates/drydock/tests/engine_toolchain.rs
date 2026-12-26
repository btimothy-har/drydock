//! `drydock toolchain` on a made server, and the toolchain row of `server new`: the plan read from
//! the server's lists and marker, the lists written on the server, the switch with the tree and
//! its values, and git's name and email the profile `identity` sets in admin's `~/.gitconfig`.
//! Stand-ins for `op`, `tofu`, `ssh`, `curl` and `git`.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::time::{SystemTime, UNIX_EPOCH};

use app_rig::{Apps, notes, row, stop_from};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Step, Verb};
use drydock::model::ServerLists;
use drydock::toolchain_tree;
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{Package, Profile, ServerName};
use engine_rig::destroy::destroy_orchard;
use engine_rig::{MAIN_DATE, World, main_lock, orchard_name, story, what_failed};

fn profiles(words: &[&str]) -> Vec<Profile> {
    words
        .iter()
        .map(|w| Profile::try_from(w.to_string()).unwrap())
        .collect()
}

fn packages(words: &[&str]) -> Vec<Package> {
    words
        .iter()
        .map(|w| Package::try_from(w.to_string()).unwrap())
        .collect()
}

fn lists(given: &[&str], extra: &[&str]) -> ServerLists {
    ServerLists {
        profiles: profiles(given),
        packages: packages(extra),
    }
}

// The lists admin's `~/.config/drydock/toolchain.json` holds on the server.
fn on_server(world: &World) -> ServerLists {
    serde_json::from_str(&world.recorded("server-lists")).unwrap()
}

fn toolchain(given: Option<&[&str]>, extra: Option<&[&str]>) -> Action {
    Action::Toolchain {
        server: orchard_name(),
        profiles: given.map(profiles),
        packages: extra.map(packages),
    }
}

fn new_with(given: Option<&[&str]>, extra: Option<&[&str]>) -> Action {
    Action::New {
        name: orchard_name(),
        region: None,
        size: None,
        storage: None,
        profiles: given.map(profiles),
        packages: extra.map(packages),
    }
}

fn switch(verb: Verb, target: &str) -> Step {
    row(Account::Server, verb, target, None)
}

// The row that writes the server's lists.
fn record_lists() -> Step {
    switch(Verb::Record, "lists: ~/.config/drydock/toolchain.json")
}

// A server made without the profile identity.
fn made() -> World {
    let world = World::in_memory();
    world.go(&|| false);
    world
}

const GIT_SET: &str = "[user]\n\tname = Test One\n\temail = test1@example.com\n";

// The bytes of `machine/values.json` in a tar the switch was sent: its one JSON object.
fn values_in(tar: &str) -> String {
    let start = tar.find(r#"{"version""#).expect("the tar holds the values");
    let end = start + tar[start..].find('\0').unwrap();
    tar[start..end].to_owned()
}

// How a change row names the marker held and the one the switch leaves.
fn ids(before: &str, after: &str) -> String {
    let short = |marker: &str| sha256_hex(marker.as_bytes())[..8].to_owned();
    format!("{} → {}", short(before), short(after))
}

#[test]
fn a_plan_says_whether_the_switch_installs_changes_or_leaves_the_toolchain() {
    let apps = Apps::new();
    let plain = toolchain(None, None);

    let first = apps.plan(&plain).0.unwrap();
    apps.add(&plain);
    let again = apps.plan(&plain).0.unwrap();
    let before = apps.world.recorded("marker");
    let changed = apps.add(&toolchain(Some(&["desk"]), None));

    assert_eq!(
        first.steps,
        [
            record_lists(),
            switch(
                Verb::Install,
                "toolchain: base, private · versions from 17 Dec"
            )
        ]
    );
    assert_eq!(
        again.steps,
        [switch(
            Verb::Check,
            "toolchain: base, private · versions from 17 Dec (unchanged)"
        )]
    );
    let [record, change] = changed.plan.steps.as_slice() else {
        panic!("{:?}", changed.plan.steps);
    };
    assert_eq!(*record, record_lists());
    assert_eq!(
        *change,
        switch(
            Verb::Change,
            &format!(
                "toolchain: base, private, desk · versions from 17 Dec ({})",
                ids(&before, &apps.world.recorded("marker"))
            )
        )
    );
}

// 29 Nov 2026.
const NOV_29: u64 = 1_795_910_400;

#[test]
fn a_server_switches_to_mains_pin_whichever_day_it_holds_and_keeps_its_own_when_main_is_out_of_reach()
 {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    // Newer than the carried lock, and old enough to be accepted.
    let recent = now - 3 * 86_400 - 60;
    let recent_day = drydock::toolchain_pin::date_of(recent);
    // (case, the pin the server holds, what main serves after, the row's words after the profiles)
    let rows = [
        (
            "an older pin",
            NOV_29,
            Some(MAIN_DATE),
            "versions from 17 Dec ({ids}; was 29 Nov)".to_owned(),
        ),
        (
            "a newer pin main has since reverted",
            MAIN_DATE,
            Some(NOV_29),
            "versions from 29 Nov ({ids}; was 17 Dec)".to_owned(),
        ),
        (
            "main out of reach",
            recent,
            None,
            format!(
                "versions from {recent_day} (unchanged; main could not be reached: kept the newest known)"
            ),
        ),
    ];
    for (case, held, main, said) in rows {
        let apps = Apps::new();
        let plain = toolchain(None, None);
        apps.world.set("curl-out.lock", &main_lock(held));
        apps.add(&plain);
        let before = apps.world.recorded("marker");
        match main {
            Some(date) => apps.world.set("curl-out.lock", &main_lock(date)),
            None => apps.world.unset("curl-out.lock"),
        }

        let went = apps.add(&plain);

        let target = said.replace("{ids}", &ids(&before, &apps.world.recorded("marker")));
        let verb = if main.is_some() {
            Verb::Change
        } else {
            Verb::Check
        };
        assert_eq!(
            went.plan.steps,
            [switch(
                verb,
                &format!("toolchain: base, private · {target}")
            )],
            "{case}"
        );
        let sent = main_lock(main.unwrap_or(held));
        assert!(apps.sent("toolchain").contains(&sent), "{case}");
    }
}

#[test]
fn a_run_writes_the_lists_on_the_server_then_switches_as_admin_to_the_tree_with_their_values() {
    let apps = Apps::new();

    let went = apps.add(&toolchain(
        Some(&["desk"]),
        Some(&["jq", "python3Packages.numpy"]),
    ));

    assert_eq!(went.ended.unwrap(), Ending::Done);
    assert_eq!(
        apps.world.recorded("server-lists"),
        "{\n  \"profiles\": [\n    \"desk\"\n  ],\n  \"packages\": [\n    \"jq\",\n    \"python3Packages.numpy\"\n  ]\n}\n"
    );
    let written = went.calls.iter().position(|c| c == "ssh lists").unwrap();
    let switched = went
        .calls
        .iter()
        .position(|c| c == "ssh toolchain")
        .unwrap();
    assert!(written < switched, "{:?}", went.calls);
    assert!(
        !went.calls.iter().any(|c| c == "op edit"),
        "{:?}",
        went.calls
    );
    let tar = apps.sent("toolchain");
    // An entry's name sits NUL-padded in its header; the tree's scripts also name the file.
    assert_eq!(tar.matches("machine/values.json\0").count(), 1);
    let values = values_in(&tar);
    assert_eq!(
        values,
        r#"{"version":1,"user":"admin","home":"/home/admin","profiles":["base","private","desk"],"packages":["jq","python3Packages.numpy"],"private":null}"#
    );
    assert_eq!(
        apps.world.recorded("marker"),
        format!(
            "{}\n{}\n",
            toolchain_tree::name_with(main_lock(MAIN_DATE).as_bytes()).as_str(),
            sha256_hex(values.as_bytes())
        )
    );
    let ssh = apps.world.recorded("ssh-args");
    let call = ssh.lines().find(|l| l.contains("toolchain.sh")).unwrap();
    assert!(call.contains("admin@") && !call.contains("sudo"), "{call}");
}

#[test]
fn a_run_keeps_a_list_it_is_not_given_and_switches_only_when_a_list_changed() {
    type Lists<'l> = Option<&'l [&'l str]>;
    type Case<'l> = (
        &'l str,
        Lists<'l>,
        Lists<'l>,
        &'l [&'l str],
        &'l [&'l str],
        bool,
    );
    let cases: [Case; 5] = [
        ("neither given", None, None, &["desk"], &["jq"], false),
        (
            "profiles given",
            Some(&["development"]),
            None,
            &["development"],
            &["jq"],
            true,
        ),
        (
            "packages given",
            None,
            Some(&["ripgrep"]),
            &["desk"],
            &["ripgrep"],
            true,
        ),
        ("only base given", Some(&["base"]), None, &[], &["jq"], true),
        (
            "every server's and a repeat given",
            Some(&["desk", "base", "private", "desk"]),
            None,
            &["desk"],
            &["jq"],
            false,
        ),
    ];
    for (case, given, extra, kept, kept_packages, switched) in cases {
        let apps = Apps::new();
        apps.add(&toolchain(Some(&["desk"]), Some(&["jq"])));

        let went = apps.add(&toolchain(given, extra));

        assert_eq!(went.ending(), Ending::Done, "{case}");
        assert_eq!(on_server(&apps.world), lists(kept, kept_packages), "{case}");
        let sent = went
            .calls
            .iter()
            .any(|c| c == "ssh toolchain" || c == "ssh lists");
        assert_eq!(sent, switched, "{case}: {:?}", went.calls);
    }
}

#[test]
fn a_plan_with_no_list_given_takes_the_servers_file_else_what_its_last_switch_was_given() {
    // The row's ids come from the markers the switch leaves and holds, as in the test above.
    let cases: [(&str, Option<&str>, Vec<Step>, &str); 2] = [
        (
            "a file a person edited",
            Some(r#"{"profiles":["development"]}"#),
            vec![],
            "Change toolchain: base, private, development · versions from 17 Dec ({ids})",
        ),
        (
            "no file",
            None,
            vec![record_lists()],
            "Check toolchain: base, private, desk · versions from 17 Dec (unchanged)",
        ),
    ];
    for (case, file, first, switched_to) in cases {
        let apps = Apps::new();
        apps.add(&toolchain(Some(&["desk"]), Some(&["jq"])));
        match file {
            Some(text) => apps.world.set("server-lists", text),
            None => apps.world.unset("server-lists"),
        }
        let before = apps.world.recorded("marker");

        let went = apps.add(&toolchain(None, None));

        let [rows @ .., switched] = went.plan.steps.as_slice() else {
            panic!("{case}: {:?}", went.plan.steps);
        };
        assert_eq!(rows, first, "{case}");
        let after = apps.world.recorded("marker");
        assert_eq!(
            format!("{:?} {}", switched.verb, switched.target),
            switched_to.replace("{ids}", &ids(&before, &after)),
            "{case}"
        );
    }
}

#[test]
fn a_lists_file_that_is_not_valid_refuses_the_plan_naming_the_server_the_file_and_where() {
    let apps = Apps::new();
    apps.world
        .set("server-lists", "{\n  \"profiles\": [\"desk\",]\n}\n");

    let refused = apps.plan(&toolchain(Some(&["desk"]), None)).0.unwrap_err();

    assert_eq!(
        refused.message,
        "orchard:~/.config/drydock/toolchain.json: trailing comma at line 2 column 23"
    );
}

#[test]
fn a_switch_that_fails_says_why_and_the_next_plan_takes_the_lists_it_was_given() {
    let hint = r#"orchard holds the packages jq, and a name the server does not know fails the switch: give the right ones with drydock toolchain orchard --package <name>, or edit "packages" in ~/.config/drydock/toolchain.json on orchard"#;
    type Case = (
        &'static str,
        Option<&'static [&'static str]>,
        u32,
        &'static str,
        &'static str,
        Vec<&'static str>,
    );
    let cases: [Case; 2] = [
        (
            "a failed switch with packages",
            Some(&["jq"]),
            1,
            "toolchain.sh: warning: the generation current until now may be removed in less than 30 days\nerror: builder failed\n",
            "the toolchain switch on the server failed (status 1): toolchain.sh: warning: the generation current until now may be removed in less than 30 days\nerror: builder failed",
            vec![hint],
        ),
        (
            "another switch running",
            None,
            99,
            "lock held\n",
            "another run on the server is still working: run the same command again when it ends",
            vec![],
        ),
    ];
    for (case, extra, status, said, message, told) in cases {
        let apps = Apps::new();
        apps.ssh_call_fails("toolchain", status, said);

        let went = apps.add(&toolchain(Some(&["desk"]), extra));

        assert_eq!(went.ended.unwrap(), Ending::Failed, "{case}");
        assert_eq!(notes(&went.events), told, "{case}");
        assert_eq!(what_failed(&went.events), message, "{case}");
        let next = apps.plan(&toolchain(None, None)).0.unwrap();
        let [switched] = next.steps.as_slice() else {
            panic!("{case}: {:?}", next.steps);
        };
        assert!(
            switched
                .target
                .starts_with("toolchain: base, private, desk · "),
            "{case}: {switched:?}"
        );
    }
}

#[test]
fn a_switch_that_ends_well_shows_its_warnings_and_nothing_else_it_said() {
    let warned = "toolchain.sh: warning: removing old generations failed; the switch is done";
    let kept = "toolchain.sh: warning: the generation current until now may be removed in less than 30 days";
    let said = format!(
        "Starting Home Manager activation\n{kept}\ntoolchain.sh: no toolchain here\n{warned}\ntoolchain.sh: warning: \u{1b}[2J\n"
    );
    let cases: [(&str, &str, Vec<&str>); 2] = [
        (
            "a switch that warns",
            &said,
            vec![kept, warned, "toolchain.sh: warning: ?[2J"],
        ),
        ("a quiet switch", "", vec![]),
    ];
    for (case, says, told) in cases {
        let apps = Apps::new();
        apps.ssh_call_says("toolchain", says);

        let went = apps.add(&toolchain(Some(&["desk"]), None));

        assert_eq!(went.ended.unwrap(), Ending::Done, "{case}");
        assert_eq!(notes(&went.events), told, "{case}");
    }
}

#[test]
fn a_run_ends_at_a_stop_or_a_failed_lists_write_and_switches_nothing_after_it() {
    for (case, stop, fault, ending, written) in [
        ("a stop before the write", 0, false, Ending::Stopped, false),
        ("a stop after the write", 1, false, Ending::Stopped, true),
        (
            "a write that fails",
            usize::MAX,
            true,
            Ending::Failed,
            false,
        ),
    ] {
        let apps = Apps::new();
        if fault {
            apps.ssh_call_fails("lists", 1, "mv: cannot move\n");
        }

        let went = apps.go(&toolchain(Some(&["desk"]), None), &stop_from(stop));

        assert_eq!(went.ended.unwrap(), ending, "{case}");
        assert_eq!(
            apps.world.recorded("server-lists").contains("desk"),
            written,
            "{case}"
        );
        assert!(!went.calls.iter().any(|c| c == "ssh toolchain"), "{case}");
    }
}

#[test]
fn a_run_whose_marker_changed_since_its_plan_is_refused_and_sends_nothing() {
    for held in [None, Some("one switch\n")] {
        let apps = Apps::new();
        if let Some(marker) = held {
            apps.world.set("marker", marker);
        }
        let action = toolchain(None, None);
        let engine = apps.engine();
        let plan = engine.plan(&action).unwrap();
        apps.world.set("marker", "another switch\n");

        let ran = engine.run(&action, &plan, &mut |_| (), &|| false);

        assert_eq!(
            ran.unwrap_err().message,
            "the plan changed since it was shown; nothing was done: open it again",
            "{held:?}"
        );
        assert!(
            !apps.calls().iter().any(|c| c == "ssh toolchain"),
            "{held:?}"
        );
    }
}

#[test]
fn a_server_that_does_not_answer_or_cannot_give_its_marker_gives_no_plan() {
    for (case, status, said, refused) in [
        (
            "an unreadable marker",
            1,
            "cat: permission denied\n",
            "the toolchain marker could not be read",
        ),
        (
            "an unreachable server",
            255,
            "ssh: connect to host orchard port 22: Connection refused\n",
            "No response from orchard. Check it is online, then run again",
        ),
    ] {
        let apps = Apps::new();
        apps.ssh_call_fails("marker", status, said);

        let message = apps.plan(&toolchain(None, None)).0.unwrap_err().message;

        assert!(message.starts_with(refused), "{case}: {message}");
    }
}

#[test]
fn a_toolchain_of_a_server_with_no_record_or_no_recorded_host_key_is_refused() {
    let ghost = Action::Toolchain {
        server: ServerName::try_from("ghost".to_owned()).unwrap(),
        profiles: None,
        packages: None,
    };
    type Case = (&'static str, fn() -> Apps, Action, &'static str);
    let cases: [Case; 2] = [
        (
            "no host key recorded",
            || Apps::holding(|record| record.host_key = None),
            toolchain(None, None),
            "orchard",
        ),
        ("no record", Apps::new, ghost, "ghost"),
    ];
    for (case, apps, action, server) in cases {
        assert_eq!(
            apps().plan(&action).0.unwrap_err().message,
            format!(
                "{server} has no entry with a recorded host key: run drydock server new {server} first"
            ),
            "{case}"
        );
    }
}

#[test]
fn a_run_over_what_a_killed_run_left_stores_it_first_then_records_the_lists_and_switches() {
    let apps = Apps::new();
    apps.world.leave_next_state();

    let went = apps.add(&toolchain(Some(&["desk"]), None));

    assert!(went.plan.steps[0].is_left_behind(), "{:?}", went.plan.steps);
    assert_eq!(went.ended.unwrap(), Ending::Done);
    assert_eq!(on_server(&apps.world).profiles, profiles(&["desk"]));
    assert!(went.calls.iter().any(|c| c == "ssh toolchain"));
}

#[test]
fn a_new_server_whose_switch_failed_is_finished_by_the_same_command_with_the_lists_it_was_given() {
    let world = World::in_memory();
    let action = new_with(Some(&["desk"]), Some(&["jq"]));
    world.set("toolchain-fails", "error: builder failed\n");
    let failed = world.go_with(&action, &|| false);
    assert_eq!(failed.ending, Ending::Failed);
    world.unset("toolchain-fails");

    let rerun = world.go_with(&action, &|| false);

    assert_eq!(rerun.ending, Ending::Done);
    assert_eq!(on_server(&world), lists(&["desk"], &["jq"]));
    let calls = world.recorded("install-calls");
    assert_eq!(calls.matches("toolchain\n").count(), 2, "{calls}");
    assert!(!world.row().unwrap().record.making);
}

#[test]
fn identity_sets_gits_name_and_email_in_admins_gitconfig_before_the_switch_and_keeps_the_rest() {
    type Case = (&'static str, fn() -> World, Action);
    let cases: [Case; 2] = [
        (
            "a new server",
            World::in_memory,
            new_with(Some(&["identity"]), None),
        ),
        (
            "a made server's toolchain",
            made,
            toolchain(Some(&["identity"]), None),
        ),
    ];
    for (case, world, action) in cases {
        let world = world();
        world.git_has(GIT_SET);
        world.set("server-gitconfig", "[core]\n\teditor = vi\n");

        let ran = world.go_with(&action, &|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}");
        let rows = &ran.plan.steps;
        let switched = rows.iter().position(Step::applies_the_toolchain).unwrap();
        assert_eq!(
            rows[switched - 1],
            row(
                Account::Server,
                Verb::Record,
                "git: Test One <test1@example.com>",
                None
            ),
            "{case}"
        );
        assert_eq!(
            world.recorded("server-gitconfig"),
            "[core]\n\teditor = vi\n[user]\n\tname = Test One\n\temail = test1@example.com\n",
            "{case}"
        );
        assert!(!world.work.join("gitconfig.edit").exists(), "{case}");
        let values = values_in(&world.recorded("toolchain-tar"));
        assert!(
            values.contains(r#""profiles":["base","private"],"#) && !values.contains("identity"),
            "{case}: {values}"
        );
    }
}

#[test]
fn a_new_server_gets_the_name_and_email_of_its_shown_plan_though_git_changed_since() {
    let world = World::in_memory();
    world.git_has(GIT_SET);
    world.set(
        "build-changes-git",
        "[user]\n\tname = Test Two\n\temail = test2@example.test\n",
    );

    let ran = world.go_with(&new_with(Some(&["identity"]), None), &|| false);

    assert_eq!(ran.ending, Ending::Done);
    assert_eq!(world.recorded("server-gitconfig"), GIT_SET);
}

#[test]
fn a_gitconfig_that_holds_gits_name_and_email_is_not_written_again() {
    let world = made();
    world.git_has(GIT_SET);
    let action = toolchain(Some(&["identity"]), None);
    world.go_with(&action, &|| false);

    let again = world.go_with(&action, &|| false);

    assert_eq!(again.ending, Ending::Done);
    let calls = world.recorded("install-calls");
    assert_eq!(calls.matches("put-gitconfig").count(), 1, "{calls}");
    assert_eq!(calls.matches("\ngitconfig").count(), 2, "{calls}");
}

#[test]
fn identity_without_gits_name_and_email_or_with_ones_git_cannot_give_is_refused_and_changes_nothing_on_the_server()
 {
    let unset = r#"the profile identity takes the name and email of git on this Mac, and git has none: run git config --global user.name "<your name>" and git config --global user.email <your email>, then run again"#;
    for (case, git, refused) in [
        ("no name and no email", "", unset),
        ("a name and no email", "[user]\n\tname = Test One\n", unset),
        (
            "an empty email",
            "[user]\n\tname = Test One\n\temail =\n",
            unset,
        ),
        (
            "an email that is not one",
            "[user]\n\tname = Test One\n\temail = test1.example.com\n",
            r#"git's email "test1.example.com" must be one @ with text on both sides and no space: correct it with git config --global, then run again"#,
        ),
        (
            "settings git cannot read",
            "[user\n",
            "git could not read its settings",
        ),
    ] {
        // A new server's plan logs in nowhere; a made one's reads its toolchain once.
        type Case = (fn() -> World, Action, &'static str);
        let cases: [Case; 2] = [
            (World::in_memory, new_with(Some(&["identity"]), None), ""),
            (made, toolchain(Some(&["identity"]), None), "marker\n"),
        ];
        for (world, action, read) in cases {
            let world = world();
            world.git_has(git);
            let calls = world.recorded("install-calls");

            let planned = world.engine().plan(&action);

            let message = planned.unwrap_err().message;
            assert!(message.starts_with(refused), "{case}: {message}");
            let added = world.recorded("install-calls")[calls.len()..].to_owned();
            assert_eq!(added, read, "{case}");
        }
    }
}

#[test]
fn a_new_server_gets_its_lists_written_and_its_toolchain_switched_before_the_record() {
    let world = World::in_memory();

    let ran = world.go_with(&new_with(Some(&["desk"]), Some(&["jq"])), &|| false);

    assert_eq!(ran.ending, Ending::Done);
    let rows = &ran.plan.steps;
    assert_eq!(
        rows[rows.len() - 2],
        switch(
            Verb::Install,
            "toolchain: base, private, desk · versions from 17 Dec"
        )
    );
    assert_eq!(on_server(&world), lists(&["desk"], &["jq"]));
    assert!(
        world
            .recorded("install-calls")
            .ends_with("marker\nput-lists\ntoolchain\n"),
        "{}",
        world.recorded("install-calls")
    );
}

#[test]
fn a_new_run_again_on_a_server_that_holds_a_toolchain_leaves_it_as_it_is_and_says_so() {
    let identity = new_with(Some(&["identity"]), None);
    let other = new_with(Some(&["desk"]), Some(&["jq"]));
    for (case, action, target) in [
        (
            "the toolchain it would switch to",
            &identity,
            "toolchain: base, private, identity · versions from 17 Dec",
        ),
        (
            "other lists given",
            &other,
            "toolchain: base, private, desk · versions from 17 Dec",
        ),
    ] {
        let world = World::in_memory();
        world.git_has(GIT_SET);
        world.go_half_way();
        // A run killed after its switch left the marker, and had no time to end its making.
        world.set("marker", "a switch\n");

        let again = world.go_with(action, &|| false);

        assert_eq!(again.ending, Ending::Done, "{case}");
        let rows = &again.plan.steps;
        assert_eq!(
            rows[rows.len() - 2],
            switch(Verb::Install, target),
            "{case}"
        );
        let calls = world.recorded("install-calls");
        for sent in ["\ntoolchain\n", "put-lists", "put-gitconfig"] {
            assert!(!calls.contains(sent), "{case}: {calls}");
        }
        assert_eq!(world.recorded("marker"), "a switch\n", "{case}");
        assert_eq!(
            notes(&again.events),
            [
                "orchard already holds a toolchain: it is left as it is; drydock toolchain orchard changes it",
                "to log in, run ssh admin@orchard"
            ],
            "{case}"
        );
    }
}

#[test]
fn a_new_whose_toolchain_fails_keeps_the_server_and_says_how_to_finish_it() {
    let world = World::in_memory();
    world.set("toolchain-fails", "error: builder failed\n");

    let ran = world.go(&|| false);

    let last = ran.plan.steps.len() - 1;
    assert!(
        story(&ran.events).ends_with(&format!(
            "failed {}, start {last}, done {last}, Failed",
            last - 1
        )),
        "{}",
        story(&ran.events)
    );
    let said = what_failed(&ran.events);
    assert!(
        said.starts_with("the toolchain switch on the server failed")
            && said.ends_with("; run the same server new again, with the same flags, to finish it"),
        "{said}"
    );
    assert!(world.row().unwrap().record.host_key.is_some());
    let world = world.ready_to_destroy();
    assert!(world.engine().plan(&destroy_orchard()).is_ok());
}

#[test]
fn a_new_whose_toolchain_ends_well_shows_its_warnings_and_nothing_else_it_said() {
    let warned = "toolchain.sh: warning: removing old generations failed; the switch is done";
    let said = format!("Starting Home Manager activation\n{warned}\n");
    let log_in = "to log in, run ssh admin@orchard";
    for (case, says, told) in [
        ("a switch that warns", said.as_str(), vec![warned, log_in]),
        ("a quiet switch", "", vec![log_in]),
    ] {
        let world = World::in_memory();
        world.set("toolchain-says", says);

        let ran = world.go(&|| false);

        assert_eq!(ran.ending, Ending::Done, "{case}");
        assert_eq!(notes(&ran.events), told, "{case}");
    }
}
