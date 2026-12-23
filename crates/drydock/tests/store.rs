//! What every `Store` does, asked of each implementation: the same scenarios run on the
//! in-memory store and on the 1Password store over the stateful stand-in `op`.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::collections::BTreeSet;

use common::FakeOp;
use drydock::model::{MacFile, VolumeFile};
use drydock::store::{MemoryStore, OnePasswordStore, StateFile, Store, VolumeWrite, Want, Write};
use drydock_core::types::{Forward, MacName, Package, Profile, ServerName, SshPort, VolumeName};
use support::{free_volume, server, settings, volume, volume_state};
use vault::VAULT_OP;

fn name(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

fn volume_name(name: &str) -> VolumeName {
    VolumeName::try_from(name.to_owned()).unwrap()
}

fn volume_write(record: VolumeFile, state: Option<StateFile>) -> VolumeWrite {
    VolumeWrite {
        volume: volume_name("pgdata"),
        record,
        state,
    }
}

fn wanting_volumes(names: &[&str]) -> Want {
    Want {
        volume_states: names.iter().map(|n| volume_name(n)).collect(),
        ..Want::default()
    }
}

// Spread over lines, with blank lines at the end: the bytes must come back exactly as given.
fn state(serial: u64, lineage: &str) -> StateFile {
    let text = format!(
        "{{\n  \"serial\": {serial},\n  \"lineage\": \"{lineage}\",\n  \"x\":  [1,2]\n}}\n\n"
    );
    StateFile::parse(text.into_bytes()).unwrap()
}

fn wanting(names: &[&str]) -> Want {
    Want {
        states: names.iter().map(|n| name(n)).collect::<BTreeSet<_>>(),
        ..Want::default()
    }
}

// Each store is loaded first, as the engine always does before it writes.
fn each_store(scenario: impl Fn(&dyn Store)) {
    each_store_with(true, scenario);
}

fn each_store_with(loaded: bool, scenario: impl Fn(&dyn Store)) {
    let vault = FakeOp::new(&[]);
    vault.script("op", VAULT_OP);
    let stores: [Box<dyn Store>; 2] = [
        Box::new(MemoryStore::new()),
        Box::new(OnePasswordStore::new(vault.child())),
    ];
    for store in stores {
        if loaded {
            store.load(&wanting(&[])).unwrap();
        }
        scenario(&*store);
    }
}

#[test]
fn a_store_that_was_never_written_holds_no_settings_and_no_server() {
    each_store(|store| {
        let held = store.load(&wanting(&[])).unwrap();

        assert!(held.settings.is_none());
        assert!(held.servers.is_empty());
    });
}

#[test]
fn a_server_cannot_be_written_before_the_settings_are_saved() {
    each_store(|store| {
        let refused = store
            .write(Write {
                server: name("orchard"),
                record: server(),
                state: Some(state(1, "abc")),
            })
            .unwrap_err();

        assert_eq!(
            refused.to_string(),
            "the settings are saved before a server is written"
        );
    });
}

#[test]
fn saved_settings_are_loaded_as_saved() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();

        let held = store.load(&wanting(&[])).unwrap();

        assert_eq!(held.settings, Some(settings()));
    });
}

#[test]
fn a_server_written_with_its_state_loads_with_its_record_marks_and_version() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        store
            .write(Write {
                server: name("orchard"),
                record: server(),
                state: Some(state(7, "abc")),
            })
            .unwrap();

        let held = store.load(&wanting(&[])).unwrap();

        let row = &held.servers[&name("orchard")];
        assert_eq!(row.record, server());
        assert_eq!((row.state_serial, row.state_lineage.as_str()), (7, "abc"));
        assert_eq!(row.version, 1);
    });
}

