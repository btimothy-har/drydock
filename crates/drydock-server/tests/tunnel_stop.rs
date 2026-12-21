//! `drydock-server stop-tunnel`: the connector stopped and disabled, its run token removed, and the
//! step remembered in the journal so that a stop that died is finished by the next one. Over a
//! scratch root with a stand-in `runuser` that also plays `systemctl --user` for the unit.

mod common;

use std::fs::{self, File};
use std::io::Cursor;
use std::os::unix::fs::symlink;
use std::path::PathBuf;

use common::world::World;
use drydock_core::error::Result;
use drydock_server::journal::Journal;
use drydock_server::run_with_exe;
use serde_json::{Value, json};

// Writes down each call. `sh` runs as itself; `env .. systemctl --user <verb>` asks whether the
// unit is running (`active` exists), and disables it by taking the link away, and `active` with
// `--now`, unless `fail-disable` exists.
const RUNUSER: &str = r#"#!/bin/sh
d=@DIR@
{ printf runuser; for a in "$@"; do printf ' [%s]' "$a"; done; echo; } >>"$d/calls"
shift 3
case $1 in
  sh) shift; exec /bin/sh "$@" ;;
  env)
    shift
    while case $1 in *=*) true;; *) false;; esac; do shift; done
    case $3 in
      is-active) [ -e "$d/active" ]; exit $? ;;
      disable)
        [ -e "$d/fail-disable" ] && exit 1
        rm -f "@LINK@"; [ "$4" = --now ] && rm -f "$d/active"; exit 0 ;;
    esac
    exit 0 ;;
  rm) [ -e "$d/fail-rm" ] && exit 1; exec "$@" ;;
  *) exec "$@" ;;
esac
"#;

type SetUp = fn(Host) -> Host;

struct Host {
    world: World,
}

impl Host {
    fn stopped() -> Host {
        let world = World::new();
        let link = world
            .paths
            .drydock_home()
            .join(".config/systemd/user/default.target.wants/drydock-tunnel.service");
        let script = RUNUSER
            .replace("@DIR@", world.standins.dir.to_str().unwrap())
            .replace("@LINK@", link.to_str().unwrap());
        world.standins.script("runuser", &script);
        let state = json!({
            "version": 1, "vault": null, "drydock_commit": "0".repeat(40),
            "cloudflare_hash": null, "tunnel_applied": null, "apps": {},
        });
        let file = world.state_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, state.to_string()).unwrap();
        Host { world }
    }

    /// A tunnel as an apply leaves it: its token placed, the unit enabled and running, and the
    /// state remembering what was started.
    fn running() -> Host {
        let host = Host::stopped().with_token().with_link().with_active();
        let mut state = host.world.state_json();
        state["tunnel_applied"] = json!("cloudflared-1");
        fs::write(host.world.state_file(), state.to_string()).unwrap();
        host.world.clear_calls();
        host
    }

    fn with_token(self) -> Host {
        let token = self.world.paths.tunnel_token();
        fs::create_dir_all(token.parent().unwrap()).unwrap();
        fs::write(token, "a-token").unwrap();
        self
    }

    fn with_link(self) -> Host {
        let link = self.link();
        fs::create_dir_all(link.parent().unwrap()).unwrap();
        symlink("/etc/systemd/user/drydock-tunnel.service", link).unwrap();
        self
    }

    fn with_active(self) -> Host {
        File::create(self.world.standins.dir.join("active")).unwrap();
        self
    }

    fn link(&self) -> PathBuf {
        self.world
            .paths
            .drydock_home()
            .join(".config/systemd/user/default.target.wants/drydock-tunnel.service")
    }

    fn stop(&self) -> (Result<i32>, String) {
        let args = ["stop-tunnel".to_owned()];
        let mut out = Vec::new();
        let result = run_with_exe(
            &self.world.exe,
            &args,
            &self.world.paths,
            &self.world.runner(),
            &mut Cursor::new(&b""[..]),
            &mut out,
        );
        (result, String::from_utf8(out).unwrap())
    }

    fn disabled_anything(&self) -> bool {
        self.world.calls().iter().any(|c| c.contains("[disable]"))
    }

    fn open_steps(&self) -> Vec<String> {
        let journal = Journal::new(self.world.paths.journal());
        journal.open_steps().unwrap().into_iter().collect()
    }

    fn marker(&self) -> Value {
        self.world.state_json()["tunnel_applied"].clone()
    }

    fn is_stopped(&self) -> bool {
        let running = self.world.standins.dir.join("active").exists();
        let linked = self.link().is_symlink();
        !(running || linked || self.world.paths.tunnel_token().exists())
    }
}

