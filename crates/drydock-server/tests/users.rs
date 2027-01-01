//! The users phase: apps as Unix accounts with keys and secrets folders, in a scratch root
//! with stand-in programs.

mod common;

use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};

use common::world::{
    COMMIT_1, KEY_A, KEY_H, World, app_manager, environment, folder, key, outcome, sshd_step,
    tools_step, uid, user_step,
};
use serde_json::json;

fn first_apply() -> Vec<String> {
    vec![
        tools_step(),
        sshd_step(),
        user_step("alpha", "created"),
        app_manager("alpha"),
        key("alpha"),
        folder("alpha"),
        user_step("hearth", "created"),
        app_manager("hearth"),
        key("hearth"),
        folder("hearth"),
    ]
}

fn applied(apps: &[&str]) -> World {
    let world = World::new();
    go(&world, apps);
    world
}

/// Applies for the named apps; returns the lines the plan had before.
fn go(world: &World, apps: &[&str]) -> Vec<String> {
    world.desired(apps);
    let plan = world.plan("users").unwrap();
    world.apply("users").unwrap();
    plan
}

/// What a first apply's reload of the user managers leaves in the journal.
const ENVIRONMENT_RELOADED: &str = "starting environment-reload\ndone environment-reload\n";

type Damage = Box<dyn Fn(&World)>;

fn journal(world: &World) -> Option<String> {
    fs::read_to_string(world.paths.journal()).ok()
}

fn calls_of(world: &World, program: &str) -> Vec<String> {
    world
        .calls()
        .into_iter()
        .filter(|c| c.starts_with(program))
        .collect()
}

fn read(world: &World, path: &str) -> String {
    fs::read_to_string(world.root.join(path)).unwrap()
}

fn mode(world: &World, path: &str) -> u32 {
    fs::metadata(world.root.join(path)).unwrap().mode() & 0o777
}

#[test]
fn a_fresh_server_plans_the_tools_the_sshd_file_and_each_app_in_name_order() {
    let world = World::new();
    world.desired(&["hearth", "alpha"]);

    assert_eq!(world.plan("users").unwrap(), first_apply());
}

#[test]
fn the_steps_come_in_the_order_tools_sshd_retirements_then_each_wanted_app() {
    let world = applied(&["zulu", "hearth"]);
    world.commit(&"2".repeat(40));
    fs::write(world.paths.sshd_dropin(), "").unwrap();
    world.desired(&["alpha"]);

    assert_eq!(
        world.plan("users").unwrap(),
        [
            tools_step(),
            sshd_step(),
            user_step("hearth", "removed"),
            user_step("zulu", "removed"),
            user_step("alpha", "created"),
            app_manager("alpha"),
            key("alpha"),
            folder("alpha"),
        ]
    );
}