#[test]
fn the_state_comes_back_byte_for_byte_and_only_for_the_servers_wanted() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        for server_name in ["orchard", "vine"] {
            store
                .write(Write {
                    server: name(server_name),
                    record: server(),
                    state: Some(state(3, server_name)),
                })
                .unwrap();
        }

        let held = store.load(&wanting(&["vine"])).unwrap();

        assert!(held.servers[&name("orchard")].state.is_none());
        assert_eq!(
            held.servers[&name("vine")].state.as_ref().unwrap().bytes(),
            state(3, "vine").bytes()
        );
    });
}

#[test]
fn a_write_without_a_state_changes_the_record_and_keeps_the_state() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        let mut smaller = server();
        smaller.apps.pop_first();
        for (record, state) in [(server(), Some(state(4, "kept"))), (smaller.clone(), None)] {
            store
                .write(Write {
                    server: name("orchard"),
                    record,
                    state,
                })
                .unwrap();
        }

        let held = store.load(&wanting(&["orchard"])).unwrap();

        let row = &held.servers[&name("orchard")];
        assert_eq!(row.record, smaller);
        assert_eq!(
            row.state.as_ref().unwrap().bytes(),
            state(4, "kept").bytes()
        );
        assert_eq!(row.version, 2);
    });
}

#[test]
fn a_write_with_a_state_replaces_it_and_its_marks() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        for serial in [1, 2] {
            store
                .write(Write {
                    server: name("orchard"),
                    record: server(),
                    state: Some(state(serial, "abc")),
                })
                .unwrap();
        }

        let held = store.load(&wanting(&["orchard"])).unwrap();

        let row = &held.servers[&name("orchard")];
        assert_eq!((row.state_serial, row.state_lineage.as_str()), (2, "abc"));
        assert_eq!(row.state.as_ref().unwrap().bytes(), state(2, "abc").bytes());
        assert_eq!(row.version, 2);
    });
}

// What happens between the write of the row and the write that is refused: nothing, a load that
// makes the store learn the row from the vault again, or a write of the record alone.
type Between = fn(&dyn Store);

// A state's serial and lineage.
type Marks = (u64, &'static str);

fn nothing(_: &dyn Store) {}

fn a_load_again(store: &dyn Store) {
    store.load(&wanting(&[])).unwrap();
}

fn a_write_without_a_state(store: &dyn Store) {
    store
        .write(Write {
            server: name("orchard"),
            record: server(),
            state: None,
        })
        .unwrap();
}

#[test]
fn a_state_older_than_the_row_holds_or_of_another_lineage_is_refused_and_the_row_stays() {
    let rows: [(&str, Between, Marks, bool, Marks); 6] = [
        (
            "a lower serial of the lineage",
            nothing,
            (1, "abc"),
            false,
            (2, "abc"),
        ),
        (
            "the same serial, a retry",
            nothing,
            (2, "abc"),
            true,
            (2, "abc"),
        ),
        ("a higher serial", nothing, (3, "abc"), true, (3, "abc")),
        ("another lineage", nothing, (9, "def"), false, (2, "abc")),
        (
            "a lower serial after the store was loaded again",
            a_load_again,
            (1, "abc"),
            false,
            (2, "abc"),
        ),
        (
            "a lower serial after a write that carried no state",
            a_write_without_a_state,
            (1, "abc"),
            false,
            (2, "abc"),
        ),
    ];
    for (case, between, (serial, lineage), accepted, expected) in rows {
        each_store(|store| {
            store.save_settings(&settings()).unwrap();
            let write = |serial, lineage| Write {
                server: name("orchard"),
                record: server(),
                state: Some(state(serial, lineage)),
            };
            store.write(write(2, "abc")).unwrap();
            between(store);

            let result = store.write(write(serial, lineage));

            assert_eq!(result.is_ok(), accepted, "{case}");
            let held = store.load(&wanting(&["orchard"])).unwrap();
            let row = &held.servers[&name("orchard")];
            assert_eq!(
                (row.state_serial, row.state_lineage.as_str()),
                expected,
                "{case}"
            );
            assert_eq!(
                row.state.as_ref().unwrap().bytes(),
                state(expected.0, expected.1).bytes(),
                "{case}"
            );
        });
    }
}

#[test]
fn the_first_write_of_a_server_must_carry_its_state() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();

        let refused = store
            .write(Write {
                server: name("orchard"),
                record: server(),
                state: None,
            })
            .unwrap_err();

        assert_eq!(
            refused.to_string(),
            "the first write of a server carries its state"
        );
        assert!(store.load(&wanting(&[])).unwrap().servers.is_empty());
    });
}

