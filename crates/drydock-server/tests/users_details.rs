//! The smaller promises of the users phase: the modes of what it writes, the order of its lines,
//! what an update leaves alone, and the edges of the password file.

mod common;

use std::fs;
use std::os::unix::fs::MetadataExt;

use common::world::{
    COMMIT_1, VAULT, World, folder, key, shown, sshd_step, tools_step, user_step, vault_step,
};
use serde_json::{Value, json};

fn applied(apps: &[&str]) -> World {
    let world = World::new();
    go(&world, apps);
    world
}

fn go(world: &World, apps: &[&str]) -> Vec<String> {
    world.desired(apps);
    let plan = world.plan("users").unwrap();
    world.apply("users").unwrap();
    plan
}

fn calls_of(world: &World, program: &str) -> Vec<String> {
    world
        .calls()
        .into_iter()
        .filter(|c| c.starts_with(program))
        .collect()
}

type Edit = fn(&mut Value);

#[test]
fn the_files_drydock_writes_are_readable_by_all_and_the_key_folder_is_open_to_sshd() {
    let world = applied(&["alpha"]);

    for (path, mode) in [
        ("etc/tmpfiles.d/drydock.conf", 0o644),
        ("etc/ssh/sshd_config.d/10-drydock.conf", 0o644),
        ("etc/containers/registries.conf", 0o644),
        ("etc/containers/policy.json", 0o644),
        ("etc/environment.d/10-drydock.conf", 0o644),
        ("etc/ssh/drydock-keys", 0o755),
    ] {
        let found = fs::metadata(world.root.join(path)).unwrap().mode() & 0o777;
        assert_eq!(found, mode, "{path}");
    }
}

#[test]
fn a_change_of_the_secrets_item_alone_or_of_the_routes_alone_is_an_update_that_touches_no_account()
{
    let rows: [(&str, Edit); 2] = [
        ("the secrets item", |v| {
            v["apps"]["alpha"]["secrets_item"] = "app-alpha-1".into();
        }),
        ("the routes", |v| {
            v["apps"]["alpha"]["private"] = json!("x");
        }),
    ];
    for (case, edit) in rows {
        let world = applied(&["alpha"]);
        let mut request = world.request();
        edit(&mut request);
        world.set_request(&request);
        world.clear_calls();

        assert_eq!(
            world.plan("users").unwrap(),
            [user_step("alpha", "changed")],
            "{case}"
        );
        world.apply("users").unwrap();

        assert!(calls_of(&world, "usermod").is_empty(), "{case}");
        assert!(calls_of(&world, "loginctl").is_empty(), "{case}");
        assert!(world.plan("users").unwrap().is_empty(), "{case}");
    }
}

#[test]
fn a_port_change_is_a_user_step_only_for_an_app_with_a_private_route() {
    let world = applied(&["alpha"]);
    let mut request = world.request();
    request["apps"]["alpha"]["port"] = 18090.into();
    world.set_request(&request);
    let without_route = world.plan("users").unwrap();
    request["apps"]["alpha"]["private"] = "x".into();
    world.set_request(&request);
    world.apply("users").unwrap();
    request["apps"]["alpha"]["port"] = 18091.into();
    world.set_request(&request);

    assert_eq!(without_route, Vec::<String>::new());
    assert_eq!(
        world.plan("users").unwrap(),
        [user_step("alpha", "changed")]
    );
}

#[test]
fn an_app_without_a_secrets_item_is_recorded_without_one_and_a_title_sent_later_is_an_update() {
    let world = World::new();
    world.desired(&["alpha"]);
    let mut request = world.request();
    request["apps"]["alpha"]["secrets_item"] = Value::Null;
    world.set_request(&request);
    world.apply("users").unwrap();
    assert_eq!(
        world.state_json()["apps"]["alpha"]["secrets_item"],
        Value::Null
    );

    request["apps"]["alpha"]["secrets_item"] = "app-alpha".into();
    world.set_request(&request);

    assert_eq!(
        world.plan("users").unwrap(),
        [user_step("alpha", "changed"), folder("alpha")]
    );
    assert_eq!(
        world.apply("users").unwrap(),
        [user_step("alpha", "changed"), folder("alpha")]
    );
    assert_eq!(
        world.state_json()["apps"]["alpha"]["secrets_item"],
        "app-alpha"
    );
    let tmpfiles = fs::read_to_string(world.root.join("etc/tmpfiles.d/drydock.conf")).unwrap();
    assert!(
        tmpfiles.contains("d /run/drydock/secrets/app-alpha 0750 drydock app-alpha -\n"),
        "{tmpfiles}"
    );
}

