//! What the tests of the screen's workers stand on: the operator item as a stand-in `op` answers
//! it, stores to read Home from (in memory, or the 1Password store over the stand-in `op` that
//! keeps a vault) and a store that counts what it is asked. A test file declares
//! `mod common; mod support; mod screen_rig;`.
#![allow(dead_code)]

use std::cell::{Cell, RefCell};

use drydock::model::ServerFile;
use drydock::op::{Approvals, Item, OpClient};
use drydock::store::{MemoryStore, OnePasswordStore, Snapshot, Store, Want, Write};
use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;
use serde_json::{Value, json};

use crate::common::{FakeOp, NO_WAIT, runner_of};
use crate::support::{SERVER, settings};

const TIMEOUT: &str = "[ERROR] authorization timeout\n";

/// The operator item with the named fields, then the SSH Key item that holds the admin key: the
/// two answers of `operator_item`.
pub fn operator_op(fields: &[(&str, &str)]) -> FakeOp {
    operator_op_after(0, fields)
}

/// The same after `unanswered` calls that 1Password did not answer in time.
pub fn operator_op_after(unanswered: usize, fields: &[(&str, &str)]) -> FakeOp {
    operator_op_then(unanswered, fields, &[])
}

/// The same, with `later` calls answered in turn after the two.
pub fn operator_op_then(
    unanswered: usize,
    fields: &[(&str, &str)],
    later: &[(&str, &str, i32)],
) -> FakeOp {
    let fields: Vec<Value> = fields
        .iter()
        .map(|(label, value)| json!({"label": label, "value": value}))
        .collect();
    let operator = json!({"id": "x", "title": "operator", "fields": fields}).to_string();
    let admin = json!({"id": "s", "title": "admin key", "fields": [
        {"id": "private_key", "type": "SSHKEY", "label": "private key", "value": "PKCS8",
         "ssh_formats": {"openssh": {"value": "private-login-key"}}},
        {"id": "public_key", "type": "STRING", "label": "public key", "value": "ssh-ed25519 AAAAC3public"},
    ]})
    .to_string();
    let mut replies = vec![("", TIMEOUT, 1); unanswered];
    replies.push((&operator, "", 0));
    replies.push((&admin, "", 0));
    replies.extend_from_slice(later);
    FakeOp::new(&replies)
}

/// An operator item holding the named fields.
pub fn operator_item(fields: &[(&str, &str)]) -> Item {
    operator_item_of(&operator_op(fields))
}

/// The operator item `fake` answers with. A test that also needs another program of `fake`'s
/// builds the item from it, since a test holds one stand-in folder at a time.
pub fn operator_item_of(fake: &FakeOp) -> Item {
    fake.child().operator_item(|_| {}).unwrap().unwrap()
}

/// How many times the stand-in `op` was started (not the vault's, which `vault_op_calls` counts).
pub fn op_calls(fake: &FakeOp) -> usize {
    count(fake, "count")
}

pub fn vault_op_calls(fake: &FakeOp) -> usize {
    count(fake, "vault/count")
}

fn count(fake: &FakeOp, file: &str) -> usize {
    fake.recorded(file)
        .map_or(0, |count| count.trim().parse().unwrap_or(0))
}

/// The record of a server made like the fixture, with the apps given as JSON (`{}` for none).
pub fn record(apps: Value) -> ServerFile {
    let mut value: Value = serde_json::from_str(SERVER).unwrap();
    value["apps"] = apps;
    ServerFile::parse(&value.to_string()).unwrap()
}

