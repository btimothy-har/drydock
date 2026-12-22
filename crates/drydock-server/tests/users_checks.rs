//! The users phase refusing what it cannot make right, and the two commands on the state.

mod common;

use std::fs;
use std::os::unix::fs::{MetadataExt, symlink};

use common::world::{
    KEY_A, KEY_H, VAULT, World, folder, key, sshd_step, tools_step, user_step, vault_step,
};
use drydock_core::types::{AppName, CloudflareHash};
use drydock_server::admin::{parse_hash_arg, purge, set_hash};

fn applied(apps: &[&str]) -> World {
    let world = World::new();
    world.desired(apps);
    world.apply("users").unwrap();
    world
}

fn app(name: &str) -> AppName {
    AppName::try_from(name.to_owned()).unwrap()
}

type Damage = Box<dyn Fn(&World)>;

type Setup = fn() -> World;

fn rewrite_passwd(world: &World, edit: impl Fn(&str) -> String) {
    let text = fs::read_to_string(world.paths.passwd()).unwrap();
    let edited: String = text.lines().map(|l| format!("{}\n", edit(l))).collect();
    fs::write(world.paths.passwd(), edited).unwrap();
}

/// A request the phase refuses, in plan and in apply, with this sentence and the world as it was.
fn assert_refused_before_any_change(world: &World, case: &str, message: &str) {
    let before = world.snapshot();

    for error in [
        world.plan("users").unwrap_err(),
        world.apply("users").unwrap_err(),
    ] {
        assert_eq!((error.code, error.message.as_str()), (1, message), "{case}");
    }

    assert_eq!(world.snapshot(), before, "{case}");
}

#[test]
fn an_account_or_a_record_with_another_id_than_the_name_gives_is_refused_before_any_change() {
    let rows: [(&str, Damage, &str); 4] = [
        (
            "the account has another id than the name gives",
            Box::new(|w| {
                rewrite_passwd(w, |l| {
                    l.replace("app-hearth:x:51391:51391", "app-hearth:x:20005:20005")
                });
            }),
            "users: app-hearth has uid 20005, expected 51391 from its name",
        ),
        (
            "the state records another id than the name gives",
            Box::new(|w| {
                let mut state = w.state_json();
                state["apps"]["hearth"]["uid"] = 20001.into();
                fs::write(w.state_file(), state.to_string()).unwrap();
            }),
            "users: app-hearth has uid 20001, expected 51391 from its name",
        ),
        (
            "an account of the app outside the app range, with no state",
            Box::new(|w| {
                fs::remove_file(w.state_file()).unwrap();
                rewrite_passwd(w, |l| {
                    l.replace("app-hearth:x:51391:51391", "app-hearth:x:1500:1500")
                });
            }),
            "users: app-hearth has uid 1500, expected 51391 from its name",
        ),
        (
            "the account has the right uid and another primary group",
            Box::new(|w| {
                rewrite_passwd(w, |l| {
                    l.replace("app-hearth:x:51391:51391", "app-hearth:x:51391:100")
                });
            }),
            "users: app-hearth has gid 100, expected 51391 from its name",
        ),
    ];
    for (case, damage, message) in rows {
        let world = applied(&["alpha", "hearth"]);
        damage(&world);

        assert_refused_before_any_change(&world, case, message);
    }
}

fn add_group(world: &World, name: &str, gid: u32) {
    let path = world.root.join("etc/group");
    let text = fs::read_to_string(&path).unwrap();
    fs::write(path, format!("{text}{name}:x:{gid}:\n")).unwrap();
}