#[test]
fn an_app_without_a_secrets_item_gets_no_secrets_folder_step_and_no_tmpfiles_line() {
    let world = World::new();
    world.desired(&["alpha"]);
    let mut request = world.request();
    request["apps"]["alpha"]["secrets_item"] = Value::Null;
    world.set_request(&request);

    let planned = world.plan("users").unwrap();
    let applied = world.apply("users").unwrap();

    let tmpfiles = fs::read_to_string(world.root.join("etc/tmpfiles.d/drydock.conf")).unwrap();
    assert_eq!(
        (
            planned.contains(&folder("alpha")),
            applied.contains(&folder("alpha"))
        ),
        (false, false)
    );
    assert_eq!(
        tmpfiles,
        "d /run/drydock 0755 root root -\nd /run/drydock/secrets 0755 root root -\n"
    );
}

#[test]
fn an_app_that_loses_its_secrets_item_is_an_update_with_no_folder_step_and_its_tmpfiles_line_goes()
{
    let world = applied(&["alpha"]);
    let mut request = world.request();
    request["apps"]["alpha"]["secrets_item"] = Value::Null;
    world.set_request(&request);

    assert_eq!(
        world.plan("users").unwrap(),
        [user_step("alpha", "changed")]
    );
    world.apply("users").unwrap();
    let tmpfiles = fs::read_to_string(world.root.join("etc/tmpfiles.d/drydock.conf")).unwrap();
    assert!(!tmpfiles.contains("app-alpha"), "{tmpfiles}");
}

#[test]
fn a_server_with_an_app_and_no_vault_is_made_with_no_vault_step_and_records_none() {
    let world = World::new();
    world.desired(&["alpha"]);
    let mut request = world.request();
    request["vault"] = Value::Null;
    request["apps"]["alpha"]["secrets_item"] = Value::Null;
    world.set_request(&request);

    let steps = world.apply("users").unwrap();

    assert_eq!(
        steps,
        [
            tools_step(),
            sshd_step(),
            user_step("alpha", "created"),
            key("alpha"),
        ]
    );
    assert_eq!(world.state_json()["vault"], Value::Null);
}

