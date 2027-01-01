//! The calls the 1Password store makes, through a stand-in `op` that keeps a vault and
//! refuses what the real one would misread. What the store does as a `Store` is in `store.rs`.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use common::{FakeOp, NO_WAIT, runner_of};
use drydock::op::OpClient;
use drydock::store::{OnePasswordStore, StateFile, Store, VolumeWrite, Want, Write};
use drydock_core::types::{ServerName, VolumeName};
use support::{free_volume, server, settings, volume, volume_state};
use vault::VAULT_OP;

const STATE: &str = "{\n  \"serial\": 5,\n  \"lineage\": \"abc\",\n  \"key\": \"s3cret\"\n}";

struct Rig {
    fake: FakeOp,
    store: OnePasswordStore,
}

fn rig() -> Rig {
    let fake = FakeOp::new(&[]);
    fake.script("op", VAULT_OP);
    let store = OnePasswordStore::new(fake.child());
    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    Rig { fake, store }
}

fn orchard() -> ServerName {
    ServerName::try_from("orchard".to_owned()).unwrap()
}

fn state(text: &str) -> StateFile {
    StateFile::parse(text.as_bytes().to_vec()).unwrap()
}

fn write(rig: &Rig, record: drydock::model::ServerFile, state: Option<StateFile>) {
    rig.store
        .write(Write {
            server: orchard(),
            record,
            state,
        })
        .unwrap();
}

fn vault_dir(rig: &Rig) -> PathBuf {
    rig.fake.path().parent().unwrap().join("vault")
}

// The id the stand-in gave the item titled `title`: the name of its folder.
fn id_of(rig: &Rig, title: &str) -> String {
    fs::read_dir(vault_dir(rig))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|dir| fs::read_to_string(dir.join("title")).is_ok_and(|t| t.trim() == title))
        .map(|dir| dir.file_name().unwrap().to_string_lossy().into_owned())
        .unwrap()
}

// An item the owner made by hand under the id `id`, which no load of the rig saw.
fn plant(rig: &Rig, id: &str, title: &str, tag: &str) {
    let dir = vault_dir(rig).join(id);
    fs::create_dir_all(&dir).unwrap();
    for (file, text) in [
        ("title", title),
        ("category", "Server"),
        ("tags", tag),
        ("version", "1"),
        ("fields", ""),
    ] {
        fs::write(dir.join(file), format!("{text}\n")).unwrap();
    }
}

impl Rig {
    fn calls(&self) -> usize {
        self.fake.recorded("count").unwrap().trim().parse().unwrap()
    }

    fn argv(&self, call: usize) -> Vec<String> {
        let args = self.fake.recorded(&format!("argv.{call}")).unwrap();
        args.lines().map(str::to_owned).collect()
    }

    fn stdin(&self, call: usize) -> String {
        self.fake.recorded(&format!("stdin.{call}")).unwrap()
    }

    // What the call was given as the file at /dev/fd/3.
    fn file(&self, call: usize) -> Option<String> {
        self.fake.recorded(&format!("fd3.{call}"))
    }
}

#[test]
fn a_load_is_two_calls_and_a_third_for_the_states_however_many_are_wanted() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let vine = ServerName::try_from("vine".to_owned()).unwrap();
    rig.store
        .write(Write {
            server: vine.clone(),
            record: server(),
            state: Some(state(&STATE.replace("abc", "def"))),
        })
        .unwrap();
    let before = rig.calls();

    let mut loaded = None;
    for (wanted, calls) in [
        (vec![], 2),
        (vec![orchard()], 3),
        (vec![orchard(), vine.clone()], 3),
    ] {
        let at = rig.calls();
        loaded = Some(
            rig.store
                .load(&Want {
                    states: wanted.into_iter().collect(),
                    ..Want::default()
                })
                .unwrap(),
        );

        assert_eq!(rig.calls() - at, calls);
    }

    assert_eq!(
        rig.argv(before + 1),
        ["item", "list", "--vault", "drydock", "--format", "json"]
    );
    assert_eq!(
        rig.argv(before + 2),
        ["item", "get", "-", "--format", "json", "--reveal"]
    );
    assert_eq!(rig.argv(before + 5), ["inject"]);
    assert_eq!(rig.stdin(before + 8).matches("op://drydock/").count(), 2);
    let loaded = loaded.unwrap();
    let lineage = |name: &ServerName| loaded.servers[name].state.as_ref().unwrap().lineage();
    assert_eq!((lineage(&orchard()), lineage(&vine)), ("abc", "def"));
}

