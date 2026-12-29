//! What the tests of `server destroy` need besides the rig: a server made and ready to be
//! destroyed, the destroy's run, Tailscale answering the removal of a machine, items put in the
//! vault by hand, a store that refuses to forget, and a destroy in a process of its own that a
//! test kills inside `forget`.

use std::collections::BTreeMap;
use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::thread;
use std::time::{Duration, Instant};

use drydock::engine::plan::{Account, Step, Verb};
use drydock::engine::{Action, Engine};
use drydock::model::{ServerFile, Settings};
use drydock::op::OpClient;
use drydock::store::{OnePasswordStore, Snapshot, StateFile, Store, Want, Write};
use drydock::workdir::Workdir;
use drydock_core::error::{Error, Result};
use drydock_core::types::ServerName;

use super::{Ran, World, operator_item, orchard_name};
use crate::common::{NO_WAIT, runner_of};
use crate::support::server;

/// What `tofu plan -destroy` prints for a machine left to destroy, for `plan-summary`.
pub const ONE_TO_DESTROY: &str =
    r#"{"type":"change_summary","changes":{"add":0,"change":0,"remove":1}}"#;

/// What it prints once the state holds nothing any more.
pub const NOTHING_LEFT: &str =
    r#"{"type":"change_summary","changes":{"add":0,"change":0,"remove":0}}"#;

/// The token of the Cloudflare item `put_cloudflare_item` makes.
pub const CLOUDFLARE_TOKEN: &str = "cf_TOKEN-0123.abc";

pub const ZONES: &str = r#"{"success":true,"result":[{"id":"zone1","name":"example.test","account":{"id":"example-account"}}],"result_info":{"total_pages":1}}"#;

const FORGET_REFUSED: &str = "forget-refuses";

/// The folder of the world the child process works in.
const WORLD_DIR: &str = "DRYDOCK_RIG_DIR";

/// Written by the child when its store reaches `forget`.
const STUCK: &str = "stuck-in-forget";

pub fn destroy_orchard() -> Action {
    Action::Destroy {
        name: orchard_name(),
        purge: false,
    }
}

pub fn step(account: Account, verb: Verb, target: &str) -> Step {
    Step {
        account,
        verb,
        target: target.to_owned(),
        undo: None,
        server: None,
        footnote: None,
    }
}

/// The steps of a destroy after the server's own: the machine leaves Tailscale, the item goes.
pub fn tailscale_then_the_item() -> [Step; 2] {
    [
        step(Account::Tailscale, Verb::Remove, "machine: orchard"),
        step(Account::OnePassword, Verb::Remove, "server: orchard"),
    ]
}

// `forget` first runs `before`, which may fail it; the rest is the inner store's.
struct BeforeForget {
    inner: Box<dyn Store>,
    before: Box<dyn Fn() -> Result<()>>,
}

impl Store for BeforeForget {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        self.inner.load(want)
    }

    fn write(&self, write: Write) -> Result<()> {
        self.inner.write(write)
    }

    fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.inner.save_settings(settings)
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        (self.before)()?;
        self.inner.forget(server)
    }

    fn write_volume(&self, write: drydock::store::VolumeWrite) -> Result<()> {
        self.inner.write_volume(write)
    }

    fn forget_volume(&self, volume: &drydock_core::types::VolumeName) -> Result<()> {
        self.inner.forget_volume(volume)
    }
}

// The run in a process of its own; leaving scope ends it, however the test went.
struct Run(Child);

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

impl World {
    /// `orchard` made, ready to be destroyed.
    pub fn made_for_a_destroy(self) -> World {
        self.go(&|| false);
        self.ready_to_destroy()
    }

    /// The knobs of a destroy: OpenTofu has a machine to destroy, and Tailscale lists `orchard`
    /// and removes it.
    pub fn ready_to_destroy(self) -> World {
        self.set("plan-summary", ONE_TO_DESTROY);
        self.tailscale_removes_devices()
    }

    /// Tailscale removes a device when asked (`device-removed` holds the address of each
    /// removal), and is then empty until the next apply.
    pub fn tailscale_removes_devices(self) -> World {
        let curl = self.recorded("curl").replace(
            "*/devices) k=devices ;;",
            "*/devices) k=devices ;;\n*/v2/device/*) k=remove; echo \"$url\" >>\"$d/device-removed\"; rm -f \"$d/applied\" ;;",
        );
        self.fake.script("curl", &curl);
        self.set("curl-out.remove", "{}");
        self
    }

