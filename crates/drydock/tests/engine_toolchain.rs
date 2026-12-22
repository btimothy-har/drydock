//! `drydock toolchain` on a made server, and the toolchain row of `server new`: the plan read from
//! the server's marker, the switch with the tree and its values, the record's lists, and the item
//! `personal` the profile `identity` reads. Stand-ins for `op`, `tofu`, `ssh` and `curl`.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Fault, row, stop_from};
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Step, Verb};
use drydock::toolchain_tree;
use drydock_core::sha256::sha256_hex;
use drydock_core::types::{Package, Profile};
use engine_rig::destroy::destroy_orchard;
use engine_rig::{World, orchard_name, story, what_failed};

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

fn short(marker: &str) -> String {
    sha256_hex(marker.as_bytes())[..8].to_owned()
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
    let before = apps.world.recorded("marker");
    let again = apps.plan(&plain).0.unwrap();
    let changed = apps.add(&toolchain(Some(&["desk"]), None));
    let after = apps.world.recorded("marker");

    assert_eq!(
        first.steps,
        [switch(Verb::Install, "toolchain: base, private")]
    );
    assert_eq!(
        again.steps,
        [switch(Verb::Check, "toolchain: base, private (unchanged)")]
    );
    assert_ne!(before, after);
    assert_eq!(
        changed.plan.steps,
        [
            row(Account::OnePassword, Verb::Record, "server: orchard", None),
            switch(
                Verb::Change,
                &format!(
                    "toolchain: base, private, desk ({} → {})",
                    short(&before),
                    short(&after)
                )
            ),
        ]
    );
}

#[test]
fn a_run_records_the_lists_then_switches_as_admin_to_the_tree_with_their_values() {
    let apps = Apps::new();

    let went = apps.add(&toolchain(
        Some(&["desk", "base", "desk"]),
        Some(&["jq", "python3Packages.numpy", "jq"]),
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
fn a_run_of_an_unchanged_toolchain_sends_the_server_nothing() {
    let apps = Apps::new();
    apps.add(&toolchain(None, None));

    let went = apps.add(&toolchain(None, None));

    assert_eq!(went.ended.unwrap(), Ending::Done);
    assert!(
        !went
            .calls
            .iter()
            .any(|c| c == "ssh toolchain" || c == "op edit"),
        "{:?}",
        went.calls
    );
}

#[test]
fn a_switch_that_fails_says_why_and_leaves_the_lists_recorded() {
    for (case, status, said, message) in [
        (
            "a failed switch",
            1,
            "error: builder failed\n",
            "the toolchain switch on the server failed",
        ),
        (
            "another switch running",
            99,
            "",
            "another run on the server is still working",
        ),
    ] {
        let apps = Apps::new();
        apps.ssh_call_fails("toolchain", status, said);

        let went = apps.add(&toolchain(Some(&["desk"]), None));

        assert_eq!(went.ended.unwrap(), Ending::Failed, "{case}");
        let failure = what_failed(&went.events);
        assert!(failure.starts_with(message), "{case}: {failure}");
        assert!(failure.contains(said.trim()), "{case}: {failure}");
        assert_eq!(apps.record().profiles, profiles(&["desk"]), "{case}");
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

    assert!(ran.is_err());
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
fn identity_without_a_name_and_an_email_ends_the_plan_before_the_server_is_asked() {
    let stop = |made: &str| {
        format!(
            r#"the profile identity needs "name" and "email" in the item "personal"{made}: fill them in and run again"#
        )
    };
    let apps = Apps::new();
    let identity = toolchain(Some(&["identity"]), None);

    let (first, first_calls) = apps.plan(&identity);
    let (again, again_calls) = apps.plan(&identity);

    assert_eq!(first.unwrap_err().message, stop(" (made empty now)"));
    assert_eq!(again.unwrap_err().message, stop(""));
    assert_eq!(
        apps.world
            .vault_titles()
            .iter()
            .filter(|t| *t == "personal")
            .count(),
        1
    );
    let asked = [first_calls, again_calls].concat();
    assert!(!asked.iter().any(|c| c.starts_with("ssh")), "{asked:?}");
}

#[test]
fn identity_gives_the_switch_the_name_and_the_email_of_the_item_personal() {
    let apps = Apps::new();
    apps.world.by_hand(&[
        "item",
        "create",
        "--category",
        "secure note",
        "--title",
        "personal",
        "--tags",
        "drydock",
        "--vault",
        "drydock",
        "git.name[text]=Test One",
        "git.email[text]=test1@example.com",
    ]);

    let went = apps.add(&toolchain(Some(&["identity"]), None));

    assert_eq!(went.ended.unwrap(), Ending::Done);
    assert!(values_in(&apps.sent("toolchain")).contains(
        r#""identity":{"name":"Test One","email":"test1@example.com","signing_key":null}"#
    ));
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
fn a_new_run_again_on_a_server_that_holds_its_toolchain_sends_no_tar() {
    let world = World::in_memory();
    world.go(&|| false);

    let again = world.go(&|| false);

    assert_eq!(again.ending, Ending::Done);
    let calls = world.recorded("install-calls");
    assert_eq!(calls.matches("toolchain").count(), 1, "{calls}");
    assert!(calls.ends_with("marker\n"), "{calls}");
}

#[test]
fn a_new_with_other_lists_than_a_made_servers_is_refused() {
    for (case, action, said) in [
        (
            "profiles",
            new_with(Some(&["desk"]), None),
            "orchard is already made with profiles base, private: change them with drydock toolchain orchard",
        ),
        (
            "packages",
            new_with(None, Some(&["jq"])),
            "orchard is already made with packages none: change them with drydock toolchain orchard",
        ),
    ] {
        let world = World::in_memory();
        world.go(&|| false);

        let refused = world.engine().plan(&action).unwrap_err();

        assert_eq!(refused.message, said, "{case}");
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
            && said.ends_with(
                "; run drydock toolchain orchard or the same server new again to finish it"
            ),
        "{said}"
    );
    assert!(world.row().unwrap().record.host_key.is_some());
    let world = world.ready_to_destroy();
    assert!(world.engine().plan(&destroy_orchard()).is_ok());
}