#[test]
fn a_field_of_the_settings_item_that_names_no_setting_is_left_alone_not_read_as_a_setting() {
    let rig = rig();
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "settings",
            "--vault",
            "drydock",
            "settings.owner note[text]=keep",
        ],
    );
    let later = OnePasswordStore::new(rig.fake.child());

    let held = later.load(&Want::default()).unwrap();

    assert_eq!(held.settings.unwrap(), settings());
}

#[test]
fn a_server_is_made_with_its_url_its_tag_typed_text_fields_and_its_state_as_a_file() {
    let rig = rig();
    let made = rig.calls() + 1;

    write(&rig, server(), Some(state(STATE)));

    let argv = rig.argv(made);
    assert_eq!(
        argv[..12],
        [
            "item",
            "create",
            "--category",
            "Server",
            "--title",
            "server orchard",
            "--vault",
            "drydock",
            "--tags",
            "drydock",
            "--format",
            "json"
        ]
    );
    assert_eq!(
        argv[12],
        format!("URL=orchard.{}", settings().tailnet.as_str())
    );
    let (attached, typed) = argv[13..].split_last().unwrap();
    assert_eq!(attached, "state[file]=/dev/fd/3");
    assert!(typed.iter().all(|a| a.contains("[text]=")), "{typed:?}");
    assert!(typed.contains(&"machine.region[text]=sgp".to_owned()));
    assert!(typed.contains(&"app lantern.port[text]=18081".to_owned()));
    assert!(typed.contains(&"machine.state serial[text]=5".to_owned()));
    assert!(!argv.iter().any(|a| a.starts_with("--url")));
    assert_eq!(rig.stdin(made), "");
    assert_eq!(rig.file(made).as_deref(), Some(STATE));
}

#[test]
fn an_edit_replaces_the_state_by_a_file_and_never_puts_anything_on_standard_input() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let edited = rig.calls() + 1;
    let newer = STATE.replace("\"serial\": 5", "\"serial\": 6");

    write(&rig, server(), Some(state(&newer)));

    let argv = rig.argv(edited);
    assert_eq!(
        argv[..5],
        [
            "item",
            "edit",
            id_of(&rig, "server orchard").as_str(),
            "--vault",
            "drydock"
        ]
    );
    assert_eq!(argv.last().unwrap(), "state[file]=/dev/fd/3");
    assert!(argv.contains(&"machine.state serial[text]=6".to_owned()));
    assert_eq!(rig.stdin(edited), "");
    assert_eq!(rig.file(edited).as_deref(), Some(newer.as_str()));
}

#[test]
fn an_edit_without_a_state_touches_no_file_and_deletes_the_fields_of_a_removed_app() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let edited = rig.calls() + 1;
    let mut smaller = server();
    smaller.apps.pop_first();

    write(&rig, smaller, None);

    let argv = rig.argv(edited);
    assert!(argv.contains(&"app lantern.port[delete]".to_owned()));
    assert!(argv.contains(&"app lantern.login key[delete]".to_owned()));
    assert!(!argv.iter().any(|a| a.starts_with("state[file]")));
    assert!(!argv.iter().any(|a| a.starts_with("machine.state")));
    assert_eq!(rig.file(edited), None);
}

// `tally` with the service `ui`, private and public.
fn with_a_service() -> drydock::model::ServerFile {
    let mut record = server();
    let service = serde_json::json!({
        "port": 18099, "private": "tally-ui", "public": "tally-ui.example.test"
    });
    let tally = record.apps.get_mut("tally").unwrap();
    let label = "ui".to_owned().try_into().unwrap();
    (tally.services).insert(label, serde_json::from_value(service).unwrap());
    record
}