#[test]
fn a_forgotten_server_is_gone() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        store
            .write(Write {
                server: name("orchard"),
                record: server(),
                state: Some(state(1, "abc")),
            })
            .unwrap();

        store.forget(&name("orchard")).unwrap();

        assert!(store.load(&wanting(&[])).unwrap().servers.is_empty());
    });
}

#[test]
fn forgetting_a_server_that_is_not_there_is_no_error() {
    each_store(|store| {
        store.forget(&name("orchard")).unwrap();
    });
}

#[test]
fn each_macs_record_loads_as_written_and_a_second_write_replaces_it() {
    let mac = |n: &str| MacName::try_from(n.to_owned()).unwrap();
    let wanting_mac = |n: &str| Want {
        mac: Some(mac(n)),
        ..Want::default()
    };
    each_store(|store| {
        assert_eq!(store.load(&wanting_mac("desk1")).unwrap().mac, None);
        let first = MacFile {
            profiles: vec![Profile::Identity, Profile::Private],
            packages: vec![Package::try_from("tlaplus".to_owned()).unwrap()],
            port: Some(SshPort::try_from("2200".to_owned()).unwrap()),
            forwards: vec![Forward::try_from("localhost:*".to_owned()).unwrap()],
            refused: None,
        };
        let second = MacFile {
            profiles: vec![Profile::Desk],
            ..first.clone()
        };
        store.write_mac(&mac("desk2"), &first).unwrap();

        for record in [first.clone(), second] {
            store.write_mac(&mac("desk1"), &record).unwrap();

            assert_eq!(store.load(&wanting_mac("desk1")).unwrap().mac, Some(record));
        }
        assert_eq!(store.load(&wanting_mac("desk2")).unwrap().mac, Some(first));
    });
}

#[test]
fn nothing_is_written_before_the_store_is_loaded() {
    each_store_with(false, |store| {
        let record = Write {
            server: name("orchard"),
            record: server(),
            state: Some(state(1, "abc")),
        };

        let refused = [
            store.save_settings(&settings()).unwrap_err(),
            store.write(record).unwrap_err(),
            store.forget(&name("orchard")).unwrap_err(),
            store
                .write_volume(volume_write(volume(), Some(volume_state(1, "abc"))))
                .unwrap_err(),
            store.forget_volume(&volume_name("pgdata")).unwrap_err(),
            store
                .write_mac(
                    &MacName::try_from("desk1".to_owned()).unwrap(),
                    &MacFile::default(),
                )
                .unwrap_err(),
        ];

        for refusal in refused {
            assert_eq!(refusal.to_string(), "load the store before writing to it");
        }
    });
}

#[test]
fn a_volume_written_with_its_state_loads_with_its_record_marks_and_version_and_the_state_when_wanted()
 {
    each_store(|store| {
        for held in ["pgdata", "scratch"] {
            store
                .write_volume(VolumeWrite {
                    volume: volume_name(held),
                    record: volume(),
                    state: Some(volume_state(7, held)),
                })
                .unwrap();
        }

        let held = store.load(&wanting_volumes(&["pgdata"])).unwrap();

        let row = &held.volumes[&volume_name("pgdata")];
        assert_eq!(row.record, volume());
        assert_eq!(
            (row.state_serial, row.state_lineage.as_str()),
            (7, "pgdata")
        );
        assert_eq!(row.version, 1);
        assert_eq!(
            row.state.as_ref().unwrap().bytes(),
            volume_state(7, "pgdata").bytes()
        );
        assert!(held.volumes[&volume_name("scratch")].state.is_none());
        assert!(held.servers.is_empty());
    });
}