pub fn named(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

/// A store in memory that holds the fixture's settings and the servers named, each with no apps.
pub fn memory_store(servers: &[&str]) -> MemoryStore {
    let store = MemoryStore::new();
    fill(&store, servers);
    store
}

/// Puts the fixture's settings and the servers named, each with no apps, into an empty store.
pub fn fill(store: &dyn Store, servers: &[&str]) {
    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    for name in servers {
        store.write(held(name)).unwrap();
    }
}

fn held(name: &str) -> Write {
    Write {
        server: named(name),
        record: record(json!({})),
        state: Some(
            drydock::store::StateFile::parse(
                br#"{"serial":1,"lineage":"l","resources":[]}"#.to_vec(),
            )
            .unwrap(),
        ),
    }
}

/// The 1Password store over the stand-in `op` that keeps a vault, which runs from a folder of
/// its own inside `fake`'s, so its calls are counted apart (`vault_op_calls`) and `fake` can
/// answer the operator item in the same test. `vault_op` is that stand-in's script
/// (`common/vault.rs`), which the test file includes: a file that has the engine's rig has it
/// already, and a file may not include it twice. Its calls are counted in `approvals`.
pub fn vault_store(fake: &FakeOp, vault_op: &str, approvals: &Approvals) -> OnePasswordStore {
    let dir = fake.path().parent().unwrap().join("vault");
    std::fs::create_dir_all(&dir).unwrap();
    let op = fake.script("vault/op", vault_op);
    let client = OpClient::new(runner_of(&[("DRYDOCK_OP", &op)]), NO_WAIT, |_| None);
    OnePasswordStore::new(client.with_approvals(approvals))
}

/// A store that passes every call to `inner` and keeps what it was asked.
pub struct CountingStore<'a> {
    inner: &'a dyn Store,
    calls: RefCell<Vec<&'static str>>,
    wants: RefCell<Vec<Want>>,
    fail_loads_from: Cell<Option<usize>>,
}

impl<'a> CountingStore<'a> {
    pub fn over(inner: &'a dyn Store) -> CountingStore<'a> {
        CountingStore {
            inner,
            calls: RefCell::default(),
            wants: RefCell::default(),
            fail_loads_from: Cell::new(None),
        }
    }

    /// The call after `loads` loads that every `load` fails ("boom").
    pub fn failing_loads_after(self, loads: usize) -> CountingStore<'a> {
        self.fail_loads_from.set(Some(loads + 1));
        self
    }

    pub fn calls(&self) -> Vec<&'static str> {
        self.calls.borrow().clone()
    }

    pub fn loads(&self) -> usize {
        self.calls().iter().filter(|call| **call == "load").count()
    }

    pub fn wants(&self) -> Vec<Want> {
        self.wants.borrow().clone()
    }
}

impl Store for CountingStore<'_> {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        self.calls.borrow_mut().push("load");
        self.wants.borrow_mut().push(want.clone());
        if self
            .fail_loads_from
            .get()
            .is_some_and(|from| self.loads() >= from)
        {
            return Err(Error::failure("boom"));
        }
        self.inner.load(want)
    }

    fn write(&self, write: Write) -> Result<()> {
        self.calls.borrow_mut().push("write");
        self.inner.write(write)
    }

    fn save_settings(&self, settings: &drydock::model::Settings) -> Result<()> {
        self.calls.borrow_mut().push("save_settings");
        self.inner.save_settings(settings)
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        self.calls.borrow_mut().push("forget");
        self.inner.forget(server)
    }

    fn write_volume(&self, write: drydock::store::VolumeWrite) -> Result<()> {
        self.calls.borrow_mut().push("write_volume");
        self.inner.write_volume(write)
    }

    fn forget_volume(&self, volume: &drydock_core::types::VolumeName) -> Result<()> {
        self.calls.borrow_mut().push("forget_volume");
        self.inner.forget_volume(volume)
    }

    fn make_personal(&self) -> Result<()> {
        self.calls.borrow_mut().push("make_personal");
        self.inner.make_personal()
    }

    fn write_mac(
        &self,
        name: &drydock_core::types::MacName,
        record: &drydock::model::MacFile,
    ) -> Result<()> {
        self.calls.borrow_mut().push("write_mac");
        self.inner.write_mac(name, record)
    }
}
