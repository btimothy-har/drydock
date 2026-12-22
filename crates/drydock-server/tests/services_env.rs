//! `DRYDOCK_SERVICES_DRAIN_WAIT` as the services row of the phase table reads it. The only test
//! in this file, so setting the variable disturbs no other.

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::world::{COMMIT_1, KEY_A, VAULT, World, uid};
use serde_json::json;

const TAILSCALE: &str = "#!/bin/sh\nd=${0%/*}\necho \"$*\" >>\"$d/calls\"\n[ \"$*\" = \"serve status --json\" ] && cat \"$d/status.json\"\nexit 0\n";

#[test]
fn the_phase_refuses_a_bad_drain_wait_before_any_call_and_takes_whole_seconds() {
    let world = World::new();
    world.standins.script("tailscale", TAILSCALE);
    world.set_request(&json!({
        "version": 1,
        "vault": VAULT,
        "apps": {"alpha": {"login_key": KEY_A, "port": 18000, "private": null, "secrets_item": "app-alpha"}},
        "tunnel_token": null,
        "vault_token": null,
        "storage": null,
    }));
    fs::create_dir_all(world.state_file().parent().unwrap()).unwrap();
    fs::write(
        world.state_file(),
        format!(r#"{{"version":1,"vault":"{VAULT}","drydock_commit":"{COMMIT_1}","cloudflare_hash":null,"apps":{{"alpha":{{"uid":{},"secrets_item":"app-alpha","private":[{{"name":"old-admin","port":18020}}],"retired":false}}}}}}"#, uid("alpha")),
    )
    .unwrap();
    fs::write(
        world.standins.dir.join("status.json"),
        r#"{"Services":{"svc:old-admin":{"Web":{"h:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:18020"}}}}}}}"#,
    )
    .unwrap();

    // SAFETY: the only test of this binary, so no other thread reads the environment.
    unsafe { std::env::set_var("DRYDOCK_SERVICES_DRAIN_WAIT", "soon") };
    let refused = world.apply("services").unwrap_err();
    assert!(refused.message.contains("DRYDOCK_SERVICES_DRAIN_WAIT"));
    assert_eq!(world.calls(), Vec::<String>::new());

    unsafe { std::env::set_var("DRYDOCK_SERVICES_DRAIN_WAIT", "0") };
    let started = Instant::now();
    let steps = world.apply("services").unwrap();
    assert_eq!(
        steps,
        [r#"{"step":"service","app":"alpha","did":"removed"}"#]
    );
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the default wait was used"
    );
    assert_eq!(
        world.calls(),
        [
            "id [-u]",
            "serve status --json",
            "serve drain svc:old-admin",
            "serve clear svc:old-admin"
        ]
    );
}