#[test]
fn a_name_whose_id_someone_else_holds_is_refused_naming_the_holder_before_any_change() {
    // `ah` and `cv` both give 31731; alpha gives 58717.
    let rows: [(&str, Setup, &str); 6] = [
        (
            "two new apps: the later in name order is refused",
            || {
                let world = World::new();
                world.desired(&["ah", "cv"]);
                world
            },
            "users: app-cv would have uid 31731, which app-ah has: rename app cv",
        ),
        (
            "a new app against an app of the state that is earlier in name order",
            || {
                let world = applied(&["ah"]);
                world.desired(&["ah", "cv"]);
                world
            },
            "users: app-cv would have uid 31731, which app-ah has: rename app cv",
        ),
        (
            "a new app against an app of the state that is later in name order",
            || {
                let world = applied(&["cv"]);
                world.desired(&["ah", "cv"]);
                world
            },
            "users: app-ah would have uid 31731, which app-cv has: rename app ah",
        ),
        (
            "a new app against a retired app",
            || {
                let world = applied(&["ah"]);
                world.desired(&[]);
                world.apply("users").unwrap();
                world.desired(&["cv"]);
                world
            },
            "users: app-cv would have uid 31731, which app-ah (retired) has: rename app cv",
        ),
        (
            "an account that is not an app's",
            || {
                let world = World::new();
                world.add_account("postgres", 58717);
                world.desired(&["alpha"]);
                world
            },
            "users: app-alpha would have uid 58717, which postgres has: rename app alpha",
        ),
        (
            "a group with no account",
            || {
                let world = World::new();
                add_group(&world, "staff2", 58717);
                world.desired(&["alpha"]);
                world
            },
            "users: app-alpha would have uid 58717, which staff2 has: rename app alpha",
        ),
    ];
    for (case, setup, message) in rows {
        assert_refused_before_any_change(&setup(), case, message);
    }
}

#[test]
fn sub_ids_that_overlap_those_of_another_owner_are_refused_before_any_change() {
    // alpha's block is 2737357312-2737422847. bob's range ends at 4295067295: his count does not
    // fit 32 bits.
    let rows = [
        ("etc/subuid", "someone:2737357312:10", "someone"),
        ("etc/subgid", "someone:2737357312:10", "someone"),
        ("etc/subuid", "someone:2737422847:1", "someone"),
        ("etc/subuid", "bob:100000:4294967296", "bob"),
    ];
    for (file, line, owner) in rows {
        let world = World::new();
        fs::write(world.root.join(file), format!("{line}\n")).unwrap();
        world.desired(&["alpha"]);
        let message = format!(
            "users: app-alpha's sub-ids 2737357312-2737422847 overlap those of {owner} in /{file}"
        );

        assert_refused_before_any_change(&world, &format!("{file} {line}"), &message);
    }
}

#[test]
fn sub_ids_next_to_the_block_of_an_app_are_not_an_overlap() {
    // alpha's block is 2737357312-2737422847.
    let rows = [
        ("etc/subuid", "someone:2737357311:1"),
        ("etc/subgid", "someone:2737422848:5"),
    ];
    for (file, line) in rows {
        let world = World::new();
        fs::write(world.root.join(file), format!("{line}\n")).unwrap();
        world.desired(&["alpha"]);

        world.plan("users").unwrap();
        world.apply("users").unwrap();

        assert_eq!(
            fs::read_to_string(world.root.join(file)).unwrap(),
            format!("{line}\napp-alpha:2737357312:65536\n"),
            "{file}"
        );
    }
}

#[test]
fn a_stale_sub_id_line_of_another_wanted_app_over_a_block_is_replaced_not_refused() {
    let world = World::new();
    fs::write(
        world.root.join("etc/subuid"),
        "app-hearth:2737357312:65536\n",
    )
    .unwrap();
    world.desired(&["alpha", "hearth"]);

    world.plan("users").unwrap();
    world.apply("users").unwrap();

    for file in ["etc/subuid", "etc/subgid"] {
        assert_eq!(
            fs::read_to_string(world.root.join(file)).unwrap(),
            "app-alpha:2737357312:65536\napp-hearth:2257240576:65536\n",
            "{file}"
        );
    }
    assert!(world.plan("users").unwrap().is_empty());
}

fn rename_app(request: &mut serde_json::Value, name: &str) {
    let apps = request["apps"].as_object_mut().unwrap();
    let app = apps.remove("alpha").unwrap();
    apps.insert(name.to_owned(), app);
}