    /// What `New orchard` leaves in the folder when it is killed after its apply, the store
    /// holding nothing: the state and the record, which names no apps.
    pub fn leave_a_killed_new(&self) {
        let record = ServerFile {
            host_key: None,
            apps: BTreeMap::new(),
            making: true,
            ..server()
        };
        fs::create_dir_all(self.server_folder()).unwrap();
        let state = r#"{"serial":1,"lineage":"left","resources":[{"mode":"managed","type":"vultr_instance","name":"server","instances":[{}]}]}"#;
        fs::write(self.server_folder().join("terraform.tfstate"), state).unwrap();
        fs::write(self.server_folder().join("record.json"), record.to_json()).unwrap();
    }

    /// The knob is gone, as an answer the stand-in `curl` does not give.
    pub fn unset(&self, knob: &str) {
        fs::remove_file(self.dir.join(knob)).unwrap();
    }

    /// `Destroy orchard` from its plan to its end.
    pub fn destroy(&self) -> Ran {
        self.destroy_with(&self.engine(), &|| false)
    }

    /// The same with the engine and the answer to a stop given.
    pub fn destroy_with(&self, engine: &Engine, stop: &dyn Fn() -> bool) -> Ran {
        let plan = engine.plan(&destroy_orchard()).unwrap();
        let mut events = Vec::new();
        let ending = engine
            .run(&destroy_orchard(), &plan, &mut |e| events.push(e), stop)
            .unwrap();
        Ran {
            plan,
            events,
            ending,
        }
    }

    /// The same world whose store refuses to forget a server with `said`, until `mend_forget`.
    pub fn refusing_forget(mut self, said: &str) -> World {
        let knob = self.dir.join(FORGET_REFUSED);
        fs::write(&knob, said).unwrap();
        self.store = Box::new(BeforeForget {
            inner: self.store,
            before: Box::new(move || match fs::read_to_string(&knob) {
                Ok(said) => Err(Error::failure(said)),
                Err(_) => Ok(()),
            }),
        });
        self
    }

    pub fn mend_forget(&self) {
        self.unset(FORGET_REFUSED);
    }

