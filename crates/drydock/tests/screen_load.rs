//! What Home is made of: the rows of what the store holds, and the unlock worker's one read of
//! the operator item. Stand-ins for `op`; the store is in memory or the vault stand-in.

mod common;
mod screen_rig;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::time::Duration;

use common::{FakeOp, NO_WAIT, stepping, wait};
use drydock::model::ServerFile;
use drydock::operator::read_item;
use drydock::screen::{Home, read_home};
use drydock::store::{ServerRow, Snapshot, StateFile, Store, VolumeRow, Want, Write};
use drydock_core::types::{DeployKey, EnvironmentId, VolumeName};
use serde_json::json;

use screen_rig::{
    CountingStore, fill, memory_store, named, op_calls, operator_op, operator_op_after, record,
    vault_op_calls, vault_store,
};
use support::settings;

const NOT_AN_ITEM: &str = "[ERROR] \"operator\" isn't an item in the \"drydock\" vault.\n";
const NOT_A_VAULT: &str = "[ERROR] \"drydock\" isn't a vault in this account.\n";

fn snapshot(with_settings: bool, servers: &[(&str, ServerFile)]) -> Snapshot {
    Snapshot {
        settings: with_settings.then(settings),
        servers: servers
            .iter()
            .map(|(name, record)| {
                let row = ServerRow {
                    record: record.clone(),
                    state_serial: 1,
                    state_lineage: "l".to_owned(),
                    version: 1,
                    state: None,
                    attached_serial: None,
                };
                (named(name), row)
            })
            .collect(),
        volumes: Default::default(),
        cloudflare_item: false,
        kept_tokens: Default::default(),
        login_notes: Default::default(),
    }
}

// Each server as `name|address`, its apps after it as `  name|address|port`.
fn rows(home: &Home) -> Vec<String> {
    let mut rows = Vec::new();
    for server in &home.servers {
        rows.push(format!("{}|{}", server.name, server.address));
        for app in &server.apps {
            rows.push(format!("  {}|{}|{}", app.name, app.address, app.port));
        }
    }
    rows
}

fn bare() -> ServerFile {
    record(json!({}))
}

#[test]
fn home_lists_each_server_with_the_region_and_size_it_was_made_with_in_name_order() {
    let cases = [
        (
            "one server",
            vec![("orchard", bare())],
            vec!["orchard|region sgp, size vc2-1c-2gb"],
        ),
        ("no servers", vec![], vec![]),
        (
            "servers in the order of their names",
            vec![("orchard", bare()), ("harbor", bare())],
            vec![
                "harbor|region sgp, size vc2-1c-2gb",
                "orchard|region sgp, size vc2-1c-2gb",
            ],
        ),
    ];

    for (case, servers, expected) in cases {
        let home = Home::from_snapshot(&snapshot(true, &servers), "drydock");

        assert_eq!(rows(&home), expected, "{case}");
    }
}

#[test]
fn a_servers_row_carries_its_region_size_and_host_key_for_its_page() {
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee";
    let mut orchard = bare();
    orchard.host_key = Some(DeployKey::try_from(key.to_owned()).unwrap());

    let home = Home::from_snapshot(&snapshot(true, &[("orchard", orchard)]), "drydock");

    let row = &home.servers[0];
    assert_eq!(
        (row.region.as_str(), row.size.as_str()),
        ("sgp", "vc2-1c-2gb")
    );
    assert_eq!(row.host_key.as_ref().map(|k| k.as_str()), Some(key));
}