type Edit = fn(&mut serde_json::Value);

#[test]
fn a_request_the_server_cannot_use_is_exit_2_and_nothing_is_printed_run_or_changed() {
    let edits: [(&str, Edit, &str); 40] = [
        ("an unknown key", |v| v["extra"] = 1.into(), "`extra`"),
        (
            "an unknown key in an app",
            |v| v["apps"]["alpha"]["extra"] = 1.into(),
            "`extra`",
        ),
        (
            "no version",
            |v| {
                v.as_object_mut().unwrap().remove("version");
            },
            "`version`",
        ),
        (
            "no vault",
            |v| {
                v.as_object_mut().unwrap().remove("vault");
            },
            "`vault`",
        ),
        (
            "no apps",
            |v| {
                v.as_object_mut().unwrap().remove("apps");
            },
            "`apps`",
        ),
        (
            "no tunnel token",
            |v| {
                v.as_object_mut().unwrap().remove("tunnel_token");
            },
            "`tunnel_token`",
        ),
        (
            "no vault token",
            |v| {
                v.as_object_mut().unwrap().remove("vault_token");
            },
            "`vault_token`",
        ),
        (
            "no login key",
            |v| {
                v["apps"]["alpha"]
                    .as_object_mut()
                    .unwrap()
                    .remove("login_key");
            },
            "`login_key`",
        ),
        (
            "no port",
            |v| {
                v["apps"]["alpha"].as_object_mut().unwrap().remove("port");
            },
            "`port`",
        ),
        (
            "no private",
            |v| {
                v["apps"]["alpha"]
                    .as_object_mut()
                    .unwrap()
                    .remove("private");
            },
            "`private`",
        ),
        (
            "no secrets item",
            |v| {
                v["apps"]["alpha"]
                    .as_object_mut()
                    .unwrap()
                    .remove("secrets_item");
            },
            "`secrets_item`",
        ),
        (
            "an app name with a capital",
            |v| rename_app(v, "Bad"),
            "\"Bad\"",
        ),
        (
            "an app name starting with a digit",
            |v| rename_app(v, "1alpha"),
            "\"1alpha\"",
        ),
        (
            "an app name of 22 characters",
            |v| rename_app(v, &format!("a{}", "b".repeat(21))),
            "must match [a-z][a-z0-9-]{0,20}",
        ),
        (
            "an app name with a line before it",
            |v| rename_app(v, "x\nalpha"),
            "\"x\\nalpha\"",
        ),
        (
            "an empty vault",
            |v| v["vault"] = "".into(),
            "must not be empty",
        ),
        (
            "a vault starting with a dash",
            |v| v["vault"] = "-x".into(),
            "request: the vault name must not start with '-'",
        ),
        (
            "an empty secrets item",
            |v| v["apps"]["alpha"]["secrets_item"] = "".into(),
            "must not be empty",
        ),
        (
            "a secrets item starting with a dash",
            |v| v["apps"]["alpha"]["secrets_item"] = "-x".into(),
            "request: the secrets item of app alpha must not start with '-'",
        ),
        (
            "a login key of another type",
            |v| v["apps"]["alpha"]["login_key"] = "ssh-rsa AAAA".into(),
            "\"ssh-rsa AAAA\"",
        ),
        (
            "a login key with a newline inside its comment",
            |v| v["apps"]["alpha"]["login_key"] = format!("{KEY_A}\nx").into(),
            "\\nx\"",
        ),
        (
            "a login key with a newline after its comment",
            |v| v["apps"]["alpha"]["login_key"] = format!("{KEY_A}\n").into(),
            "\\n\"",
        ),
        (
            "a login key with options in front",
            |v| v["apps"]["alpha"]["login_key"] = format!("no-pty {KEY_A}").into(),
            "\"no-pty ssh-ed25519",
        ),
        (
            "a login key with a line before it",
            |v| v["apps"]["alpha"]["login_key"] = format!("no-pty\n{KEY_A}").into(),
            "\"no-pty\\nssh-ed25519",
        ),
        (
            "a port below the range",
            |v| v["apps"]["alpha"]["port"] = 9999.into(),
            "port 9999 must be 10000-19999",
        ),
        (
            "a port above the range",
            |v| v["apps"]["alpha"]["port"] = 20000.into(),
            "port 20000 must be 10000-19999",
        ),
        (
            "a port that is not an integer",
            |v| v["apps"]["alpha"]["port"] = 10000.5.into(),
            "invalid type: floating point",
        ),
        (
            "a private name with a capital",
            |v| v["apps"]["alpha"]["private"] = "Bad".into(),
            "service name \"Bad\"",
        ),
        (
            "a private name of 32 characters",
            |v| v["apps"]["alpha"]["private"] = format!("a{}", "b".repeat(31)).into(),
            "must match [a-z][a-z0-9-]{0,30}",
        ),
        (
            "a private that is an object",
            |v| v["apps"]["alpha"]["private"] = serde_json::json!({}),
            "invalid type: map",
        ),
        (
            "apps that is an array",
            |v| v["apps"] = serde_json::json!([]),
            "invalid type: sequence",
        ),
        (
            "an app that is a number",
            |v| v["apps"]["alpha"] = 1.into(),
            "invalid type: integer",
        ),
        (
            "a version that is a string",
            |v| v["version"] = "1".into(),
            "invalid type: string",
        ),
        (
            "a vault that is a number",
            |v| v["vault"] = 1.into(),
            "invalid type: integer",
        ),
        (
            "a tunnel token with a space",
            |v| v["tunnel_token"] = "a b".into(),
            "a token must be one or more of",
        ),
        (
            "a vault token that is a number",
            |v| v["vault_token"] = 1.into(),
            "invalid type: integer",
        ),
        (
            "a login key that is a number",
            |v| v["apps"]["alpha"]["login_key"] = 1.into(),
            "invalid type: integer",
        ),
        (
            "a secrets item that is a number",
            |v| v["apps"]["alpha"]["secrets_item"] = 1.into(),
            "invalid type: integer",
        ),
        (
            "a version other than 1",
            |v| v["version"] = 2.into(),
            "version",
        ),
        (
            "an app name with a dash first",
            |v| rename_app(v, "-alpha"),
            "app name \"-alpha\"",
        ),
    ];
    let world = applied(&["alpha"]);
    let valid = world.request_text();
    let padded = |size: usize| format!("{valid}{}", " ".repeat(size - valid.len()));
    // Inside the vault name, where a lossy reading would still leave a request.
    let at = valid.find(VAULT).unwrap() + 4;
    let mut not_utf8 = valid.as_bytes().to_vec();
    not_utf8.insert(at, 0xFF);
    let mut rows = vec![
        ("empty input", Vec::new(), "standard input is empty"),
        ("not json", b"nope".to_vec(), "expected"),
        ("an array", b"[]".to_vec(), "invalid length 0"),
        (
            "two documents",
            format!("{valid}\n{valid}").into_bytes(),
            "trailing characters",
        ),
        ("a byte that is not utf-8", not_utf8, "not UTF-8 text"),
        (
            "one byte over the size limit",
            padded(1_048_577).into_bytes(),
            "request: larger than 1048576 bytes",
        ),
    ];
    for (case, edit, said) in edits {
        let mut request = world.request();
        edit(&mut request);
        rows.push((case, request.to_string().into_bytes(), said));
    }
    world.clear_calls();
    let before = world.snapshot();

    for (case, input, said) in rows {
        for command in ["plan", "apply"] {
            let (result, out) = world.run(command, &input);

            let error = result.unwrap_err();
            assert_eq!(error.code, 2, "{case}");
            assert!(error.message.starts_with("request: "), "{case}: {error}");
            assert!(error.message.contains(said), "{case}: {error}");
            assert_eq!(out, "", "{case}");
            assert_eq!(world.calls(), Vec::<String>::new(), "{case}");
            assert_eq!(world.snapshot(), before, "{case}");
        }
    }
}

