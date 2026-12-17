//! The calls the 1Password store makes, through a stand-in `op` that keeps a vault and
//! refuses what the real one would misread. What the store does as a `Store` is in `store.rs`.

mod common;
mod support;
#[path = "common/vault.rs"]
mod vault;

use std::path::Path;

use common::{FakeOp, NO_WAIT, runner_of};
use drydock::op::OpClient;
use drydock::store::{OnePasswordStore, StateFile, Store, Want, Write};
use drydock_core::types::ServerName;
use support::{server, settings};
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
fn a_server_is_made_with_its_url_its_tag_typed_text_fields_and_its_state_as_a_file() {
    let rig = rig();
    let made = rig.calls() + 1;

    write(&rig, server(), Some(state(STATE)));

    let argv = rig.argv(made);
    assert_eq!(
        argv[..10],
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
            "drydock"
        ]
    );
    assert_eq!(
        argv[10],
        format!("URL=orchard.{}", settings().tailnet.as_str())
    );
    let (attached, typed) = argv[11..].split_last().unwrap();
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
        ["item", "edit", "server orchard", "--vault", "drydock"]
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

#[test]
fn a_failed_read_of_the_state_files_names_the_call() {
    let rig = rig();
    write(&rig, server(), Some(state(STATE)));
    let vault = rig.fake.path().parent().unwrap().join("vault");
    std::fs::remove_file(vault.join("i2/state")).unwrap();

    let refused = rig
        .store
        .load(&Want {
            states: [orchard()].into(),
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