// An app's section without `secrets` is what drydock 0.10.0 and older refuse the item for.
#[test]
fn a_service_is_a_section_beside_its_apps_that_an_older_drydock_refuses_and_reads_back() {
    let rig = rig();
    let plain = rig.calls() + 1;
    write(&rig, server(), Some(state(STATE)));
    let edited = rig.calls() + 1;

    write(&rig, with_a_service(), None);

    let fields = |call| -> Vec<String> {
        let mut argv = rig.argv(call);
        argv.retain(|a| a.contains("[text]=") && !a.starts_with("machine."));
        argv
    };
    let new: Vec<String> = (fields(edited).into_iter())
        .filter(|field| !fields(plain).contains(field))
        .collect();
    assert_eq!(
        BTreeSet::from_iter(new.iter().map(String::as_str)),
        BTreeSet::from([
            "app tally-ui.port[text]=18099",
            "app tally-ui.private[text]=tally-ui",
            "app tally-ui.public[text]=tally-ui.example.test",
            "app tally-ui.service of[text]=tally",
        ])
    );
    let loaded = rig.store.load(&Want::default()).unwrap();
    assert_eq!(loaded.servers[&orchard()].record, with_a_service());
}

#[test]
fn an_edit_deletes_the_section_of_a_removed_service() {
    let rig = rig();
    write(&rig, with_a_service(), Some(state(STATE)));
    let edited = rig.calls() + 1;

    write(&rig, server(), None);

    let mut deleted = rig.argv(edited);
    deleted.retain(|a| a.ends_with("[delete]"));
    deleted.sort();
    assert_eq!(
        deleted,
        ["port", "private", "public", "service of"]
            .map(|field| format!("app tally-ui.{field}[delete]"))
    );
    let loaded = rig.store.load(&Want::default()).unwrap();
    assert_eq!(loaded.servers[&orchard()].record, server());
}

#[test]
fn a_server_still_being_made_has_a_making_field_and_the_edit_that_ends_it_deletes_it() {
    let rig = rig();
    let being_made = drydock::model::ServerFile {
        making: true,
        ..server()
    };
    let made = rig.calls() + 1;
    write(&rig, being_made, Some(state(STATE)));
    let ended = rig.calls() + 1;

    write(&rig, server(), None);

    assert!(
        rig.argv(made)
            .contains(&"machine.making[text]=true".to_owned())
    );
    assert!(
        rig.argv(ended)
            .contains(&"machine.making[delete]".to_owned())
    );
}

#[test]
fn a_failed_read_of_the_state_files_names_the_call() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let vault = rig.fake.path().parent().unwrap().join("vault");
    std::fs::remove_file(vault.join("i3/state")).unwrap();

    let refused = rig
        .store
        .load(&Want {
            states: [orchard()].into(),
            ..Want::default()
        })
        .unwrap_err();

    assert!(
        refused.to_string().starts_with("op inject failed:"),
        "{refused}"
    );
}

#[test]
fn a_rig_that_names_no_op_cannot_start_the_real_one() {
    let client = OpClient::new(
        runner_of(&[("DRYDOCK_TOFU", Path::new("/x/tofu"))]),
        NO_WAIT,
        |_| None,
    );

    let refused = OnePasswordStore::new(client)
        .load(&Want::default())
        .unwrap_err();

    assert_eq!(refused.to_string(), "cannot run op");
}

fn vine() -> ServerName {
    ServerName::try_from("vine".to_owned()).unwrap()
}

// What an owner does in 1Password: a call of the stand-in that no store made.
fn by_hand(rig: &Rig, args: &[&str]) {
    let out = Command::new(rig.fake.path()).args(args).output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

fn wanting_orchard() -> Want {
    Want {
        states: [orchard()].into(),
        ..Want::default()
    }
}

#[test]
fn a_store_opened_on_a_vault_edits_what_it_holds_and_makes_no_second_copy() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let later = OnePasswordStore::new(rig.fake.child());
    let at = rig.calls();
    later.load(&Want::default()).unwrap();
    let mut smaller = server();
    smaller.apps.pop_first();

    later.save_settings(&settings()).unwrap();
    later
        .write(Write {
            server: orchard(),
            record: smaller,
            state: None,
        })
        .unwrap();
    later
        .write(Write {
            server: vine(),
            record: server(),
            state: Some(state(&STATE.replace("abc", "def"))),
        })
        .unwrap();

    assert_eq!(
        rig.argv(at + 3)[..3],
        ["item", "edit", id_of(&rig, "settings").as_str()]
    );
    assert_eq!(
        rig.argv(at + 4)[..3],
        ["item", "edit", id_of(&rig, "server orchard").as_str()]
    );
    assert_eq!(rig.argv(at + 5)[..2], ["item", "create"]);
    let held = later.load(&Want::default()).unwrap();
    assert_eq!(
        held.servers.keys().collect::<Vec<_>>(),
        [&orchard(), &vine()]
    );
    assert_eq!(held.servers[&orchard()].version, 2);
}