#[test]
fn a_request_at_the_edge_of_what_is_allowed_plans_its_app_for_creation() {
    let edits: [(&str, Edit); 6] = [
        ("an app name of 21 characters", |v| {
            rename_app(v, &format!("a{}", "b".repeat(20)));
        }),
        ("an ecdsa key", |v| {
            v["apps"]["alpha"]["login_key"] = "ecdsa-sha2-nistp256 AAAAE2VjZHNh".into();
        }),
        ("a short ed25519 key padded with =", |v| {
            v["apps"]["alpha"]["login_key"] = "ssh-ed25519 AAAAC3Nza=".into();
        }),
        ("the lowest port", |v| {
            v["apps"]["alpha"]["port"] = 10000.into();
        }),
        ("the highest port", |v| {
            v["apps"]["alpha"]["port"] = 19999.into();
        }),
        ("a private name of 31 characters", |v| {
            v["apps"]["alpha"]["private"] = format!("a{}", "b".repeat(30)).into();
        }),
    ];
    let world = World::new();

    for (case, edit) in edits {
        world.desired(&["alpha"]);
        let mut request = world.request();
        edit(&mut request);
        world.set_request(&request);

        let plan = world.plan("users").unwrap();

        let created = request["apps"].as_object().unwrap().keys().next().unwrap();
        assert_eq!(
            plan,
            [
                tools_step(),
                sshd_step(),
                vault_step(),
                user_step(created, "created"),
                key(created),
                folder(created),
            ],
            "{case}"
        );
    }
}