#[test]
fn stopping_a_running_tunnel_stops_it_removes_its_token_and_forgets_what_was_started() {
    let host = Host::running();

    let (result, out) = host.stop();

    assert_eq!(result, Ok(0));
    assert_eq!(out, "tunnel stopped\n");
    assert!(host.is_stopped());
    assert_eq!(host.marker(), Value::Null);
    assert_eq!(host.open_steps(), Vec::<String>::new());
    let home = host.world.paths.drydock_home().display().to_string();
    let disable = format!(
        "runuser [-u] [drydock] [--] [env] [HOME={home}] [XDG_RUNTIME_DIR=/run/user/995] [systemctl] [--user] [disable] [--now] [drydock-tunnel.service]"
    );
    assert!(
        host.world.calls().contains(&disable),
        "{:?}",
        host.world.calls()
    );
}

#[test]
fn stopping_a_stopped_tunnel_says_so_changes_nothing_and_succeeds() {
    let host = Host::running();
    host.stop().0.unwrap();
    let before = host.world.snapshot();
    host.world.clear_calls();

    let (result, out) = host.stop();

    assert_eq!(result, Ok(0));
    assert_eq!(out, "tunnel: already stopped\n");
    assert_eq!(host.world.snapshot(), before);
    assert!(!host.disabled_anything());
}

#[test]
fn any_one_of_the_unit_running_enabled_or_holding_its_token_is_a_tunnel_still_to_stop() {
    let rows: [(&str, SetUp); 3] = [
        ("only running", Host::with_active),
        ("only enabled", Host::with_link),
        ("only its token placed", Host::with_token),
    ];
    for (case, set_up) in rows {
        let host = set_up(Host::stopped());

        let (result, out) = host.stop();

        assert_eq!(result, Ok(0), "{case}");
        assert_eq!(out, "tunnel stopped\n", "{case}");
        assert!(host.is_stopped(), "{case}");
    }
}

#[test]
fn a_stop_that_failed_midway_leaves_its_step_open_and_the_next_stop_finishes_it() {
    // (case, the call that fails, the calls that disable the unit in all: a stop that finds it
    // already disabled does not disable it again)
    for (case, failing, disables) in [
        ("the unit cannot be disabled", "fail-disable", 2),
        ("the token cannot be removed", "fail-rm", 1),
    ] {
        let host = Host::running();
        let fail = host.world.standins.dir.join(failing);
        File::create(&fail).unwrap();
        assert!(host.stop().0.is_err(), "{case}");
        fs::remove_file(fail).unwrap();
        assert_eq!(host.open_steps(), ["tunnel-stop"], "{case}");
        // The marker is gone before the unit is touched, so the next apply starts what it enables.
        assert_eq!(host.marker(), Value::Null, "{case}");

        let (result, out) = host.stop();

        assert_eq!(result, Ok(0), "{case}");
        assert_eq!(out, "tunnel stopped\n", "{case}");
        assert!(host.is_stopped(), "{case}");
        assert_eq!(host.open_steps(), Vec::<String>::new(), "{case}");
        let calls = host.world.calls();
        let disabled = calls.iter().filter(|c| c.contains("[disable]")).count();
        assert_eq!(disabled, disables, "{case}: {calls:?}");
    }
}

#[test]
fn an_open_stop_step_alone_makes_the_next_stop_finish_and_close_it() {
    let host = Host::stopped();
    fs::write(host.world.paths.journal(), "starting tunnel-stop\n").unwrap();
    let mut state = host.world.state_json();
    state["tunnel_applied"] = json!("cloudflared-1");
    fs::write(host.world.state_file(), state.to_string()).unwrap();

    let (result, out) = host.stop();

    assert_eq!(result, Ok(0));
    assert_eq!(out, "tunnel stopped\n");
    assert_eq!(host.marker(), Value::Null);
    assert_eq!(host.open_steps(), Vec::<String>::new());
}