#[test]
fn a_load_reads_only_the_items_drydock_made() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let made = |title: &str, tag: &str| {
        let args = ["item", "create", "--category", "Login", "--title", title];
        by_hand(
            &rig,
            &[&args[..], &["--vault", "drydock", "--tags", tag]].concat(),
        );
    };
    made("operator", "other");
    made("server stray", "other");
    made("srv-orchard token", "drydock");
    let at = rig.calls();

    let held = rig.store.load(&wanting_orchard()).unwrap();

    assert_eq!(held.servers.len(), 1);
    let asked = rig.stdin(at + 2);
    assert!(asked.contains("server orchard") && asked.contains("settings"));
    assert!(
        !["operator", "stray", "token"]
            .iter()
            .any(|word| asked.contains(word))
    );
}

#[test]
fn a_vault_that_is_not_there_yet_loads_as_empty_in_one_call() {
    let fake = FakeOp::new(&[]);
    fake.script("op", VAULT_OP);
    fs::write(fake.path().parent().unwrap().join("no-vault"), "").unwrap();

    let held = OnePasswordStore::new(fake.child())
        .load(&Want::default())
        .unwrap();

    assert!(held.settings.is_none() && held.servers.is_empty());
    assert_eq!(fake.recorded("count").unwrap().trim(), "1");
}

#[test]
fn the_vault_named_in_the_environment_is_the_one_every_call_uses() {
    let fake = FakeOp::new(&[]);
    fake.script("op", VAULT_OP);
    fs::write(fake.path().parent().unwrap().join("vault-name"), "harbor").unwrap();
    let store = OnePasswordStore::new(fake.client(NO_WAIT, &[("DRYDOCK_VAULT", "harbor")]));

    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    store
        .write(Write {
            server: orchard(),
            record: server(),
            state: Some(state(STATE)),
        })
        .unwrap();
    let held = store.load(&wanting_orchard()).unwrap();

    assert!(held.servers[&orchard()].state.is_some());
}

#[test]
fn an_edit_deletes_only_the_fields_drydock_wrote_and_leaves_what_an_owner_added() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "server orchard",
            "--vault",
            "drydock",
            "notes.owner[text]=keep",
            "machine.notes[text]=keep too",
            "volume.region[text]=a section of another kind",
            "settings.tailnet[text]=keep three",
        ],
    );
    let later = OnePasswordStore::new(rig.fake.child());
    later.load(&Want::default()).unwrap();
    let edited = rig.calls() + 1;
    let mut smaller = server();
    smaller.apps.pop_first();

    later
        .write(Write {
            server: orchard(),
            record: smaller,
            state: None,
        })
        .unwrap();

    let argv = rig.argv(edited);
    assert!(argv.contains(&"app lantern.port[delete]".to_owned()));
    assert!(!argv.iter().any(|a| a.contains("notes")), "{argv:?}");
    assert!(
        !argv
            .iter()
            .any(|a| a.contains("volume.") || a.contains("settings.")),
        "{argv:?}"
    );
}

#[test]
fn two_items_of_one_title_are_refused_not_guessed_between() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let args = ["item", "create", "--category", "Server", "--title"];
    by_hand(
        &rig,
        &[
            &args[..],
            &["server orchard", "--vault", "drydock", "--tags", "drydock"],
        ]
        .concat(),
    );

    let refused = rig.store.load(&wanting_orchard()).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "vault drydock holds two items titled \"server orchard\": delete one in 1Password, then run this again"
    );
}