#[test]
fn a_missing_password_file_stops_the_apply_naming_it() {
    let world = applied(&["alpha"]);
    fs::remove_file(world.paths.passwd()).unwrap();
    let path = world.paths.passwd().display().to_string();

    let error = world.apply("users").unwrap_err();

    assert!(
        error.message.starts_with(&format!("cannot read {path}: ")),
        "{error}"
    );
}

#[test]
fn a_damaged_state_is_refused_naming_the_file_and_left_alone() {
    let world = applied(&["alpha"]);
    let good = world.state_json();
    let edits: [(&str, Edit); 3] = [
        ("a newer version", |s| s["version"] = 2.into()),
        ("an unknown field", |s| s["extra"] = 1.into()),
        ("an unknown field in an app", |s| {
            s["apps"]["alpha"]["extra"] = 1.into();
        }),
    ];
    let mut rows: Vec<(&str, String)> = vec![
        ("not json", "not json".to_owned()),
        ("empty", String::new()),
        ("an array", "[]".to_owned()),
    ];
    for (case, edit) in edits {
        let mut state = good.clone();
        edit(&mut state);
        rows.push((case, state.to_string()));
    }
    let path = world.state_file().display().to_string();

    for (case, text) in rows {
        fs::write(world.state_file(), &text).unwrap();
        let before = world.snapshot();

        for result in [world.plan("users"), world.apply("users")] {
            let error = result.unwrap_err();
            assert!(
                error.message.starts_with(&format!("{path}: ")),
                "{case}: {error}"
            );
        }

        assert_eq!(world.snapshot(), before, "{case}");
    }
}

#[test]
fn a_desired_set_of_no_apps_on_a_fresh_server_still_writes_the_state() {
    let world = World::new();
    world.desired(&[]);

    let steps = world.apply("users").unwrap();

    assert_eq!(world.state_json()["apps"], serde_json::json!({}));
    assert_eq!(steps, [tools_step(), sshd_step(), vault_step()]);
    world.assert_state_shape();
    assert!(world.plan("users").unwrap().is_empty());
}