#[test]
fn a_different_vault_is_planned_and_recorded() {
    let world = applied(&["alpha"]);
    let mut request = world.request();
    request["vault"] = "srv-other".into();
    world.set_request(&request);

    assert_eq!(world.plan("users").unwrap(), [vault_step()]);
    world.apply("users").unwrap();

    assert_eq!(world.state_json()["vault"], "srv-other");
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_request_without_a_vault_leaves_the_vault_of_the_state_and_prints_no_vault_line() {
    let world = applied(&["alpha"]);
    let mut request = world.request();
    request["vault"] = Value::Null;
    world.set_request(&request);

    assert_eq!(world.plan("users").unwrap(), Vec::<String>::new());
    world.apply("users").unwrap();

    assert_eq!(world.state_json()["vault"], VAULT);
}

#[test]
fn a_request_without_a_vault_on_a_fresh_server_plans_no_vault_line_and_records_none() {
    let world = World::new();
    let mut request = world.request();
    request["vault"] = Value::Null;
    world.set_request(&request);

    assert_eq!(world.plan("users").unwrap(), [tools_step(), sshd_step()]);
    world.apply("users").unwrap();

    assert_eq!(world.state_json()["vault"], Value::Null);
}

#[test]
fn a_retired_app_whose_account_is_already_gone_is_retired_without_touching_an_account() {
    let world = applied(&["alpha", "hearth"]);
    let passwd = fs::read_to_string(world.paths.passwd()).unwrap();
    let kept: String = passwd
        .lines()
        .filter(|l| !l.starts_with("app-hearth:"))
        .map(|l| format!("{l}\n"))
        .collect();
    fs::write(world.paths.passwd(), kept).unwrap();
    world.clear_calls();

    go(&world, &["alpha"]);

    assert!(calls_of(&world, "usermod").is_empty());
    assert_eq!(world.state_json()["apps"]["hearth"]["retired"], true);
}

#[test]
fn creating_and_restoring_an_app_enable_its_linger_and_retiring_it_disables_it() {
    let world = applied(&["alpha", "hearth"]);
    assert!(
        calls_of(&world, "loginctl").contains(&"loginctl [enable-linger] [app-hearth]".to_owned())
    );

    world.clear_calls();
    go(&world, &["alpha"]);
    assert!(
        calls_of(&world, "loginctl").contains(&"loginctl [disable-linger] [app-hearth]".to_owned())
    );

    world.clear_calls();
    go(&world, &["alpha", "hearth"]);
    assert!(
        calls_of(&world, "loginctl").contains(&"loginctl [enable-linger] [app-hearth]".to_owned())
    );
}

#[test]
fn a_missing_nix_does_not_stop_an_apply_when_no_tools_are_due() {
    let world = applied(&["alpha"]);
    fs::remove_file(world.paths.nix_bin()).unwrap();
    let before = world.snapshot();

    assert_eq!(world.apply("users").unwrap(), Vec::<String>::new());

    assert_eq!(world.snapshot(), before);
}

#[test]
fn sshd_is_reloaded_when_its_file_changes_and_not_otherwise() {
    let world = World::new();
    world.desired(&["alpha"]);

    world.apply("users").unwrap();
    assert!(
        world
            .calls()
            .contains(&"systemctl [reload] [ssh]".to_owned())
    );

    world.clear_calls();
    world.apply("users").unwrap();
    assert!(calls_of(&world, "systemctl").is_empty());
}

#[test]
fn the_tools_are_built_from_the_staged_tree_by_flake_attribute() {
    let world = applied(&["alpha"]);
    let tree = world.stage.join("tree").display().to_string();
    let profile = world.paths.app_profile().display().to_string();

    assert_eq!(
        calls_of(&world, "nix"),
        [
            format!("nix [build] [--profile] [{profile}] [path:{tree}#drydock-app]"),
            format!("nix [build] [--no-link] [--print-out-paths] [path:{tree}#drydock-containers]"),
        ]
    );
}

#[test]
fn the_tools_write_the_apparmor_profile_for_nixs_podman_and_load_it() {
    let world = applied(&["alpha"]);
    let path = world.paths.apparmor_profile();

    assert_eq!(
        fs::read_to_string(&path).unwrap(),
        "abi <abi/5.0>,\n\
         include <tunables/global>\n\
         profile drydock-podman /nix/store/*-podman-*/bin/{podman,.podman-wrapped} flags=(unconfined) {\n\
         \x20 userns,\n\
         \x20 @{exec_path} mr,\n\
         }\n"
    );
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o644);
    assert_eq!(
        calls_of(&world, "apparmor_parser"),
        [format!("apparmor_parser [-r] [{}]", path.display())]
    );
}

#[test]
fn a_profile_that_is_there_is_not_loaded_again() {
    let world = applied(&["alpha"]);
    world.clear_calls();

    assert_eq!(world.apply("users").unwrap(), Vec::<String>::new());

    assert!(calls_of(&world, "apparmor_parser").is_empty());
}