#[test]
fn a_servers_lists_left_in_its_item_are_read_by_nothing_and_deleted_at_the_next_write() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "server orchard",
            "--vault",
            "drydock",
            "machine.profiles[text]=desk, bogus",
            "machine.packages[text]=jq",
            "machine.note[text]=mine",
        ],
    );
    let held = rig.store.load(&Want::default()).unwrap();
    let edited = rig.calls() + 1;

    write(&rig, server(), None);

    assert_eq!(held.servers[&orchard()].record, server());
    let argv = rig.argv(edited);
    assert!(argv.contains(&"machine.profiles[delete]".to_owned()));
    assert!(argv.contains(&"machine.packages[delete]".to_owned()));
    assert!(!argv.iter().any(|a| a.starts_with("machine.note")));
}

#[test]
fn an_item_changed_by_hand_into_one_that_cannot_be_read_is_refused_by_name() {
    for (change, why) in [
        (
            "machine.state serial[text]=abc",
            "its state serial is not a number",
        ),
        ("machine.state lineage[delete]", "it has no state lineage"),
        (
            "app tally.service of[text]=lantern",
            "the field service of of app tally is not valid",
        ),
    ] {
        let rig = rig();
        write(&rig, server(), Some(state(STATE)));
        by_hand(
            &rig,
            &[
                "item",
                "edit",
                "server orchard",
                "--vault",
                "drydock",
                change,
            ],
        );

        let refused = rig.store.load(&Want::default()).unwrap_err();

        assert_eq!(
            refused.to_string(),
            format!("the item server orchard cannot be read: {why}")
        );
    }
}

#[test]
fn a_state_that_is_not_the_one_its_item_records_loads_as_no_state_with_the_row_still_read() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "server orchard",
            "--vault",
            "drydock",
            "machine.state serial[text]=9",
        ],
    );

    let held = rig.store.load(&wanting_orchard()).unwrap();

    let row = &held.servers[&orchard()];
    assert!(row.state.is_none());
    assert_eq!((row.state_serial, row.state_lineage.as_str()), (9, "abc"));
}

#[test]
fn a_write_that_carries_a_state_reads_it_back_in_one_more_call() {
    let rig = rig();
    let at = rig.calls();

    write(&rig, server(), Some(state(STATE)));

    assert_eq!(rig.calls(), at + 2);
    assert_eq!(rig.argv(at + 1)[..2], ["item", "create"]);
    assert_eq!(rig.argv(at + 2)[0], "inject");
}

#[test]
fn a_write_whose_state_reads_back_other_than_written_fails_naming_the_server() {
    let rig = rig();
    fs::write(rig.fake.path().parent().unwrap().join("corrupt-state"), "").unwrap();

    let failed = rig
        .store
        .write(Write {
            server: orchard(),
            record: server(),
            state: Some(state(STATE)),
        })
        .unwrap_err();

    assert_eq!(
        failed.to_string(),
        "1Password does not hold the state that was written for server orchard: its item reads back another"
    );
}

#[test]
fn a_volume_write_whose_state_reads_back_other_than_written_fails_naming_the_volume() {
    let rig = rig();
    fs::write(rig.fake.path().parent().unwrap().join("corrupt-state"), "").unwrap();

    let failed = rig
        .store
        .write_volume(VolumeWrite {
            volume: pgdata(),
            record: volume(),
            state: Some(volume_state(5, "abc")),
        })
        .unwrap_err();

    assert_eq!(
        failed.to_string(),
        "1Password does not hold the state that was written for volume pgdata: its item reads back another"
    );
}

#[test]
fn a_state_that_ends_with_a_newline_is_read_back_byte_for_byte() {
    let rig = rig();
    let text = format!("{STATE}\n");
    write(&rig, server(), Some(state(&text)));

    let held = rig.store.load(&wanting_orchard()).unwrap();

    let read = held.servers[&orchard()].state.as_ref().unwrap();
    assert_eq!(read.bytes(), text.as_bytes());
}

#[test]
fn a_read_whose_files_do_not_all_come_back_is_refused_not_cut_short() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    // A program that succeeds and prints nothing of what was asked.
    fs::write(rig.fake.path().parent().unwrap().join("inject-nothing"), "").unwrap();

    let refused = rig.store.load(&wanting_orchard()).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "op inject did not print the files asked for"
    );
}