#[test]
fn a_route_only_the_state_knows_stays_and_a_new_one_is_added_beside_it() {
    let world = applied(&["alpha", "hearth"]);
    let mut state = world.state_json();
    state["apps"]["hearth"]["private"] = serde_json::json!([{"name": "old", "port": 18001}]);
    fs::write(world.state_file(), state.to_string()).unwrap();

    assert!(world.plan("users").unwrap().is_empty());

    let mut request = world.request();
    request["apps"]["hearth"]["private"] = "new".into();
    request["apps"]["hearth"]["port"] = 18002.into();
    world.set_request(&request);
    world.apply("users").unwrap();

    assert_eq!(
        world.state_json()["apps"]["hearth"]["private"],
        serde_json::json!([{"name": "new", "port": 18002}, {"name": "old", "port": 18001}])
    );
}

fn what_the_links_point_at(world: &World) -> String {
    let mut seen = String::new();
    for path in ["victim", "victimdir", "victimdir/f"] {
        let path = world.root.join(path);
        let meta = fs::metadata(&path).unwrap();
        let text = fs::read_to_string(&path).unwrap_or_default();
        seen.push_str(&format!("{} {} {text:?}\n", path.display(), meta.ino()));
    }
    seen
}

#[test]
fn links_an_app_plants_are_never_followed_by_a_key_change_or_a_retire() {
    let world = applied(&["alpha", "hearth"]);
    let root = &world.root;
    fs::write(root.join("victim"), "victim\n").unwrap();
    fs::create_dir_all(root.join("victimdir")).unwrap();
    fs::write(root.join("victimdir/f"), "inside\n").unwrap();
    symlink(root.join("victimdir"), root.join("home/app-alpha/.ssh")).unwrap();
    fs::create_dir_all(root.join("home/app-hearth/.ssh")).unwrap();
    symlink(
        root.join("victim"),
        root.join("home/app-hearth/.ssh/authorized_keys"),
    )
    .unwrap();
    fs::create_dir_all(root.join("run/drydock/secrets")).unwrap();
    symlink(
        root.join("victimdir"),
        root.join("run/drydock/secrets/app-hearth"),
    )
    .unwrap();
    let before = what_the_links_point_at(&world);

    let mut request = world.request();
    request["apps"]["alpha"]["login_key"] = KEY_H.into();
    request["apps"]["hearth"]["login_key"] = KEY_A.into();
    world.set_request(&request);
    assert_eq!(world.plan("users").unwrap(), [key("alpha"), key("hearth")]);
    world.apply("users").unwrap();
    assert_eq!(what_the_links_point_at(&world), before);

    world.desired(&["alpha"]);
    assert_eq!(
        world.plan("users").unwrap(),
        [user_step("hearth", "removed"), key("alpha")]
    );
    world.apply("users").unwrap();
    assert_eq!(what_the_links_point_at(&world), before);
    assert!(root.join("home/app-alpha/.ssh").is_symlink());
}

#[test]
fn a_purged_app_can_come_back_with_its_recorded_id_and_its_sub_ids() {
    let world = retired_hearth();
    run_purge(&world, "hearth").0.unwrap();

    world.desired(&["alpha", "hearth"]);

    assert_eq!(
        world.plan("users").unwrap(),
        [
            user_step("hearth", "created"),
            key("hearth"),
            folder("hearth")
        ]
    );

    world.apply("users").unwrap();

    for file in ["etc/subuid", "etc/subgid"] {
        let text = fs::read_to_string(world.root.join(file)).unwrap();
        let hearth: Vec<&str> = text
            .lines()
            .filter(|l| l.starts_with("app-hearth:"))
            .collect();
        assert_eq!(hearth, ["app-hearth:2257240576:65536"], "{file}");
    }
}