#[test]
fn a_volume_write_without_a_state_changes_the_record_and_keeps_the_state() {
    each_store(|store| {
        store
            .write_volume(volume_write(volume(), Some(volume_state(4, "kept"))))
            .unwrap();
        store
            .write_volume(volume_write(free_volume(), None))
            .unwrap();

        let held = store.load(&wanting_volumes(&["pgdata"])).unwrap();

        let row = &held.volumes[&volume_name("pgdata")];
        assert_eq!(row.record, free_volume());
        assert_eq!(
            row.state.as_ref().unwrap().bytes(),
            volume_state(4, "kept").bytes()
        );
        assert_eq!(row.version, 2);
    });
}

#[test]
fn a_volume_state_older_than_the_row_holds_or_of_another_lineage_is_refused_and_the_row_stays() {
    let rows: [(&str, Marks, bool, Marks); 4] = [
        ("a lower serial", (1, "abc"), false, (2, "abc")),
        ("the same serial, a retry", (2, "abc"), true, (2, "abc")),
        ("a higher serial", (3, "abc"), true, (3, "abc")),
        ("another lineage", (9, "def"), false, (2, "abc")),
    ];
    for (case, (serial, lineage), accepted, expected) in rows {
        each_store(|store| {
            store
                .write_volume(volume_write(volume(), Some(volume_state(2, "abc"))))
                .unwrap();

            let result =
                store.write_volume(volume_write(volume(), Some(volume_state(serial, lineage))));

            assert_eq!(result.is_ok(), accepted, "{case}");
            let held = store.load(&wanting_volumes(&["pgdata"])).unwrap();
            let row = &held.volumes[&volume_name("pgdata")];
            assert_eq!(
                (row.state_serial, row.state_lineage.as_str()),
                expected,
                "{case}"
            );
            assert_eq!(
                row.state.as_ref().unwrap().bytes(),
                volume_state(expected.0, expected.1).bytes(),
                "{case}"
            );
        });
    }
}

#[test]
fn a_volume_write_without_the_volume_in_its_state_or_a_first_write_without_a_state_is_refused() {
    let without = || {
        StateFile::parse(b"{\"serial\": 3, \"lineage\": \"abc\", \"resources\": []}".to_vec())
            .unwrap()
    };
    let lost = "the state to write for volume pgdata does not hold the volume: it is not stored";
    let first = "the first write of a volume carries its state";
    // (case, whether the row exists, whether the write carries a state without the volume, what is said)
    for (case, exists, carries, said) in [
        ("a row's state that lost the volume", true, true, lost),
        ("a first write that lost it", false, true, lost),
        ("a first write with no state", false, false, first),
    ] {
        each_store(|store| {
            if exists {
                store
                    .write_volume(volume_write(volume(), Some(volume_state(2, "abc"))))
                    .unwrap();
            }
            let state = carries.then(without);

            let refused = store
                .write_volume(volume_write(volume(), state))
                .unwrap_err();

            assert_eq!(refused.to_string(), said, "{case}");
            let held = store.load(&wanting_volumes(&["pgdata"])).unwrap();
            assert_eq!(
                held.volumes
                    .get(&volume_name("pgdata"))
                    .map(|row| row.state_serial),
                exists.then_some(2),
                "{case}"
            );
        });
    }
}

#[test]
fn a_volume_and_a_server_of_one_name_are_two_rows_and_forgetting_one_keeps_the_other() {
    each_store(|store| {
        store.save_settings(&settings()).unwrap();
        store
            .write(Write {
                server: name("pgdata"),
                record: server(),
                state: Some(state(1, "abc")),
            })
            .unwrap();
        store
            .write_volume(volume_write(volume(), Some(volume_state(1, "abc"))))
            .unwrap();

        store.forget_volume(&volume_name("pgdata")).unwrap();

        let held = store.load(&wanting_volumes(&[])).unwrap();
        assert!(held.volumes.is_empty());
        assert!(held.servers.contains_key(&name("pgdata")));
    });
}