    /// Starts `Destroy orchard` in another process, this test binary running the test `child`,
    /// over this world's folder and vault, and kills it with SIGKILL as its store reaches
    /// `forget`: OpenTofu has destroyed the machine, and the vault still holds the item.
    pub fn kill_a_destroy_in_its_forget(&self, child: &str) {
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child, "--ignored", "--nocapture"])
            .env(WORLD_DIR, &self.dir)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut run = Run(child);
        let until = Instant::now() + Duration::from_secs(60);
        while !self.dir.join(STUCK).exists() {
            assert!(
                run.0.try_wait().unwrap().is_none(),
                "the destroy ended before it reached forget"
            );
            assert!(Instant::now() < until, "the destroy never reached forget");
            thread::sleep(Duration::from_millis(20));
        }
    }

    /// The destroy `kill_a_destroy_in_its_forget` starts, over the world it names. It does not
    /// return: its store waits in `forget` for the kill.
    pub fn run_for_the_destroy_that_a_test_kills() {
        let dir = PathBuf::from(
            std::env::var_os(WORLD_DIR).expect("the test that kills this run starts it"),
        );
        let runner = runner_of(&[
            ("DRYDOCK_TOFU", &dir.join("tofu")),
            ("DRYDOCK_SSH", &dir.join("ssh")),
            ("DRYDOCK_SSH_AGENT", &dir.join("ssh-agent")),
            ("DRYDOCK_SSH_ADD", &dir.join("ssh-add")),
            ("DRYDOCK_CURL", &dir.join("curl")),
        ]);
        let new_op = || {
            OpClient::new(
                runner_of(&[("DRYDOCK_OP", &dir.join("op"))]),
                NO_WAIT,
                |_| None,
            )
        };
        let stuck = dir.join(STUCK);
        let store = BeforeForget {
            inner: Box::new(OnePasswordStore::new(new_op())),
            before: Box::new(move || {
                fs::write(&stuck, "").unwrap();
                thread::sleep(Duration::from_secs(600));
                Ok(())
            }),
        };
        let workdir = Workdir::new(dir.join("work"));
        let item = operator_item("vault-a");
        let op = new_op();
        let engine = Engine::new(&runner, &store, &workdir, &item).with_op(&op);
        let plan = engine.plan(&destroy_orchard()).unwrap();
        engine
            .run(&destroy_orchard(), &plan, &mut |_| (), &|| false)
            .unwrap();
    }

    /// `orchard`'s row gets the record of the fixture server, which has the apps `lantern` and
    /// `tally`, and the device its machine joined as.
    pub fn give_apps(&self) {
        let device_id = self.row().unwrap().record.device_id;
        self.give_record(ServerFile {
            device_id,
            ..server()
        });
    }

    /// The stand-in `op` as a client of its own, for a test that builds an engine itself.
    pub fn op_client(&self) -> OpClient {
        self.fake.child()
    }

    /// `orchard`'s row gets `record`, with no state; a login shows the host key the record holds.
    pub fn give_record(&self, record: ServerFile) {
        self.row();
        if let Some(key) = &record.host_key {
            self.set("shows", key.as_str().strip_prefix("ssh-ed25519 ").unwrap());
        }
        let write = Write {
            server: orchard_name(),
            record,
            state: None,
        };
        self.store.write(write).unwrap();
    }

    /// `orchard`'s row gets the state one serial on whose resources are `resources` (JSON), as
    /// OpenTofu leaves it after a run that made only that much.
    pub fn store_state_of(&self, resources: &str) {
        let row = self.row().unwrap();
        let text = format!(
            r#"{{"serial":{},"lineage":"{}","resources":{resources}}}"#,
            row.state_serial + 1,
            row.state_lineage
        );
        let write = Write {
            server: orchard_name(),
            record: row.record,
            state: Some(StateFile::parse(text.into_bytes()).unwrap()),
        };
        self.store.write(write).unwrap();
    }

    /// An item of the vault stand-in as its owner makes it, carrying `tag`.
    pub fn put_item(&self, title: &str, tag: &str) {
        let make = ["item", "create", "--category", "secure note", "--title"];
        self.by_hand(&[&make[..], &[title, "--tags", tag, "--vault", "drydock"]].concat());
    }

    /// An SSH Key item of drydock's own.
    pub fn put_ssh_key(&self, title: &str) {
        let make = ["item", "create", "--category", "ssh", "--title", title];
        let rest = ["--tags", "drydock", "--vault", "drydock"];
        self.by_hand(&[&make[..], &rest, &["--ssh-generate-key", "ed25519"]].concat());
    }

    /// A note of drydock's own with one field, `assign` as `op` takes it.
    pub fn put_note(&self, title: &str, assign: &str) {
        let make = ["item", "create", "--category", "secure note", "--title"];
        let named = [title, "--tags", "drydock", "--vault", "drydock", assign];
        self.by_hand(&[&make[..], &named].concat());
    }

    /// The item the public address of an app is made through, which holds the token only, and
    /// the answer Cloudflare gives to the list of zones: `example.test`, of `example-account`.
    /// The stand-in vault keeps a field's label only under a section.
    pub fn put_cloudflare_item(&self) {
        self.set("curl-out.zones-1", ZONES);
        self.by_hand(&[
            "item",
            "create",
            "--category",
            "secure note",
            "--title",
            "cloudflare",
            "--vault",
            "drydock",
            &format!("keep.cloudflare api token[text]={CLOUDFLARE_TOKEN}"),
        ]);
    }

    /// The titles of the items the vault stand-in holds, sorted.
    pub fn vault_titles(&self) -> Vec<String> {
        let mut titles: Vec<String> = fs::read_dir(self.dir.join("vault"))
            .unwrap()
            .filter_map(|item| fs::read_to_string(item.unwrap().path().join("title")).ok())
            .map(|title| title.trim_end().to_owned())
            .collect();
        titles.sort();
        titles
    }

    /// What an owner does by hand: replaces the state attached to the item of `orchard`, leaving
    /// its marks as they were.
    pub fn replace_attachment(&self, state: &str) {
        let item = fs::read_dir(self.dir.join("vault"))
            .unwrap()
            .map(|item| item.unwrap().path())
            .find(|path| {
                fs::read_to_string(path.join("title"))
                    .is_ok_and(|t| t.trim_end() == "server orchard")
            })
            .expect("the vault holds the item of orchard");
        fs::write(item.join("state"), state).unwrap();
    }
}
