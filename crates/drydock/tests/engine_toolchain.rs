//! `drydock toolchain` on a made server, and the toolchain row of `server new`: the plan read from
//! the server's marker, the switch with the tree and its values, the record's lists, and the item
//! `personal` the profile `identity` reads. Stand-ins for `op`, `tofu`, `ssh` and `curl`.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Fault, notes, row, stop_from};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, PERSONAL, Step, Verb};
use drydock::toolchain_tree;
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{Package, Profile, ServerName};
use engine_rig::destroy::destroy_orchard;
use engine_rig::{World, orchard_name, story, what_failed};
use support::personal_by_hand;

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

// A server made with the profile identity and no item `personal`.
fn made_without_personal() -> (World, Action) {
    let world = World::in_memory();
    world.go(&|| false);
    (world, toolchain(Some(&["identity"]), None))
}

// The bytes of `machine/values.json` in a tar the switch was sent: its one JSON object.
fn values_in(tar: &str) -> String {
    let start = tar.find(r#"{"version""#).expect("the tar holds the values");
    let end = start + tar[start..].find('\0').unwrap();
    tar[start..end].to_owned()
}

#[test]
fn a_plan_says_whether_the_switch_installs_changes_or_leaves_the_toolchain() {
    let apps = Apps::new();
    let plain = toolchain(None, None);

    let first = apps.plan(&plain).0.unwrap();
    apps.add(&plain);
    let again = apps.plan(&plain).0.unwrap();
    let changed = apps.add(&toolchain(Some(&["desk"]), None));

    assert_eq!(
        first.steps,
        [switch(Verb::Install, "toolchain: base, private")]
    );
    assert_eq!(
        again.steps,
        [switch(Verb::Check, "toolchain: base, private (unchanged)")]
    );
    let [record, change] = changed.plan.steps.as_slice() else {
        panic!("{:?}", changed.plan.steps);
    };
    assert_eq!(
        *record,
        row(Account::OnePassword, Verb::Record, "server: orchard", None)
    );
    assert_eq!(
        (change.account, change.verb),
        (Account::Server, Verb::Change)
    );
    let (from, to) = change
        .target
        .strip_prefix("toolchain: base, private, desk (")
        .and_then(|ids| ids.strip_suffix(')'))
        .and_then(|ids| ids.split_once(" → "))
        .unwrap_or_else(|| panic!("{}", change.target));
    let short_id = |id: &str| id.len() == 8 && id.bytes().all(|b| b.is_ascii_hexdigit());
    assert!(
        short_id(from) && short_id(to) && from != to,
        "{}",
        change.target
    );
}

#[test]
fn a_run_records_the_lists_then_switches_as_admin_to_the_tree_with_their_values() {
    let apps = Apps::new();

    let went = apps.add(&toolchain(
        Some(&["desk"]),
        Some(&["jq", "python3Packages.numpy"]),
    ));

    assert_eq!(went.ended.unwrap(), Ending::Done);
    let record = apps.record();
    assert_eq!(record.profiles, profiles(&["desk"]));
    assert_eq!(record.packages, packages(&["jq", "python3Packages.numpy"]));
    let edit = went.calls.iter().position(|c| c == "op edit").unwrap();
    let switched = went
        .calls
        .iter()
        .position(|c| c == "ssh toolchain")
        .unwrap();
    assert!(edit < switched, "{:?}", went.calls);
    let tar = apps.sent("toolchain");
    // An entry's name sits NUL-padded in its header; the tree's scripts also name the file.
    assert_eq!(tar.matches("machine/values.json\0").count(), 1);
    let values = values_in(&tar);
    assert_eq!(
        values,
        r#"{"version":1,"user":"admin","home":"/home/admin","profiles":["base","private","desk"],"packages":["jq","python3Packages.numpy"],"identity":null,"private":null}"#
    );
    assert_eq!(
        apps.world.recorded("marker"),
        format!(
            "{}\n{}\n",
            toolchain_tree::name().as_str(),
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
        let record = apps.record();
        assert_eq!(record.profiles, profiles(kept), "{case}");
        assert_eq!(record.packages, packages(kept_packages), "{case}");
        let sent = went
            .calls
            .iter()
            .any(|c| c == "ssh toolchain" || c == "op edit");
        assert_eq!(sent, switched, "{case}: {:?}", went.calls);
    }
}

#[test]
fn a_switch_that_fails_says_why_and_leaves_the_lists_recorded() {
    let hint = r#"the record of orchard holds the packages jq, and a name the server does not know fails the switch: give the right ones with drydock toolchain orchard --package <name>, or edit "packages" in the section "machine" of the item "server orchard""#;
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
        let titles = apps.world.vault_titles();
        for note in notes(&went.events) {
            for named in note.split(r#"item ""#).skip(1) {
                let title = &named[..named.find('"').unwrap()];
                assert!(
                    titles.iter().any(|t| t == title),
                    "{case}: no item {title:?} in {titles:?}"
                );
            }
        }
        assert_eq!(what_failed(&went.events), message, "{case}");
        assert_eq!(apps.record().profiles, profiles(&["desk"]), "{case}");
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
fn a_run_ends_at_a_stop_or_a_failed_record_and_switches_nothing_after_it() {
    for (case, stop, fault, ending, recorded) in [
        ("a stop before the record", 0, false, Ending::Stopped, false),
        ("a stop after the record", 1, false, Ending::Stopped, true),
        (
            "a record that fails",
            usize::MAX,
            true,
            Ending::Failed,
            false,
        ),
    ] {
        let apps = Apps::new();
        if fault {
            apps.fails(Fault::EntryWrite);
        }

        let went = apps.go(&toolchain(Some(&["desk"]), None), &stop_from(stop));

        assert_eq!(went.ended.unwrap(), ending, "{case}");
        assert_eq!(
            apps.record().profiles == profiles(&["desk"]),
            recorded,
            "{case}"
        );
        assert!(!went.calls.iter().any(|c| c == "ssh toolchain"), "{case}");
    }
}

#[test]
fn a_run_whose_marker_changed_since_its_plan_is_refused_and_sends_nothing() {
    let apps = Apps::new();
    let action = toolchain(None, None);
    let engine = apps.engine();
    let plan = engine.plan(&action).unwrap();
    apps.world.set("marker", "another switch\n");

    let ran = engine.run(&action, &plan, &mut |_| (), &|| false);

    assert_eq!(
        ran.unwrap_err().message,
        "the plan changed since it was shown; nothing was done: open it again"
    );
    assert!(!apps.calls().iter().any(|c| c == "ssh toolchain"));
}

#[test]
fn a_marker_the_server_fails_to_give_fails_the_plan() {
    let apps = Apps::new();
    apps.ssh_call_fails("marker", 1, "cat: permission denied\n");

    let refused = apps.plan(&toolchain(None, None)).0.unwrap_err();

    assert!(
        refused
            .message
            .starts_with("the toolchain marker could not be read")
            && refused.message.contains("permission denied"),
        "{}",
        refused.message
    );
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
    assert_eq!(apps.record().profiles, profiles(&["desk"]));
    assert!(went.calls.iter().any(|c| c == "ssh toolchain"));
}

#[test]
fn identity_without_an_item_personal_plans_only_making_it_empty_and_touches_no_server() {
    let fill_in = r#"fill in "name" and "email" in the section "git" of the item "personal""#;
    let made = || made_without_personal().0;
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
        let calls = world.recorded("install-calls");
        let first = world.engine().plan(&action).unwrap();

        let ran = world.go_with(&action, &|| false);

        assert_eq!(ran.plan, first, "{case}: a plan writes nothing");
        assert_eq!(
            ran.plan.steps,
            [row(Account::OnePassword, Verb::Create, PERSONAL, None)],
            "{case}"
        );
        assert_eq!(ran.ending, Ending::Stopped, "{case}");
        assert_eq!(
            notes(&ran.events),
            [format!("{fill_in}, then run the same command again")],
            "{case}"
        );
        assert_eq!(world.recorded("install-calls"), calls, "{case}");
        assert_eq!(
            world.engine().plan(&action).unwrap_err().message,
            format!("the profile identity needs its name and email: {fill_in} and run again"),
            "{case}"
        );
    }
}

#[test]
fn a_personal_plan_whose_item_was_made_since_is_refused() {
    let (world, action) = made_without_personal();
    let engine = world.engine();
    let plan = engine.plan(&action).unwrap();
    world.store().make_personal().unwrap();

    let ran = engine.run(&action, &plan, &mut |_| (), &|| false);

    assert_eq!(
        ran.unwrap_err().message,
        "the plan changed since it was shown; nothing was done: open it again"
    );
}

#[test]
fn a_stop_before_the_personal_row_makes_no_item() {
    let (world, action) = made_without_personal();

    let ran = world.go_with(&action, &|| true);

    assert_eq!(ran.ending, Ending::Stopped);
    assert_eq!(
        world.engine().plan(&action).unwrap().steps,
        [row(Account::OnePassword, Verb::Create, PERSONAL, None)]
    );
}

#[test]
fn a_mistyped_item_personal_refuses_only_a_toolchain_with_identity() {
    let apps = Apps::new();
    apps.world.by_hand(&personal_by_hand(&[
        "git.name[text]=Test One",
        "git.email[text]=test1.example.com",
    ]));

    let plain = apps.plan(&toolchain(None, None)).0;
    let identity = apps.plan(&toolchain(Some(&["identity"]), None)).0;

    assert!(plain.is_ok(), "{plain:?}");
    assert_eq!(
        identity.unwrap_err().message,
        "the item personal cannot be read: the field email of git is not valid; the profile identity reads it: correct the field in 1Password and run again"
    );
}

#[test]
fn identity_gives_the_switch_the_name_and_the_email_of_the_item_personal_and_never_its_signing_key()
{
    for key in [
        "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAITest test1",
        "AAAAC3Nza mistyped",
    ] {
        let apps = Apps::new();
        let key = format!("git.signing key[text]={key}");
        apps.world.by_hand(&personal_by_hand(&[
            "git.name[text]=Test One",
            "git.email[text]=test1@example.com",
            &key,
        ]));

        let went = apps.add(&toolchain(Some(&["identity"]), None));

        assert_eq!(went.ended.unwrap(), Ending::Done, "{key}");
        assert!(
            values_in(&apps.sent("toolchain")).contains(
                r#""identity":{"name":"Test One","email":"test1@example.com","signing_key":null}"#
            ),
            "{key}"
        );
    }
}

#[test]
fn a_new_server_records_its_lists_and_switches_its_toolchain_before_the_record() {
    let world = World::in_memory();

    let ran = world.go_with(&new_with(Some(&["desk"]), Some(&["jq"])), &|| false);

    assert_eq!(ran.ending, Ending::Done);
    let rows = &ran.plan.steps;
    assert_eq!(
        rows[rows.len() - 2],
        switch(Verb::Install, "toolchain: base, private, desk")
    );
    let record = world.row().unwrap().record;
    assert_eq!(record.profiles, profiles(&["desk"]));
    assert_eq!(record.packages, packages(&["jq"]));
    assert!(
        world
            .recorded("install-calls")
            .ends_with("marker\ntoolchain\n"),
        "{}",
        world.recorded("install-calls")
    );
}

#[test]
fn a_new_run_again_on_a_server_that_holds_a_toolchain_leaves_it_as_it_is() {
    for (case, held) in [
        ("the toolchain it would switch to", None),
        ("another, an older drydock's", Some("another switch\n")),
    ] {
        let world = World::in_memory();
        world.go(&|| false);
        if let Some(marker) = held {
            world.set("marker", marker);
        }
        let marker = world.recorded("marker");

        let again = world.go(&|| false);

        assert_eq!(again.ending, Ending::Done, "{case}");
        let rows = &again.plan.steps;
        assert_eq!(
            rows[rows.len() - 2],
            switch(
                Verb::Install,
                "toolchain: base, private (left as it is if the server holds one: drydock toolchain orchard changes it)"
            ),
            "{case}"
        );
        let calls = world.recorded("install-calls");
        assert_eq!(calls.matches("toolchain").count(), 1, "{case}: {calls}");
        assert_eq!(world.recorded("marker"), marker, "{case}");
    }
}

#[test]
fn a_new_on_a_made_server_is_refused_only_when_its_lists_differ() {
    for (case, action, said) in [
        (
            "profiles",
            new_with(Some(&["desk"]), None),
            Some(
                "orchard is already made with profiles base, private: change them with drydock toolchain orchard",
            ),
        ),
        (
            "packages",
            new_with(None, Some(&["jq"])),
            Some(
                "orchard is already made with packages none: change them with drydock toolchain orchard",
            ),
        ),
        (
            "every server's profiles",
            new_with(Some(&["base", "private"]), Some(&[])),
            None,
        ),
    ] {
        let world = World::in_memory();
        world.go(&|| false);

        let planned = world.engine().plan(&action);

        assert_eq!(
            planned.err().map(|e| e.message),
            said.map(str::to_owned),
            "{case}"
        );
    }
}

#[test]
fn a_new_run_again_before_the_server_was_reached_takes_the_lists_it_is_given() {
    let world = World::in_memory();
    world.go_asking_during(1);
    assert!(world.row().is_some_and(|r| r.record.host_key.is_none()));

    let ran = world.go_with(&new_with(Some(&["desk"]), Some(&["jq"])), &|| false);

    assert_eq!(ran.ending, Ending::Done);
    let record = world.row().unwrap().record;
    assert_eq!(
        (record.profiles, record.packages),
        (profiles(&["desk"]), packages(&["jq"]))
    );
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
            && said.ends_with(
                "; run drydock toolchain orchard or the same server new again to finish it"
            ),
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
