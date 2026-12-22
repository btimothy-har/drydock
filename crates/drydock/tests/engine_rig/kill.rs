//! What the crash rows of `server new` need besides the rig: a store that refuses writes, and a
//! second process, this test binary, that runs `New orchard` over a world's folder and vault with
//! `op` stuck on the write that carries the state, so that a test can kill it there.

use std::fs;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use drydock::engine::Engine;
use drydock::model::Settings;
use drydock::op::OpClient;
use drydock::store::{OnePasswordStore, Snapshot, Store, VolumeWrite, Want, Write};
use drydock::workdir::Workdir;
use drydock_core::error::{Error, Result};
use drydock_core::types::{ServerName, VolumeName};

use super::vault::VAULT_OP;
use super::{World, operator_item, orchard};
use crate::common::{NO_WAIT, runner_of};
use crate::support::kill;

const REFUSES: &str = "store-refuses";

/// The folder of the world a child process works in.
const WORLD_DIR: &str = "DRYDOCK_RIG_DIR";

// The vault stand-in, but a call that carries a state never gets to the vault: it says where it
// stands and waits, as an `op` the machine was cut off from would. It is `exec`ed into `sleep`,
// so the one process is all there is to end.
const STUCK_OP: &str = r#"#!/bin/sh
d=${0%/*}
case "$*" in
*state\[file\]=*) echo $$ >"$d/stuck.tmp"; mv "$d/stuck.tmp" "$d/stuck"; exec sleep 600 ;;
esac
exec "$d/op-real" "$@"
"#;

// Writes and a volume's forget fail with the words of the knob file while it exists; the rest is
// the inner store's.
struct Refusing {
    inner: Box<dyn Store>,
    knob: PathBuf,
}

impl Refusing {
    fn refused(&self) -> Result<()> {
        match fs::read_to_string(&self.knob) {
            Ok(said) => Err(Error::failure(said)),
            Err(_) => Ok(()),
        }
    }
}

impl Store for Refusing {
    fn load(&self, want: &Want) -> Result<Snapshot> {
        self.inner.load(want)
    }

    fn write(&self, write: Write) -> Result<()> {
        self.refused()?;
        self.inner.write(write)
    }

    fn save_settings(&self, settings: &Settings) -> Result<()> {
        self.inner.save_settings(settings)
    }

    fn forget(&self, server: &ServerName) -> Result<()> {
        self.inner.forget(server)
    }

    fn write_volume(&self, write: VolumeWrite) -> Result<()> {
        self.refused()?;
        self.inner.write_volume(write)
    }

    fn forget_volume(&self, volume: &VolumeName) -> Result<()> {
        self.refused()?;
        self.inner.forget_volume(volume)
    }
}

// The run in a process of its own; leaving scope ends it and the `op` it is stuck in, however
// the test went.
struct Run {
    child: Child,
    stuck: PathBuf,
}

impl Run {
    fn wait_until_stuck(&mut self) {
        let until = Instant::now() + Duration::from_secs(60);
        while !self.stuck.exists() {
            assert!(
                self.child.try_wait().unwrap().is_none(),
                "the run ended before it wrote the state"
            );
            assert!(
                Instant::now() < until,
                "the run never reached the write of the state"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        if let Ok(pid) = fs::read_to_string(&self.stuck) {
            kill(&[pid.trim()]);
        }
    }
}

impl World {
    /// The same world whose store refuses every write with `said`, until `mend`.
    pub fn refusing_writes(mut self, said: &str) -> World {
        let knob = self.dir.join(REFUSES);
        fs::write(&knob, said).unwrap();
        self.store = Box::new(Refusing {
            inner: self.store,
            knob,
        });
        self
    }

    pub fn mend(&self) {
        fs::remove_file(self.dir.join(REFUSES)).unwrap();
    }

    /// Starts `New orchard` in another process, this test binary running the test `child`, over
    /// this world's folder and vault, and kills it with SIGKILL while its `op` is stuck in the
    /// write that carries the state: OpenTofu has applied, the vault has nothing.
    pub fn kill_a_run_in_its_state_write(&self, child: &str) {
        self.fake.script("op-real", VAULT_OP);
        self.fake.script("op", STUCK_OP);
        let child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", child, "--ignored", "--nocapture"])
            .env(WORLD_DIR, &self.dir)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        let mut run = Run {
            child,
            stuck: self.dir.join("stuck"),
        };
        run.wait_until_stuck();
        drop(run);
        self.fake.script("op", VAULT_OP);
    }

    /// The run `kill_a_run_in_its_state_write` starts, in the world it names. It does not return
    /// while its `op` is stuck.
    pub fn run_for_the_test_that_kills_it() {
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
        let op = runner_of(&[("DRYDOCK_OP", &dir.join("op"))]);
        let store = OnePasswordStore::new(OpClient::new(op, NO_WAIT, |_| None));
        let workdir = Workdir::new(dir.join("work"));
        let item = operator_item("vault-a");
        let mut engine = Engine::new(&runner, &store, &workdir, &item);
        engine.join_window = Duration::ZERO;
        engine.join_pause = Duration::ZERO;
        let plan = engine.plan(&orchard()).unwrap();
        engine
            .run(&orchard(), &plan, &mut |_| (), &|| false)
            .unwrap();
    }
}