#[test]
fn home_lists_each_volume_of_the_store_with_its_server_its_instance_or_free_in_name_order() {
    let volume = |name: &str, record: serde_json::Value| {
        let row = VolumeRow {
            record: serde_json::from_value(record).unwrap(),
            state_serial: 1,
            state_lineage: "l".to_owned(),
            version: 1,
            state: None,
            attached_serial: None,
        };
        (VolumeName::try_from(name.to_owned()).unwrap(), row)
    };
    let snapshot = Snapshot {
        volumes: [
            volume(
                "scratch",
                json!({"region": "ewr", "size_gb": 100, "kind": "standard", "mount_id": "scratch"}),
            ),
            volume(
                "pgdata",
                json!({"region": "sgp", "size_gb": 40, "kind": "performance", "mount_id": "pgdata",
                       "instance": "6f1c", "server": "orchard"}),
            ),
            volume(
                "data1",
                json!({"region": "sgp", "size_gb": 40, "kind": "performance", "mount_id": "data1",
                       "instance": "inst-1"}),
            ),
            volume(
                "old",
                json!({"region": "sgp", "size_gb": 40, "kind": "performance", "mount_id": "old",
                       "server": "gone"}),
            ),
        ]
        .into(),
        ..snapshot(true, &[])
    };

    let home = Home::from_snapshot(&snapshot, "drydock");

    let listed: Vec<String> = home
        .volumes
        .iter()
        .map(|v| {
            let server = match (&v.server, &v.was_on) {
                (Some(server), _) => server.clone(),
                (None, Some(was)) => format!("free, was on {was}"),
                (None, None) => "free".to_owned(),
            };
            format!(
                "{}|{}|{}|{:?}|{server}",
                v.name, v.region, v.size_gb, v.kind
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            "data1|sgp|40|Performance|instance inst-1",
            "old|sgp|40|Performance|free, was on gone",
            "pgdata|sgp|40|Performance|orchard",
            "scratch|ewr|100|Standard|free"
        ]
    );
}

#[test]
fn home_names_the_vault_and_carries_the_defaults_and_the_tailnet_of_the_settings_when_there_are_some()
 {
    let cases = [
        (
            "with settings",
            true,
            Some(settings().defaults),
            Some(settings().tailnet),
        ),
        ("without settings", false, None, None),
    ];

    for (case, with_settings, defaults, tailnet) in cases {
        let home = Home::from_snapshot(&snapshot(with_settings, &[]), "ops");

        assert_eq!(
            (home.vault.as_str(), home.note, home.defaults, home.tailnet),
            ("ops", None, defaults, tailnet),
            "{case}"
        );
    }
}

#[test]
fn an_apps_address_is_its_public_name_else_its_private_one_and_apps_run_in_name_order() {
    let apps = json!({
        "tally": {"port": 19000, "public": "tally.example.org", "secrets": []},
        "lantern": {"port": 18000, "private": "lantern", "secrets": []},
        "both": {"port": 17000, "public": "both.example.org", "private": "both", "secrets": []},
        "bare": {"port": 16000, "secrets": []},
    });
    let servers = [("harbor", record(apps))];

    let with_tailnet = Home::from_snapshot(&snapshot(true, &servers), "drydock");
    let without = Home::from_snapshot(&snapshot(false, &servers), "drydock");

    assert_eq!(
        rows(&with_tailnet)[1..],
        [
            "  bare||16000",
            "  both|public   both.example.org|17000",
            "  lantern|private  lantern.example-tailnet.ts.net|18000",
            "  tally|public   tally.example.org|19000",
        ]
    );
    // No settings, no tailnet to name: the service alone.
    assert_eq!(rows(&without)[3], "  lantern|private  lantern|18000");
}

#[test]
fn reading_home_is_one_load_of_what_the_store_holds_and_nothing_else() {
    let held = memory_store(&["orchard"]);
    let store = CountingStore::over(&held);

    let home = Home::read(&store, "drydock").unwrap();

    assert_eq!(rows(&home), ["orchard|region sgp, size vc2-1c-2gb"]);
    assert_eq!(
        (store.calls(), store.wants()),
        (vec!["load"], vec![Want::default()])
    );
}

#[test]
fn a_store_that_cannot_be_read_is_the_stores_own_error_not_an_empty_home() {
    let held = memory_store(&[]);
    let store = CountingStore::over(&held).failing_loads_after(0);

    let read = Home::read(&store, "drydock");

    assert_eq!(read.unwrap_err().message, "boom");
}

#[test]
fn reading_home_from_the_vault_costs_two_op_calls_and_one_when_the_vault_holds_nothing() {
    // (op calls of the read, servers read, whether defaults were read)
    fn read_of(held: &[&str]) -> (usize, usize, bool) {
        let fake = FakeOp::new(&[]);
        let store = vault_store(&fake, vault::VAULT_OP);
        if !held.is_empty() {
            fill(&store, held);
        }
        let before = vault_op_calls(&fake);

        let home = Home::read(&store, "drydock").unwrap();

        (
            vault_op_calls(&fake) - before,
            home.servers.len(),
            home.defaults.is_some(),
        )
    }

    assert_eq!(read_of(&["orchard"]), (2, 1, true));
    assert_eq!(read_of(&[]), (1, 0, false));
}

#[test]
fn the_operator_item_is_read_before_the_store_and_the_home_names_the_vault_of_the_client() {
    let fake = operator_op(&[("vultr api key", "vk1")]);
    let client = fake.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]);
    let held = memory_store(&["orchard"]);
    let store = CountingStore::over(&held);
    let mut waited = false;

    let (home, item) = read_home(&client, &store, |_| waited = true)
        .unwrap()
        .unwrap();

    assert_eq!(home.vault, "ops");
    assert_eq!(rows(&home), ["orchard|region sgp, size vc2-1c-2gb"]);
    assert!(item.field("vultr api key").is_ok());
    assert_eq!((op_calls(&fake), store.loads(), waited), (2, 1, false));
}