#[test]
fn an_item_is_edited_by_its_id_whatever_an_untagged_item_of_its_title_is() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let id = id_of(&rig, "server orchard");
    // Sorts before the item drydock made, so a lookup by title finds it first.
    plant(&rig, "a0", "server orchard", "other");
    rig.store.load(&Want::default()).unwrap();
    let edited = rig.calls() + 1;
    let mut smaller = server();
    smaller.apps.pop_first();

    write(&rig, smaller, None);

    assert_eq!(rig.argv(edited)[2], id);
    let planted = vault_dir(&rig).join("a0");
    assert_eq!(fs::read_to_string(planted.join("version")).unwrap(), "1\n");
    assert_eq!(fs::read_to_string(planted.join("fields")).unwrap(), "\n");
    let held = rig.store.load(&Want::default()).unwrap();
    assert_eq!(held.servers[&orchard()].version, 2);
}

#[test]
fn a_forgotten_server_is_deleted_by_its_id_and_an_untagged_item_of_its_title_stays() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let id = id_of(&rig, "server orchard");
    plant(&rig, "a0", "server orchard", "other");
    rig.store.load(&Want::default()).unwrap();
    let deleted = rig.calls() + 1;

    rig.store.forget(&orchard()).unwrap();

    assert_eq!(rig.argv(deleted)[..3], ["item", "delete", id.as_str()]);
    assert!(vault_dir(&rig).join("a0").exists());
    assert!(!vault_dir(&rig).join(&id).exists());
}

#[test]
fn forgetting_a_server_the_load_did_not_see_as_drydocks_deletes_nothing() {
    for tag in ["other", "drydock"] {
        let rig = rig();
        plant(&rig, "a0", "server vine", tag);
        let calls = rig.calls();

        rig.store.forget(&vine()).unwrap();

        assert_eq!(rig.calls(), calls, "tag {tag}");
        assert!(vault_dir(&rig).join("a0").exists(), "tag {tag}");
    }
}

#[test]
fn a_field_the_model_refuses_is_named_in_the_error_and_its_value_never_is() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "server orchard",
            "--vault",
            "drydock",
            "machine.host key[text]=hunter2-pasted-in-the-wrong-field",
        ],
    );

    let refused = rig.store.load(&Want::default()).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "the item server orchard cannot be read: the field host key of machine is not valid"
    );
}

fn pgdata() -> VolumeName {
    VolumeName::try_from("pgdata".to_owned()).unwrap()
}

fn write_volume(rig: &Rig, state: Option<StateFile>) {
    rig.store
        .write_volume(VolumeWrite {
            volume: pgdata(),
            record: volume(),
            state,
        })
        .unwrap();
}

#[test]
fn a_volume_is_made_as_a_secure_note_with_its_tag_typed_text_fields_and_its_state_as_a_file() {
    let rig = rig();
    let made = rig.calls() + 1;

    write_volume(&rig, Some(volume_state(5, "abc")));

    let argv = rig.argv(made);
    assert_eq!(
        argv[..12],
        [
            "item",
            "create",
            "--category",
            "Secure Note",
            "--title",
            "volume pgdata",
            "--vault",
            "drydock",
            "--tags",
            "drydock",
            "--format",
            "json"
        ]
    );
    let (attached, typed) = argv[12..].split_last().unwrap();
    assert_eq!(attached, "state[file]=/dev/fd/3");
    let mut typed = typed.to_vec();
    typed.sort();
    assert_eq!(
        typed,
        [
            "volume.instance[text]=i-9f2",
            "volume.kind[text]=performance",
            "volume.mount_id[text]=sgp-0123456789abcd",
            "volume.region[text]=sgp",
            "volume.server[text]=orchard",
            "volume.size[text]=40",
            "volume.state lineage[text]=abc",
            "volume.state serial[text]=5",
        ]
    );
    assert_eq!(rig.stdin(made), "");
    assert_eq!(
        rig.file(made).as_deref(),
        Some(std::str::from_utf8(volume_state(5, "abc").bytes()).unwrap())
    );
}