#[test]
fn without_apparmor_the_tools_say_so_in_a_note_in_plan_and_apply_and_write_and_load_nothing() {
    let world = World::new();
    fs::remove_dir(world.paths.apparmor_dir()).unwrap();
    world.desired(&["alpha"]);
    let note = "no AppArmor here (no /etc/apparmor.d), so no profile for podman is written";

    let planned = world.report(&["users"], false);
    let applied = world.report(&["users"], true);

    assert_eq!(planned.notes, [note]);
    assert_eq!(
        shown(&applied),
        [
            tools_step(),
            sshd_step(),
            vault_step(),
            user_step("alpha", "created"),
            key("alpha"),
            folder("alpha"),
            note.to_owned()
        ]
    );
    assert!(!world.paths.apparmor_dir().exists());
    assert!(calls_of(&world, "apparmor_parser").is_empty());
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_profile_that_did_not_load_stops_the_apply_naming_the_tools_and_is_not_kept() {
    let world = World::new();
    world.desired(&["alpha"]);
    world.fail("apparmor_parser");

    let error = world.apply("users").unwrap_err();

    assert_eq!(
        error.message,
        "tools: apparmor_parser could not load drydock-podman"
    );
    assert!(!world.paths.apparmor_profile().exists());
    fs::remove_file(world.standins.dir.join("fail-apparmor_parser")).unwrap();
    assert_eq!(world.plan("users").unwrap()[0], tools_step());
}

#[test]
fn lines_of_the_password_file_that_are_not_accounts_and_group_ids_there_hold_no_number() {
    let world = World::new();
    // The low account's group id is the number of `n`: only user ids hold a number.
    for line in [
        "low:x:1000:21757::/home/low:/bin/sh",
        "nobody:x:65534:65534::/nonexistent:/usr/sbin/nologin",
        "odd:x:abc:5::/:/bin/sh",
        "short",
    ] {
        world.add_passwd_line(line);
    }
    world.desired(&["n"]);

    let plan = world.plan("users").unwrap();

    assert!(plan.contains(&user_step("n", "created")), "{plan:?}");
}

#[test]
fn unknown_accounts_are_named_in_name_order_whatever_order_the_password_file_has() {
    let world = applied(&["zulu"]);
    go(&world, &["zulu", "alpha", "hearth"]);
    fs::remove_file(world.state_file()).unwrap();
    world.desired(&["n"]);

    let unknown = world.report(&["users"], false).notes;

    let note = "an account drydock has no record of; left alone";
    assert_eq!(
        unknown,
        [
            format!("unknown app-alpha: {note}"),
            format!("unknown app-hearth: {note}"),
            format!("unknown app-zulu: {note}"),
        ]
    );
}

#[test]
fn a_failed_build_keeps_the_old_commit_in_the_state_so_the_next_apply_builds_again() {
    let world = applied(&["alpha"]);
    world.commit(&"2".repeat(40));
    world.fail_nix_building("drydock-app");

    assert!(world.apply("users").is_err());

    assert_eq!(world.state_json()["drydock_commit"], COMMIT_1);
    fs::remove_file(world.standins.dir.join("fail-nix-drydock-app")).unwrap();
    assert_eq!(world.plan("users").unwrap(), [tools_step()]);
}

#[test]
fn an_account_made_just_before_a_crash_gets_its_sub_ids_when_it_is_adopted() {
    let world = applied(&["alpha"]);
    fs::remove_file(world.state_file()).unwrap();
    for file in ["etc/subuid", "etc/subgid"] {
        fs::write(world.root.join(file), "").unwrap();
    }

    assert_eq!(
        world.plan("users").unwrap(),
        [tools_step(), vault_step(), user_step("alpha", "changed")]
    );
    world.apply("users").unwrap();

    for file in ["etc/subuid", "etc/subgid"] {
        assert_eq!(
            fs::read_to_string(world.root.join(file)).unwrap(),
            "app-alpha:2737357312:65536\n",
            "{file}"
        );
    }
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_staged_commit_that_is_not_a_commit_stops_the_apply_naming_the_file() {
    let world = World::new();
    world.desired(&["alpha"]);
    fs::write(world.stage.join("COMMIT"), "nonsense\n").unwrap();

    let error = world.apply("users").unwrap_err();

    let file = world.stage.join("COMMIT").display().to_string();
    assert!(error.message.starts_with(&format!("{file}: ")), "{error}");
}