#[test]
fn no_operator_item_is_no_home_and_the_store_is_not_asked() {
    // (whether the answer is none, op calls, store calls)
    fn answer_to(stderr: &str) -> (bool, usize, Vec<&'static str>) {
        let fake = FakeOp::new(&[("", stderr, 1)]);
        // A vault with the settings item and no operator item: a first start that stopped.
        let held = memory_store(&[]);
        let store = CountingStore::over(&held);

        let answer = read_home(&fake.child(), &store, |_| {}).unwrap();

        (answer.is_none(), op_calls(&fake), store.calls())
    }

    assert_eq!(answer_to(NOT_AN_ITEM), (true, 1, vec![]));
    assert_eq!(answer_to(NOT_A_VAULT), (true, 1, vec![]));
}

#[test]
fn the_wait_for_an_approval_is_told_to_the_caller_and_the_home_is_read_after_it() {
    // Two unanswered prompts before the operator item answers.
    let fake = operator_op_after(2, &[]);
    let client = fake
        .client(wait(60_000, 50), &[])
        .with_clock(stepping(10_000));
    let held = memory_store(&[]);
    let mut left = Vec::new();

    let read = read_home(&client, &held, |time| left.push(time)).unwrap();

    assert!(read.is_some());
    assert_eq!(left, [Duration::from_secs(50), Duration::from_secs(40)]);
}

#[test]
fn a_store_that_cannot_be_read_is_an_error_even_when_the_operator_item_was_read() {
    let fake = operator_op(&[]);
    let held = memory_store(&[]);
    let store = CountingStore::over(&held).failing_loads_after(0);

    let read = read_home(&fake.child(), &store, |_| {});

    assert_eq!(read.err().unwrap().message, "boom");
}

#[test]
fn the_item_a_first_start_just_made_is_read_in_two_op_calls() {
    let fake = operator_op(&[("vultr api key", "vk1")]);

    let item = read_item(&fake.child()).unwrap();

    assert!(item.field("vultr api key").is_ok());
    assert_eq!(op_calls(&fake), 2);
}

#[test]
fn a_vault_without_the_operator_item_says_the_first_start_is_not_done() {
    let fake = FakeOp::new(&[("", NOT_AN_ITEM, 1)]);

    let error = read_item(&fake.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]))
        .err()
        .unwrap();

    assert_eq!(
        error.message,
        "there is no operator item in vault ops: the first start has not been done (run drydock with no arguments to do it)"
    );
}