#[test]
fn a_store_opened_on_a_vault_lists_the_volumes_in_it_with_their_fields_and_instance() {
    let rig = rig();
    write_volume(&rig, Some(volume_state(5, "abc")));
    let opened = OnePasswordStore::new(rig.fake.child());

    let held = opened.load(&Want::default()).unwrap();

    let row = &held.volumes[&pgdata()];
    assert_eq!(row.record, volume());
    assert_eq!((row.state_serial, row.state_lineage.as_str()), (5, "abc"));
    assert!(held.servers.is_empty());
}

#[test]
fn the_states_of_a_server_and_a_volume_wanted_together_come_back_each_to_its_own_row() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    write_volume(&rig, Some(volume_state(6, "vol")));
    let at = rig.calls();

    let held = rig
        .store
        .load(&Want {
            states: [orchard()].into(),
            volume_states: [pgdata()].into(),
        })
        .unwrap();

    assert_eq!(rig.calls() - at, 3);
    assert_eq!(
        held.servers[&orchard()].state.as_ref().unwrap().bytes(),
        STATE.as_bytes()
    );
    assert_eq!(
        held.volumes[&pgdata()].state.as_ref().unwrap().bytes(),
        volume_state(6, "vol").bytes()
    );
}

#[test]
fn a_load_leaves_alone_an_item_whose_title_only_looks_like_a_volume() {
    let rig = rig();
    write_volume(&rig, Some(volume_state(5, "abc")));
    let made = |title: &str, tag: &str| {
        let args = ["item", "create", "--category", "Login", "--title", title];
        by_hand(
            &rig,
            &[&args[..], &["--vault", "drydock", "--tags", tag]].concat(),
        );
    };
    made("volume stray", "other");
    made("volumes backup", "drydock");
    made("volume-backup", "drydock");
    let at = rig.calls();

    let held = rig.store.load(&Want::default()).unwrap();

    assert_eq!(held.volumes.len(), 1);
    let asked = rig.stdin(at + 2);
    assert!(asked.contains("volume pgdata"));
    assert!(!["stray", "backup"].iter().any(|word| asked.contains(word)));
}

#[test]
fn a_forgotten_volume_is_deleted_by_its_id_and_an_untagged_item_of_its_title_stays() {
    let rig = rig();
    write_volume(&rig, Some(volume_state(5, "abc")));
    let id = id_of(&rig, "volume pgdata");
    plant(&rig, "a0", "volume pgdata", "other");
    rig.store.load(&Want::default()).unwrap();
    let deleted = rig.calls() + 1;

    rig.store.forget_volume(&pgdata()).unwrap();

    assert_eq!(rig.argv(deleted)[..3], ["item", "delete", id.as_str()]);
    assert!(vault_dir(&rig).join("a0").exists());
    assert!(!vault_dir(&rig).join(&id).exists());
}

#[test]
fn an_edit_of_a_volume_deletes_its_own_fields_and_leaves_what_an_owner_added_even_under_a_servers_sections()
 {
    let rig = rig();
    write_volume(&rig, Some(volume_state(5, "abc")));
    by_hand(
        &rig,
        &[
            "item",
            "edit",
            "volume pgdata",
            "--vault",
            "drydock",
            "notes.owner[text]=keep",
            "machine.region[text]=keep too",
            "app lantern.port[text]=keep three",
            "settings.tailnet[text]=keep four",
        ],
    );
    let later = OnePasswordStore::new(rig.fake.child());
    later.load(&Want::default()).unwrap();
    let edited = rig.calls() + 1;

    later
        .write_volume(VolumeWrite {
            volume: pgdata(),
            record: free_volume(),
            state: None,
        })
        .unwrap();

    let argv = rig.argv(edited);
    assert!(
        argv.contains(&"volume.instance[delete]".to_owned()),
        "{argv:?}"
    );
    assert!(
        argv.contains(&"volume.server[delete]".to_owned()),
        "{argv:?}"
    );
    assert!(
        !argv.iter().any(|a| a.contains("notes")
            || a.starts_with("machine.")
            || a.starts_with("app ")
            || a.starts_with("settings.")),
        "{argv:?}"
    );
}