#[test]
fn applying_does_the_steps_it_planned_and_leaves_none_to_plan() {
    let world = World::new();
    world.desired(&["alpha", "hearth"]);

    assert_eq!(world.apply("users").unwrap(), first_apply());

    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_plan_run_by_an_ordinary_user_lists_what_apply_would_do_runs_no_program_and_changes_nothing() {
    let world = World::new();
    world.desired(&["alpha", "hearth"]);
    world.run_as(995);
    let before = world.snapshot();

    assert_eq!(world.plan("users").unwrap(), first_apply());

    assert_eq!(world.snapshot(), before);
    assert!(world.calls().is_empty());
    world.run_as(0);
    world.apply("users").unwrap();
    world.run_as(995);
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn every_apply_runs_tmpfiles_so_a_secrets_folder_gone_after_a_reboot_comes_back_quietly() {
    let world = applied(&["alpha", "hearth"]);
    world.clear_calls();

    assert_eq!(world.apply("users").unwrap(), Vec::<String>::new());
    assert_eq!(
        calls_of(&world, "systemd-tmpfiles"),
        [format!(
            "systemd-tmpfiles [--create] [{}]",
            world.paths.tmpfiles().display()
        )]
    );
}

#[test]
fn root_opens_nothing_inside_an_apps_home() {
    let world = applied(&["alpha", "hearth"]);
    let homes = ["home/app-alpha", "home/app-hearth"].map(|h| world.root.join(h));
    let lock = |mode: u32| {
        for home in &homes {
            fs::set_permissions(home, fs::Permissions::from_mode(mode)).unwrap();
        }
    };
    lock(0o000);
    let converged = go(&world, &["alpha", "hearth"]);
    let retire = go(&world, &["alpha"]);
    let restore = go(&world, &["alpha", "hearth"]);
    let mut request = world.request();
    request["apps"]["alpha"]["login_key"] = KEY_H.into();
    world.set_request(&request);
    let key_change = world.plan("users").unwrap();
    world.apply("users").unwrap();
    fs::remove_file(world.state_file()).unwrap();
    let adopt = world.plan("users").unwrap();
    world.apply("users").unwrap();
    lock(0o755);

    assert_eq!(converged, Vec::<String>::new());
    assert_eq!(retire, [user_step("hearth", "removed")]);
    assert_eq!(
        restore,
        [
            user_step("hearth", "changed"),
            app_manager("hearth"),
            key("hearth"),
            folder("hearth")
        ]
    );
    assert_eq!(key_change, [key("alpha")]);
    assert_eq!(
        adopt,
        [
            tools_step(),
            user_step("alpha", "changed"),
            user_step("hearth", "changed")
        ]
    );
}

#[test]
fn a_first_apply_creates_each_account_with_a_private_home_and_the_uid_its_name_gives() {
    let world = applied(&["alpha", "hearth"]);
    let new_account = |app: &str| {
        format!(
            "useradd [-u] [{}] [-m] [-K] [HOME_MODE=0700] [-K] [SUB_UID_COUNT=0] \
             [-K] [SUB_GID_COUNT=0] [-s] [/bin/bash] [app-{app}]",
            uid(app)
        )
    };

    assert_eq!(
        calls_of(&world, "useradd"),
        [new_account("alpha"), new_account("hearth")]
    );
    assert!(
        world
            .calls()
            .contains(&"loginctl [enable-linger] [app-alpha]".to_owned())
    );
}

#[test]
fn a_first_apply_writes_a_root_owned_key_file_with_restrict_and_the_key_for_each_app() {
    let world = applied(&["alpha", "hearth"]);

    assert_eq!(
        read(&world, "etc/ssh/drydock-keys/app-alpha"),
        format!("restrict,pty {KEY_A}\n")
    );
    assert_eq!(
        read(&world, "etc/ssh/drydock-keys/app-hearth"),
        format!("restrict,pty {KEY_H}\n")
    );
    assert_eq!(mode(&world, "etc/ssh/drydock-keys/app-alpha"), 0o644);
}

#[test]
fn a_first_apply_writes_the_sshd_drop_in_the_tmpfiles_file_and_the_tools_files() {
    let world = applied(&["alpha", "hearth"]);

    assert_eq!(
        read(&world, "etc/ssh/sshd_config.d/10-drydock.conf"),
        "AuthorizedKeysFile /etc/ssh/drydock-keys/%u .ssh/authorized_keys\n\
         Match User app-*\n\
         \tAuthorizedKeysFile /etc/ssh/drydock-keys/%u\n\
         \tSetEnv PATH=/nix/var/nix/profiles/drydock-app/bin:/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin:/usr/games:/usr/local/games:/snap/bin\n"
    );
    assert_eq!(
        read(&world, "etc/ssh/sshd_config.d/05-drydock-tries.conf"),
        "MaxAuthTries 100\n"
    );
    assert_eq!(
        read(&world, "etc/tmpfiles.d/drydock.conf"),
        "d /run/drydock 0755 root root -\n\
         d /run/drydock/secrets 0755 root root -\n\
         d /run/drydock/secrets/app-alpha 0750 drydock app-alpha -\n\
         d /run/drydock/secrets/app-hearth 0750 drydock app-hearth -\n"
    );
    assert_eq!(
        read(&world, "etc/containers/registries.conf"),
        "unqualified-search-registries = [\"standin.test\"]\n"
    );
    assert_eq!(
        read(&world, "etc/containers/policy.json"),
        "{\"default\":[{\"type\":\"insecureAcceptAnything\"}]}\n"
    );
    assert_eq!(
        fs::read_link(world.paths.app_profile()).unwrap(),
        world.standins.dir.join("store/app")
    );
    assert_eq!(
        read(&world, "etc/environment.d/99-zz-drydock.conf"),
        "PATH=/nix/var/nix/profiles/drydock-app/bin:$PATH\n"
    );
    assert!(world.calls().contains(&format!(
        "systemd-tmpfiles [--create] [{}]",
        world.paths.tmpfiles().display()
    )));
}

#[test]
fn a_first_apply_records_the_apps_and_the_commit_in_the_state() {
    let world = applied(&["alpha", "hearth"]);

    let state = world.state_json();
    assert_eq!(state["version"], 1);
    assert_eq!(state["drydock_commit"], COMMIT_1);
    assert_eq!(state["cloudflare_hash"], serde_json::Value::Null);
    assert_eq!(state["apps"]["alpha"]["uid"], uid("alpha"));
    assert_eq!(state["apps"]["hearth"]["uid"], uid("hearth"));
    assert_eq!(state["apps"]["alpha"]["retired"], false);
    assert_eq!(state["apps"]["alpha"]["environment"], environment("alpha"));
    assert_eq!(mode(&world, "var/lib/drydock/state.json"), 0o644);
    world.assert_state_shape();
}

#[test]
fn a_converged_server_plans_and_applies_the_empty_document_and_changes_no_file() {
    let world = applied(&["alpha", "hearth"]);
    let before = world.snapshot();
    let empty = "{\"version\":1,\"steps\":[],\"notes\":[],\"failed\":null}\n";

    assert_eq!(world.document(&["users"], false), empty);
    assert_eq!(world.document(&["users"], true), empty);

    assert_eq!(world.snapshot(), before);
}

#[test]
fn an_app_removed_from_the_desired_set_is_retired_keeps_its_home_and_id_and_is_restored_when_it_returns()
 {
    let world = applied(&["alpha", "hearth"]);
    fs::write(world.root.join("home/app-hearth/planted"), "").unwrap();
    let alpha = world.state_json()["apps"]["alpha"].clone();
    world.clear_calls();

    assert_eq!(go(&world, &["alpha"]), [user_step("hearth", "removed")]);

    let calls = world.calls();
    let expired = calls
        .iter()
        .position(|c| c == "usermod [-e] [1] [-s] [/usr/sbin/nologin] [app-hearth]");
    let sessions_end = calls
        .iter()
        .position(|c| c == "terminate app-hearth keybytes=0");
    assert!(expired.unwrap() < sessions_end.unwrap(), "{calls:?}");
    assert!(world.root.join("home/app-hearth/planted").exists());
    assert_eq!(read(&world, "etc/ssh/drydock-keys/app-hearth"), "");
    assert_eq!(mode(&world, "etc/ssh/drydock-keys/app-hearth"), 0o644);
    assert!(!read(&world, "etc/tmpfiles.d/drydock.conf").contains("app-hearth"));
    let state = world.state_json();
    assert_eq!(state["apps"]["hearth"]["retired"], true);
    assert_eq!(state["apps"]["hearth"]["uid"], uid("hearth"));
    assert_eq!(state["apps"]["alpha"], alpha);
    assert!(go(&world, &["alpha"]).is_empty());

    assert_eq!(
        go(&world, &["alpha", "hearth"]),
        [
            user_step("hearth", "changed"),
            app_manager("hearth"),
            key("hearth"),
            folder("hearth")
        ]
    );
    assert!(
        world
            .calls()
            .contains(&"usermod [-e] [] [-s] [/bin/bash] [app-hearth]".to_owned())
    );
    assert_eq!(world.state_json()["apps"]["hearth"]["retired"], false);
    assert!(world.root.join("home/app-hearth/planted").exists());
}

#[test]
fn retiring_removes_the_secrets_folder_of_the_app() {
    let world = applied(&["alpha", "hearth"]);
    let folder = world.root.join("run/drydock/secrets/app-hearth");
    fs::create_dir_all(&folder).unwrap();
    fs::write(folder.join("secrets.env"), "TOKEN=demo").unwrap();

    go(&world, &["alpha"]);

    assert!(!folder.exists());
}

#[test]
fn retire_steps_come_in_name_order_before_the_steps_of_added_apps() {
    // zulu is added before alpha and hearth: retirements still come in name order.
    let world = applied(&["zulu"]);
    go(&world, &["zulu", "alpha", "hearth"]);

    assert_eq!(
        go(&world, &["new"]),
        [
            user_step("alpha", "removed"),
            user_step("hearth", "removed"),
            user_step("zulu", "removed"),
            user_step("new", "created"),
            app_manager("new"),
            key("new"),
            folder("new")
        ]
    );
}

#[test]
fn a_lost_state_adopts_the_existing_accounts_with_the_uids_their_names_give() {
    let world = applied(&["alpha", "zulu", "hearth"]);
    fs::remove_file(world.state_file()).unwrap();

    assert_eq!(
        go(&world, &["alpha", "zulu", "hearth"]),
        [
            tools_step(),
            user_step("alpha", "changed"),
            user_step("hearth", "changed"),
            user_step("zulu", "changed")
        ]
    );

    let state = world.state_json();
    assert_eq!(state["version"], 1);
    for app in ["alpha", "hearth", "zulu"] {
        assert_eq!(state["apps"][app]["uid"], uid(app), "{app}");
    }
}

#[test]
fn a_retired_app_listed_again_after_the_state_is_lost_is_adopted_and_reopened() {
    let world = applied(&["alpha", "hearth"]);
    go(&world, &["alpha"]);
    fs::remove_file(world.state_file()).unwrap();
    world.clear_calls();

    assert_eq!(
        go(&world, &["alpha", "hearth"]),
        [
            tools_step(),
            user_step("alpha", "changed"),
            user_step("hearth", "changed"),
            app_manager("hearth"),
            key("hearth"),
            folder("hearth")
        ]
    );
    assert!(
        world
            .calls()
            .contains(&"usermod [-e] [] [-s] [/bin/bash] [app-hearth]".to_owned())
    );
}

#[test]
fn a_failed_sshd_reload_is_a_note_the_run_goes_on_and_sshd_stays_due_until_a_reload_succeeds() {
    let world = World::new();
    world.desired(&["alpha"]);
    world.fail("systemctl-reload");

    let document = world.document(&["users"], true);
    let journal_after_failure = journal(&world);
    let next_plan = world.plan("users").unwrap();
    fs::remove_file(world.standins.dir.join("fail-systemctl-reload")).unwrap();
    world.clear_calls();
    world.apply("users").unwrap();

    assert_eq!(
        document,
        outcome(&first_apply()[..6], &["could not reload sshd"], None)
    );
    let own = "starting app-manager-reload\ndone app-manager-reload\n";
    let before = ENVIRONMENT_RELOADED;
    assert_eq!(
        journal_after_failure,
        Some(format!("{before}starting sshd-reload\n{own}"))
    );
    assert_eq!(next_plan, [sshd_step()]);
    assert_eq!(calls_of(&world, "systemctl"), ["systemctl [reload] [ssh]"]);
    assert_eq!(
        journal(&world).as_deref(),
        Some(format!("{before}starting sshd-reload\n{own}done sshd-reload\n").as_str())
    );
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn the_reload_finds_the_journal_open_and_the_drop_in_already_written() {
    let world = World::new();
    world.desired(&["alpha"]);
    let saw = world.standins.dir.join("saw");
    world.standins.script(
        "systemctl",
        &format!(
            "#!/bin/sh\n[ \"$1\" != reload ] || cat {} {} >{}\n",
            world.paths.journal().display(),
            world.paths.sshd_dropin().display(),
            saw.display()
        ),
    );

    world.apply("users").unwrap();

    let wanted = fs::read_to_string(world.paths.sshd_dropin()).unwrap();
    assert_eq!(
        fs::read_to_string(saw).unwrap(),
        format!("{ENVIRONMENT_RELOADED}starting sshd-reload\n{wanted}")
    );
}

#[test]
fn a_drop_in_folder_that_refuses_the_write_fails_the_phase_with_the_reload_still_open() {
    let world = World::new();
    world.desired(&["alpha"]);
    if fs::metadata(&world.root).unwrap().uid() == 0 {
        return; // root ignores the mode
    }
    let folder = world.root.join("etc/ssh/sshd_config.d");
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o500)).unwrap();

    let document = world.document(&["users"], true);

    assert!(
        document.contains(r#""failed":{"step":"users""#),
        "{document}"
    );
    let open = format!("{ENVIRONMENT_RELOADED}starting sshd-reload\n");
    assert_eq!(journal(&world), Some(open));
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
}

#[test]
fn sshd_is_due_exactly_while_its_reload_is_open() {
    // (case, journal before, due)
    let rows = [
        (
            "a killed run left the reload open",
            "starting sshd-reload\n",
            true,
        ),
        (
            "a reload that was closed",
            "starting sshd-reload\ndone sshd-reload\n",
            false,
        ),
    ];
    for (case, before, due) in rows {
        let world = applied(&["alpha"]);
        fs::write(world.paths.journal(), before).unwrap();
        world.clear_calls();

        let plan = world.plan("users").unwrap();
        let steps = world.apply("users").unwrap();

        let expected = if due { vec![sshd_step()] } else { vec![] };
        assert_eq!(plan, expected, "{case}");
        assert_eq!(steps, expected, "{case}");
        assert_eq!(
            calls_of(&world, "systemctl").len(),
            usize::from(due),
            "{case}"
        );
        let closed = "starting sshd-reload\ndone sshd-reload\n";
        assert_eq!(journal(&world).as_deref(), Some(closed), "{case}");
    }
}

#[test]
fn a_journal_that_cannot_be_written_stops_the_phase_before_sshd_is_reloaded() {
    let world = applied(&["alpha"]);
    if fs::metadata(&world.root).unwrap().uid() == 0 {
        return; // root ignores the mode
    }
    let path = world.paths.journal();
    fs::write(&path, "starting sshd-reload\ndone sshd-reload\n").unwrap();
    fs::set_permissions(&path, fs::Permissions::from_mode(0o444)).unwrap();
    let dropin = world.paths.sshd_dropin();
    fs::write(&dropin, "stale\n").unwrap();
    world.clear_calls();

    let document = world.document(&["users"], true);

    assert!(
        document.contains(r#""failed":{"step":"users""#),
        "{document}"
    );
    assert!(calls_of(&world, "systemctl").is_empty());
    assert_eq!(fs::read_to_string(dropin).unwrap(), "stale\n");
    assert_eq!(
        journal(&world).as_deref(),
        Some("starting sshd-reload\ndone sshd-reload\n")
    );
}

#[test]
fn a_failed_tmpfiles_run_reports_no_secrets_folder_step() {
    let world = World::new();
    world.desired(&["alpha", "hearth"]);
    world.fail("systemd-tmpfiles");

    assert_eq!(
        world.document(&["users"], true),
        outcome(
            &[
                tools_step(),
                sshd_step(),
                user_step("alpha", "created"),
                app_manager("alpha"),
                key("alpha"),
                user_step("hearth", "created"),
                app_manager("hearth"),
                key("hearth")
            ],
            &[],
            Some(("users", "systemd-tmpfiles failed"))
        )
    );
}

#[test]
fn an_account_drydock_has_no_record_of_is_named_and_left_alone() {
    let world = applied(&["alpha", "hearth"]);
    fs::remove_file(world.state_file()).unwrap();
    world.clear_calls();

    assert_eq!(
        go(&world, &["alpha"]),
        [
            tools_step(),
            user_step("alpha", "changed"),
            "unknown app-hearth: an account drydock has no record of; left alone".to_owned(),
        ]
    );

    assert!(world.state_json()["apps"].get("hearth").is_none());
    assert_eq!(
        read(&world, "etc/ssh/drydock-keys/app-hearth"),
        format!("restrict,pty {KEY_H}\n")
    );
    assert!(
        calls_of(&world, "usermod")
            .iter()
            .all(|c| !c.contains("app-hearth"))
    );
    assert_eq!(
        world.plan("users").unwrap(),
        ["unknown app-hearth: an account drydock has no record of; left alone"]
    );
}

#[test]
fn a_changed_record_is_applied_once_and_the_state_is_replaced_by_rename() {
    let world = applied(&["alpha", "hearth"]);
    let mut request = world.request();
    request["apps"]["alpha"]["environment"] = "other1".into();
    request["apps"]["alpha"]["private"] = "hearth".into();
    request["apps"]["alpha"]["port"] = 18002.into();
    world.set_request(&request);
    let inode = fs::metadata(world.state_file()).unwrap().ino();

    assert_eq!(
        world.plan("users").unwrap(),
        [user_step("alpha", "changed")]
    );
    world.apply("users").unwrap();

    let alpha = &world.state_json()["apps"]["alpha"];
    assert_eq!(alpha["environment"], "other1");
    assert_eq!(alpha["private"], json!([{"name": "hearth", "port": 18002}]));
    assert_ne!(fs::metadata(world.state_file()).unwrap().ino(), inode);
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_new_deploy_key_rewrites_the_key_file_by_rename() {
    let world = applied(&["alpha", "hearth"]);
    let file = world.root.join("etc/ssh/drydock-keys/app-alpha");
    let inode = fs::metadata(&file).unwrap().ino();
    let mut request = world.request();
    request["apps"]["alpha"]["login_key"] = KEY_H.into();
    world.set_request(&request);

    assert_eq!(world.plan("users").unwrap(), [key("alpha")]);
    world.apply("users").unwrap();

    assert_eq!(
        fs::read_to_string(&file).unwrap(),
        format!("restrict,pty {KEY_H}\n")
    );
    assert_ne!(fs::metadata(&file).unwrap().ino(), inode);
}

#[test]
fn what_was_removed_by_hand_is_planned_again_and_a_folder_removed_alone_is_made_quietly() {
    let rows: [(&str, Damage, Vec<String>); 12] = [
        (
            "the terminal and the tries, which 0.7.0 did not give",
            Box::new(|w| {
                let key = w.root.join("etc/ssh/drydock-keys/app-alpha");
                fs::write(key, format!("restrict {KEY_A}\n")).unwrap();
                fs::remove_file(w.paths.sshd_tries_dropin()).unwrap();
            }),
            vec![sshd_step(), key("alpha")],
        ),
        (
            "a key file",
            Box::new(|w| fs::remove_file(w.root.join("etc/ssh/drydock-keys/app-alpha")).unwrap()),
            vec![key("alpha")],
        ),
        (
            "a tmpfiles line",
            Box::new(|w| {
                let path = w.paths.tmpfiles();
                let kept: String = fs::read_to_string(&path)
                    .unwrap()
                    .lines()
                    .filter(|l| !l.contains("app-alpha"))
                    .map(|l| format!("{l}\n"))
                    .collect();
                fs::write(path, kept).unwrap();
            }),
            vec![folder("alpha")],
        ),
        (
            "the tmpfiles file",
            Box::new(|w| fs::remove_file(w.paths.tmpfiles()).unwrap()),
            vec![folder("alpha"), folder("hearth")],
        ),
        (
            "an extra line in the sshd drop-in",
            Box::new(|w| {
                let path = w.paths.sshd_dropin();
                let text = fs::read_to_string(&path).unwrap();
                fs::write(path, format!("{text}Match all\n")).unwrap();
            }),
            vec![sshd_step()],
        ),
        (
            "the sshd drop-in of the version before the tools' PATH",
            Box::new(|w| {
                fs::write(
                    w.paths.sshd_dropin(),
                    "AuthorizedKeysFile /etc/ssh/drydock-keys/%u .ssh/authorized_keys\n\
                     Match User app-*\n\
                     \tAuthorizedKeysFile /etc/ssh/drydock-keys/%u\n",
                )
                .unwrap();
            }),
            vec![sshd_step()],
        ),
        (
            "the profile of the shared tools",
            Box::new(|w| fs::remove_file(w.paths.app_profile()).unwrap()),
            vec![tools_step()],
        ),
        (
            "the registries file of the shared tools",
            Box::new(|w| {
                fs::remove_file(w.paths.containers_dir().join("registries.conf")).unwrap()
            }),
            vec![tools_step()],
        ),
        (
            "the image policy of the shared tools",
            Box::new(|w| fs::remove_file(w.paths.containers_dir().join("policy.json")).unwrap()),
            vec![tools_step()],
        ),
        (
            "the AppArmor profile of the shared tools",
            Box::new(|w| fs::remove_file(w.paths.apparmor_profile()).unwrap()),
            vec![tools_step()],
        ),
        (
            "a changed AppArmor profile",
            Box::new(|w| {
                fs::write(w.paths.apparmor_profile(), "profile drydock-podman {}\n").unwrap()
            }),
            vec![tools_step()],
        ),
        (
            "the environment file of the shared tools",
            Box::new(|w| fs::remove_file(w.paths.environment_d()).unwrap()),
            vec![tools_step()],
        ),
    ];
    for (case, damage, expected) in rows {
        let world = applied(&["alpha", "hearth"]);
        damage(&world);

        assert_eq!(world.plan("users").unwrap(), expected, "{case}");
        world.apply("users").unwrap();

        assert!(world.plan("users").unwrap().is_empty(), "{case}");
    }
}

#[test]
fn the_shared_tools_follow_the_commit_of_the_stage() {
    let world = applied(&["alpha", "hearth"]);
    world.commit(&"2".repeat(40));

    assert_eq!(go(&world, &["alpha", "hearth"]), [tools_step()]);

    assert_eq!(world.state_json()["drydock_commit"], "2".repeat(40));
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_stage_without_a_commit_counts_as_forty_zeros() {
    let world = applied(&["alpha", "hearth"]);
    fs::remove_file(world.stage.join("COMMIT")).unwrap();

    assert_eq!(go(&world, &["alpha", "hearth"]), [tools_step()]);

    assert_eq!(world.state_json()["drydock_commit"], "0".repeat(40));
}

#[test]
fn a_missing_nix_stops_the_apply_before_any_change() {
    let world = World::new();
    world.desired(&["alpha"]);
    fs::remove_file(world.paths.nix_bin()).unwrap();
    let before = world.snapshot();

    let error = world.apply("users").unwrap_err();

    assert!(error.message.starts_with("tools: "), "{error}");
    assert_eq!(world.snapshot(), before);
}

#[test]
fn a_failed_build_of_either_tool_stops_the_apply_naming_it() {
    for attribute in ["drydock-app", "drydock-containers"] {
        let world = World::new();
        world.desired(&["alpha"]);
        world.fail_nix_building(attribute);

        let error = world.apply("users").unwrap_err();

        assert_eq!(error.message, format!("tools: building {attribute} failed"));
    }
}

#[test]
fn an_active_app_whose_account_is_gone_gets_it_again_with_the_recorded_id() {
    let world = applied(&["alpha", "hearth"]);
    let entry = world.state_json()["apps"]["hearth"].clone();
    let passwd = fs::read_to_string(world.paths.passwd()).unwrap();
    fs::write(
        world.paths.passwd(),
        passwd
            .lines()
            .filter(|l| !l.starts_with("app-hearth:"))
            .map(|l| format!("{l}\n"))
            .collect::<String>(),
    )
    .unwrap();

    assert_eq!(
        go(&world, &["alpha", "hearth"]),
        [user_step("hearth", "created")]
    );

    assert_eq!(world.state_json()["apps"]["hearth"], entry);
}

#[test]
fn a_failed_useradd_ends_the_run_there_naming_the_account() {
    let world = World::new();
    world.desired(&["alpha", "hearth"]);
    world.fail("useradd");

    let document = world.document(&["users"], true);

    assert_eq!(
        document,
        outcome(
            &[tools_step(), sshd_step()],
            &[],
            Some(("users", "useradd app-alpha failed"))
        )
    );
    assert_eq!(calls_of(&world, "useradd").len(), 1);
}

#[test]
fn a_failed_linger_of_a_new_account_is_a_note_and_the_account_is_reported() {
    let world = World::new();
    world.desired(&["alpha"]);
    world.fail("loginctl-enable-linger");

    assert_eq!(
        world.document(&["users"], true),
        outcome(
            &first_apply()[..6],
            &["could not enable linger for app-alpha"],
            None
        )
    );
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_failed_linger_of_a_retiring_app_is_a_note_and_the_retirement_is_reported() {
    let world = applied(&["alpha", "hearth"]);
    world.desired(&["alpha"]);
    world.fail("loginctl-disable-linger");

    assert_eq!(
        world.document(&["users"], true),
        outcome(
            &[user_step("hearth", "removed")],
            &[
                "could not disable linger for app-hearth",
                "could not end the sessions of app-hearth"
            ],
            None
        )
    );
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn retiring_apps_whose_sessions_cannot_end_reports_their_steps_and_one_note_each() {
    let world = applied(&["alpha", "hearth", "zulu"]);
    world.desired(&["alpha"]);

    assert_eq!(
        world.document(&["users"], false),
        outcome(
            &[user_step("hearth", "removed"), user_step("zulu", "removed")],
            &[],
            None
        )
    );

    assert_eq!(
        world.document(&["users"], true),
        outcome(
            &[user_step("hearth", "removed"), user_step("zulu", "removed")],
            &[
                "could not end the sessions of app-hearth",
                "could not end the sessions of app-zulu"
            ],
            None
        )
    );
}

#[test]
fn the_uid_and_sub_id_range_of_every_app_come_from_its_name_and_these_numbers_never_change() {
    // Changing the formula, even for one name, gives that app a new uid and so a new account
    // on every server already running: these numbers are the contract.
    let world = World::new();
    world.desired(&["alpha", "hearth", "n", "web0", "web1", "web2", "web3"]);

    let steps = world.apply("users").unwrap();

    let users: Vec<String> = steps
        .into_iter()
        .filter(|s| s.starts_with(r#"{"step":"user""#))
        .collect();
    let expected = [
        ("alpha", 58717),
        ("hearth", 51391),
        ("n", 21757),
        ("web0", 42952),
        ("web1", 43198),
        ("web2", 38994),
        ("web3", 22414),
    ]
    .map(|(app, uid)| format!(r#"{{"step":"user","app":"{app}","did":"created","uid":{uid}}}"#));
    assert_eq!(users, expected);
    for file in ["etc/subuid", "etc/subgid"] {
        let ranges: Vec<String> = read(&world, file)
            .lines()
            .filter(|l| l.starts_with("app-alpha:") || l.starts_with("app-hearth:"))
            .map(str::to_owned)
            .collect();
        assert_eq!(
            ranges,
            ["app-alpha:2737357312:65536", "app-hearth:2257240576:65536"],
            "{file}"
        );
    }
}

#[test]
fn the_same_apps_get_the_same_uids_and_ranges_whatever_order_they_were_added_in() {
    let ids = |world: &World| {
        ["etc/passwd", "etc/subuid", "etc/subgid"].map(|file| {
            let mut lines: Vec<String> = read(world, file).lines().map(str::to_owned).collect();
            lines.sort();
            lines
        })
    };
    let world = applied(&["alpha", "hearth"]);
    let direct = ids(&world);

    world.reset();
    go(&world, &["hearth"]);
    go(&world, &["alpha", "hearth"]);

    assert_eq!(ids(&world), direct);
}

#[test]
fn a_wrong_or_missing_sub_id_range_of_an_app_is_replaced_by_exactly_its_own() {
    const RIGHT: &str = "app-alpha:2737357312:65536\n";
    const WRONG: &str = "app-alpha:300000000:65536\n";
    const BOTH: &str = "app-alpha:2737357312:65536\napp-alpha:300000000:65536\n";
    // (case, subuid before, subgid before); None is no file
    let rows = [
        ("no subuid file", None, Some(RIGHT)),
        ("another range in subuid", Some(WRONG), Some(RIGHT)),
        ("the right range and an extra one", Some(BOTH), Some(RIGHT)),
        ("no subgid file", Some(RIGHT), None),
    ];
    for (case, subuid, subgid) in rows {
        let world = applied(&["alpha"]);
        for (path, text) in [
            (world.paths.subuid(), subuid),
            (world.paths.subgid(), subgid),
        ] {
            match text {
                Some(text) => fs::write(path, text).unwrap(),
                None => fs::remove_file(path).unwrap(),
            }
        }

        assert_eq!(
            world.plan("users").unwrap(),
            [user_step("alpha", "changed")],
            "{case}"
        );
        world.apply("users").unwrap();

        assert_eq!(read(&world, "etc/subuid"), RIGHT, "{case}");
        assert_eq!(read(&world, "etc/subgid"), RIGHT, "{case}");
        assert!(world.plan("users").unwrap().is_empty(), "{case}");
    }
}

/// Where the limit of the app's user manager is written.
fn dropin_file(app: &str) -> String {
    format!(
        "etc/systemd/system/user@{}.service.d/zz-drydock.conf",
        uid(app)
    )
}

#[test]
fn an_apps_manager_has_five_minutes_to_stop_and_comes_after_the_volume() {
    let world = applied(&["alpha"]);

    assert_eq!(
        read(&world, &dropin_file("alpha")),
        "[Unit]\nAfter=data.mount\n\n[Service]\nTimeoutStopSec=5min\n"
    );
    assert_eq!(mode(&world, &dropin_file("alpha")), 0o644);
    let name = dropin_file("alpha").rsplit('/').next().unwrap().to_owned();
    assert!(name.as_str() > "timeout.conf", "{name}");
}

#[test]
fn a_server_without_the_limits_gets_them_from_one_apply_that_stops_nothing() {
    let world = applied(&["alpha", "hearth"]);
    for app in ["alpha", "hearth"] {
        fs::remove_file(world.root.join(dropin_file(app))).unwrap();
    }
    world.clear_calls();

    assert_eq!(
        go(&world, &["alpha", "hearth"]),
        [app_manager("alpha"), app_manager("hearth")]
    );

    assert_eq!(
        calls_of(&world, "systemctl"),
        ["systemctl [daemon-reload]", "systemctl [daemon-reload]"]
    );
    assert!(calls_of(&world, "loginctl").is_empty());
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_limit_systemd_could_not_read_is_a_note_and_stays_due() {
    let world = World::new();
    world.desired(&["alpha"]);
    world.fail("systemctl-daemon-reload");

    let document = world.document(&["users"], true);

    assert!(document.contains("could not reload systemd"), "{document}");
    assert_eq!(world.plan("users").unwrap(), [app_manager("alpha")]);
    fs::remove_file(world.standins.dir.join("fail-systemctl-daemon-reload")).unwrap();
    world.apply("users").unwrap();
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_removed_app_is_stopped_under_its_limit_before_the_limit_goes() {
    let world = applied(&["alpha", "hearth"]);
    world.clear_calls();

    go(&world, &["alpha"]);

    let stop = format!("systemctl [stop] [user@{}.service]", uid("hearth"));
    assert_eq!(
        calls_of(&world, "systemctl"),
        [stop, "systemctl [daemon-reload]".to_owned()]
    );
    assert!(!world.root.join(dropin_file("hearth")).exists());
    assert!(world.root.join(dropin_file("alpha")).exists());
}

#[test]
fn a_removed_app_that_could_not_be_stopped_keeps_its_limit() {
    let world = applied(&["hearth"]);
    world.fail("systemctl-stop");
    world.desired(&[]);

    let document = world.document(&["users"], true);

    assert!(document.contains("could not stop user@"), "{document}");
    assert!(world.root.join(dropin_file("hearth")).exists());
}

/// What `systemctl list-units` prints of two user managers that run.
const MANAGERS: &str = "user@1000.service loaded active running User Manager for UID 1000
user@20001.service loaded active running User Manager for UID 20001
";

const LIST: &str =
    "systemctl [list-units] [--plain] [--no-legend] [--state=active,reloading] [user@*.service]";
const RELOAD: &str = "systemctl [reload] [user@1000.service] [user@20001.service]";

/// An applied server with the environment file as drydock 0.9.0 left it, and two managers.
fn with_the_old_environment_file() -> World {
    let world = applied(&["alpha"]);
    fs::rename(world.paths.environment_d(), world.paths.old_environment_d()).unwrap();
    fs::write(world.standins.dir.join("managers"), MANAGERS).unwrap();
    world.clear_calls();
    world
}

#[test]
fn the_environment_file_comes_after_the_one_that_stands_for_etc_environment() {
    let world = applied(&["alpha"]);

    let name = world.paths.environment_d();

    assert!(name.file_name().unwrap() > "99-environment.conf");
}

#[test]
fn a_server_with_the_old_environment_file_gets_the_new_one_and_its_managers_reload() {
    let world = with_the_old_environment_file();

    let plan = world.plan("users").unwrap();
    let steps = world.apply("users").unwrap();

    assert_eq!(plan, [tools_step()]);
    assert_eq!(steps, [tools_step()]);
    assert!(world.paths.environment_d().exists());
    assert!(!world.paths.old_environment_d().exists());
    assert_eq!(calls_of(&world, "systemctl"), [LIST, RELOAD]);
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_reload_that_failed_is_made_up_for_by_the_next_apply() {
    for command in ["list-units", "reload"] {
        let world = with_the_old_environment_file();
        world.fail(&format!("systemctl-{command}"));

        let first = world.apply("users").unwrap();
        let next_plan = world.plan("users").unwrap();
        let fail = format!("fail-systemctl-{command}");
        fs::remove_file(world.standins.dir.join(fail)).unwrap();
        world.clear_calls();
        world.apply("users").unwrap();

        let note = "could not reload the systemd of the users".to_owned();
        assert_eq!(first, [tools_step(), note], "{command}");
        assert_eq!(next_plan, [tools_step()], "{command}");
        assert_eq!(calls_of(&world, "systemctl"), [LIST, RELOAD], "{command}");
        assert!(world.plan("users").unwrap().is_empty(), "{command}");
    }
}

#[test]
fn a_new_commit_with_the_same_environment_file_reloads_no_manager() {
    let world = applied(&["alpha"]);
    fs::write(world.standins.dir.join("managers"), MANAGERS).unwrap();
    world.commit(&"2".repeat(40));
    world.clear_calls();

    world.apply("users").unwrap();

    assert_eq!(calls_of(&world, "systemctl"), [""; 0]);
}