#[test]
fn the_operator_item_and_the_store_make_four_op_calls_between_them_to_read_home() {
    let fake = operator_op(&[]);
    let store = vault_store(&fake, vault::VAULT_OP);
    fill(&store, &["orchard"]);
    let calls = || op_calls(&fake) + vault_op_calls(&fake);
    let before = calls();
    let client = fake.child();

    read_home(&client, &store, |_| {}).unwrap().unwrap();

    assert_eq!(calls() - before, 4);
}

#[test]
fn home_says_whether_the_vault_holds_the_cloudflare_item_from_the_same_two_op_calls() {
    // (op calls of the read, what Home says of the item)
    fn read_of(with_item: bool) -> (usize, bool) {
        let fake = FakeOp::new(&[]);
        let store = vault_store(&fake, vault::VAULT_OP);
        fill(&store, &["orchard"]);
        if with_item {
            // An item the owner's first start made: not one of the store's records.
            let item = fake.path().parent().unwrap().join("vault/vault/cf");
            std::fs::create_dir_all(&item).unwrap();
            for (file, text) in [
                ("title", "cloudflare"),
                ("category", "API Credential"),
                ("tags", ""),
                ("version", "1"),
                ("fields", ""),
            ] {
                std::fs::write(item.join(file), format!("{text}\n")).unwrap();
            }
        }
        let before = vault_op_calls(&fake);

        let home = Home::read(&store, "drydock").unwrap();

        (vault_op_calls(&fake) - before, home.cloudflare_item)
    }

    assert_eq!(read_of(true), (2, true));
    assert_eq!(read_of(false), (2, false));
}

#[test]
fn home_says_which_environment_each_app_has_and_which_its_kept_token_is_for_from_the_same_two_op_calls()
 {
    let fake = FakeOp::new(&[]);
    let store = vault_store(&fake, vault::VAULT_OP);
    fill(&store, &[]);
    let app = |port: u16, environment: Option<&str>| json!({"port": port, "private": "x", "secrets": [], "environment": environment});
    let record = record(json!({
        "bare": app(18080, None), "kept": app(18081, Some("env1")), "waits": app(18082, Some("env2")),
    }));
    let state = StateFile::parse(br#"{"serial":1,"lineage":"l","resources":[]}"#.to_vec());
    store
        .write(Write {
            server: named("orchard"),
            record,
            state: Some(state.unwrap()),
        })
        .unwrap();
    let vault = fake.path().parent().unwrap().join("vault/vault");
    // The last is of a server there is none of, and one is not as drydock keeps it.
    for (id, title, field) in [
        ("t1", "service account orchard kept", "environment\tenv1"),
        ("t2", "service account orchard waits", "note\tx"),
        ("t3", "service account harbor kept", "environment\tenv3"),
    ] {
        std::fs::create_dir_all(vault.join(id)).unwrap();
        for (file, text) in [
            ("title", title),
            ("category", "Secure Note"),
            ("tags", "drydock"),
            ("version", "1"),
            ("fields", &format!("service account\t{field}")),
        ] {
            std::fs::write(vault.join(id).join(file), format!("{text}\n")).unwrap();
        }
    }
    let before = vault_op_calls(&fake);

    let home = Home::read(&store, "drydock").unwrap();

    assert_eq!(vault_op_calls(&fake) - before, 2);
    let said: Vec<_> = (home.servers[0].apps.iter())
        .map(|app| {
            let id = |id: &Option<EnvironmentId>| id.as_ref().map(ToString::to_string);
            (app.name.as_str(), id(&app.environment), id(&app.token_for))
        })
        .collect();
    let env = |id: &str| Some(id.to_owned());
    let row = &home.servers[0].apps[0];
    let private = Some("x.example-tailnet.ts.net".to_owned());
    assert_eq!((&row.private, &row.public), (&private, &None));
    assert_eq!(
        said,
        [
            ("bare", None, None),
            ("kept", env("env1"), env("env1")),
            ("waits", env("env2"), None),
        ]
    );
}