#[test]
fn an_ordinary_user_cannot_apply_purge_or_set_hash_and_nothing_changes() {
    let world = retired_hearth();
    world.desired(&["alpha", "hearth", "new"]);
    world.run_as(995);
    let before = world.snapshot();
    world.clear_calls();

    let errors = [
        world.apply("users").unwrap_err(),
        run_purge(&world, "hearth").0.unwrap_err(),
        run_set_hash(&world, HASH).0.unwrap_err(),
    ];

    assert_eq!(
        errors.map(|e| (e.code, e.message)),
        [
            (1, "apply must run as root".to_owned()),
            (1, "purge must run as root".to_owned()),
            (1, "set-hash must run as root".to_owned())
        ]
    );
    assert_eq!(world.snapshot(), before);
    assert!(world.calls().iter().all(|c| c.starts_with("id ")));
}

fn calls_of(world: &World, program: &str) -> Vec<String> {
    world
        .calls()
        .into_iter()
        .filter(|c| c.starts_with(program))
        .collect()
}

fn retired_hearth() -> World {
    let world = applied(&["alpha", "hearth"]);
    world.desired(&["alpha"]);
    world.apply("users").unwrap();
    world.clear_calls();
    world
}

fn run_purge(world: &World, name: &str) -> (drydock_core::error::Result<()>, String) {
    let mut out = Vec::new();
    let result = purge(&world.paths, &world.runner(), &app(name), None, &mut out);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn purging_a_retired_app_deletes_the_account_and_home_and_keeps_its_id_in_the_state() {
    let world = retired_hearth();

    let (result, printed) = run_purge(&world, "hearth");

    result.unwrap();
    assert_eq!(printed, "purge hearth\n");
    assert_eq!(calls_of(&world, "userdel"), ["userdel [-r] [app-hearth]"]);
    assert!(!world.has_account("app-hearth"));
    assert!(!world.root.join("home/app-hearth").exists());
    assert_eq!(world.state_json()["apps"]["hearth"]["uid"], 51391);
}

#[test]
fn a_purge_leaves_what_links_in_the_home_point_at_and_the_other_app_alone() {
    let world = retired_hearth();
    let root = &world.root;
    fs::write(root.join("victim"), "victim\n").unwrap();
    fs::create_dir_all(root.join("victimdir")).unwrap();
    fs::write(root.join("victimdir/f"), "inside\n").unwrap();
    symlink(root.join("victimdir"), root.join("home/app-hearth/leak")).unwrap();
    symlink(root.join("victim"), root.join("home/app-hearth/leak2")).unwrap();
    let targets = what_the_links_point_at(&world);
    fs::write(root.join("home/app-alpha/data"), "kept\n").unwrap();
    let alpha_home = fs::read_dir(root.join("home/app-alpha")).unwrap().count();
    let alpha_entry = world.state_json()["apps"]["alpha"].clone();

    run_purge(&world, "hearth").0.unwrap();

    assert_eq!(what_the_links_point_at(&world), targets);
    assert_eq!(
        fs::read_dir(root.join("home/app-alpha")).unwrap().count(),
        alpha_home
    );
    assert_eq!(
        fs::read_to_string(root.join("home/app-alpha/data")).unwrap(),
        "kept\n"
    );
    assert_eq!(world.state_json()["apps"]["alpha"], alpha_entry);
    assert_eq!(world.state_json()["apps"]["hearth"]["retired"], true);
}

#[test]
fn purging_again_reports_nothing_and_deletes_nothing() {
    let world = retired_hearth();
    run_purge(&world, "hearth").0.unwrap();
    world.clear_calls();

    let (result, printed) = run_purge(&world, "hearth");

    result.unwrap();
    assert_eq!(printed, "");
    assert!(calls_of(&world, "userdel").is_empty());
}

#[test]
fn a_purge_refuses_an_app_recorded_and_not_retired_and_leaves_one_never_recorded_alone() {
    let world = applied(&["alpha", "hearth"]);
    world.desired(&["alpha"]);
    world.apply("users").unwrap();
    world.add_account("app-ghost", 30000);
    let before = world.snapshot();
    world.clear_calls();

    // (app, what the purge answers: what it printed, or why it refused)
    let rows = [
        ("alpha", Err("purge: alpha is not a retired app")),
        ("unknown", Ok("")),
        (
            "ghost",
            Ok("left alone: app-ghost is an account drydock has no record of\n"),
        ),
    ];
    for (name, answer) in rows {
        let (result, printed) = run_purge(&world, name);

        match answer {
            Ok(line) => {
                result.unwrap();
                assert_eq!(printed, line, "{name}");
            }
            Err(message) => {
                assert_eq!(result.unwrap_err().message, message, "{name}");
                assert_eq!(printed, "", "{name}");
            }
        }
    }

    assert!(calls_of(&world, "userdel").is_empty());
    assert_eq!(world.snapshot(), before);
}

#[test]
fn a_purge_refuses_an_account_whose_uid_is_not_the_one_the_state_recorded() {
    let world = retired_hearth();
    let passwd = world.paths.passwd();
    let text = fs::read_to_string(&passwd).unwrap();
    fs::write(
        &passwd,
        text.replace("app-hearth:x:51391:51391", "app-hearth:x:1234:1234"),
    )
    .unwrap();
    let before = world.snapshot();

    let (result, printed) = run_purge(&world, "hearth");

    assert_eq!(
        result.unwrap_err().message,
        "purge: app-hearth has uid 1234, the state recorded 51391: it is not deleted"
    );
    assert_eq!(printed, "");
    assert!(calls_of(&world, "userdel").is_empty());
    assert_eq!(world.snapshot(), before);
}

#[test]
fn a_failed_userdel_stops_the_purge_naming_the_account() {
    let world = retired_hearth();
    world.fail("userdel");

    let (result, printed) = run_purge(&world, "hearth");

    assert_eq!(result.unwrap_err().message, "userdel app-hearth failed");
    assert_eq!(printed, "");
    assert!(world.root.join("home/app-hearth").exists());
    assert!(world.has_account("app-hearth"));
}

const HASH: &str = "ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

fn run_set_hash(world: &World, arg: &str) -> (drydock_core::error::Result<()>, String) {
    let hash = parse_hash_arg(arg).unwrap();
    let mut out = Vec::new();
    let result = set_hash(&world.paths, &world.runner(), &hash, &mut out);
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn set_hash_records_the_hash_once_whichever_way_it_is_written() {
    let world = applied(&["alpha"]);
    let mut expected = world.state_json();

    let (result, printed) = run_set_hash(&world, HASH);
    result.unwrap();
    assert_eq!(printed, format!("hash sha256:{HASH}\n"));
    expected["cloudflare_hash"] = format!("sha256:{HASH}").into();
    assert_eq!(world.state_json(), expected);
    world.assert_state_shape();

    for again in [HASH.to_owned(), format!("sha256:{HASH}")] {
        let before = world.snapshot();
        let (result, printed) = run_set_hash(&world, &again);
        result.unwrap();
        assert_eq!(printed, "", "{again}");
        assert_eq!(world.snapshot(), before, "{again}");
    }
}

#[test]
fn set_hash_needs_a_state() {
    let world = World::new();

    let (result, _) = run_set_hash(&world, HASH);

    assert_eq!(
        result.unwrap_err().message,
        "set-hash: no state yet; run apply first"
    );
}

#[test]
fn a_hash_argument_is_64_lowercase_hex_digits_with_or_without_the_prefix() {
    let rows = [
        (HASH.to_owned(), true),
        (format!("sha256:{HASH}"), true),
        (HASH.to_uppercase(), false),
        (HASH[1..].to_owned(), false),
        (format!("{HASH}a"), false),
        (format!("sha512:{HASH}"), false),
        (String::new(), false),
        (format!("{HASH}\n"), false),
    ];
    for (arg, valid) in rows {
        match parse_hash_arg(&arg) {
            Ok(hash) => {
                assert!(valid, "{arg:?}");
                assert_eq!(
                    hash,
                    CloudflareHash::try_from(format!("sha256:{HASH}")).unwrap()
                );
            }
            Err(error) => {
                assert!(!valid, "{arg:?}");
                assert_eq!(error.code, 2, "{arg:?}");
            }
        }
    }
}
