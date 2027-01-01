//! The services and users phases in one run, as the server runs them: what the journal and the
//! state hold when a run fails or dies between them, and what the next run makes of it.

mod common;

use std::fs;
use std::time::Duration;

use common::platform_world::{ALL_STEPS, Run, World, doc, fail, request};
use common::world::{KEY_A, uid, user_step};
use drydock_core::error::Result;
use drydock_core::paths::APP_USER_PREFIX;
use drydock_core::request::Outcome;
use drydock_server::{Ctx, Phase, Report, services, users};
use serde_json::{Value, json};

const SERVICES_ROW: Phase = Phase {
    name: "services",
    plan: services::plan,
    apply: services::apply,
};
const USERS_ROW: Phase = Phase {
    name: "users",
    plan: users::plan,
    apply: users::apply,
};
const BOTH: [Phase; 2] = [SERVICES_ROW, USERS_ROW];
const SERVICES: [Phase; 1] = [SERVICES_ROW];

const SET_HEARTH: &str = "starting service-set hearth\n";

// Records the call, what the journal held when a Service was set, and the status; refuses to
// set a Service while `serve-fails` is there.
const TAILSCALE: &str = r#"#!/bin/sh
echo "tailscale $*" >>__LOG__/calls
case "$*" in
  "serve status --json") cat __LOG__/status.json ;;
  *--service*)
    cat __ROOT__/var/lib/drydock/journal >>__LOG__/journal-at-serve 2>/dev/null
    [ ! -e __LOG__/serve-fails ] || exit 1 ;;
esac
exit 0
"#;

const USERADD: &str = r#"#!/bin/sh
[ ! -e __LOG__/useradd-fails ] || exit 1
while [ $# -gt 1 ]; do case "$1" in -u) uid=$2; shift 2;; -K|-s) shift 2;; *) shift;; esac; done
echo "$1:x:$uid:$uid::/home/$1:/bin/bash" >>__ROOT__/etc/passwd
mkdir -p "__ROOT__/home/$1"
"#;

// Gives an account the sub-ids it is told to.
const SUB_IDS: &str = r#"#!/bin/sh
case $1 in --add-subuids) file=subuid ;; --add-subgids) file=subgid ;; *) exit 0 ;; esac
echo "$3:${2%-*}:$((${2#*-} - ${2%-*} + 1))" >>"__ROOT__/etc/$file"
"#;

// The real stand-in runs only for `drydock`; the users phase reloads sshd as root.
const SYSTEMCTL: &str =
    "#!/bin/sh\n[ \"$FAKE_AS\" != drydock ] || exec __LOG__/../bin/systemctl-drydock \"$@\"\n";

/// A server whose platform has converged and whose users phase finds nothing else to do
/// than what a test sets up: the tools are built, the stand-in `tailscale` shows no Service.
struct Server {
    world: World,
}

impl Server {
    fn new() -> Server {
        let world = World::applied();
        let bin = world.dir.join("bin");
        fs::rename(bin.join("systemctl"), bin.join("systemctl-drydock")).unwrap();
        world.script("bin/systemctl", SYSTEMCTL);
        world.script("bin/tailscale", TAILSCALE);
        world.script("bin/useradd", USERADD);
        for quiet in ["usermod", "loginctl", "systemd-tmpfiles"] {
            world.script(&format!("bin/{quiet}"), "#!/bin/sh\nexit 0\n");
        }
        let paths = world.paths();
        for folder in [paths.app_profile(), paths.containers_dir()] {
            fs::create_dir_all(folder).unwrap();
        }
        for file in [
            paths.containers_dir().join("registries.conf"),
            paths.containers_dir().join("policy.json"),
            paths.environment_d(),
        ] {
            fs::create_dir_all(file.parent().unwrap()).unwrap();
            fs::write(file, "").unwrap();
        }
        fs::create_dir_all(paths.passwd().parent().unwrap()).unwrap();
        fs::write(
            paths.passwd(),
            "root:x:0:0::/root:/bin/sh\ndrydock:x:995:995::/home/drydock:/usr/sbin/nologin\n",
        )
        .unwrap();
        fs::write(paths.group(), "root:x:0:\ndrydock:x:995:\n").unwrap();
        let server = Server { world };
        server.set_state(json!({}));
        server.set_live(false);
        server
    }

    fn set_state(&self, apps: Value) {
        let state = json!({
            "version": 1,
            "vault": null,
            "drydock_commit": common::platform_world::SHA,
            "cloudflare_hash": null,
            "tunnel_applied": null,
            "apps": apps,
        });
        fs::write(self.world.paths().state_file(), state.to_string()).unwrap();
    }

    /// The state holds alpha, with no route, and so does the password file.
    fn record_alpha(&self) {
        self.set_state(json!({
            "alpha": {"uid": uid("alpha"), "secrets_item": null, "private": [], "retired": false}
        }));
        let name = format!("{APP_USER_PREFIX}alpha");
        let passwd = self.world.paths().passwd();
        let mut text = fs::read_to_string(&passwd).unwrap();
        let uid = uid("alpha");
        text.push_str(&format!("{name}:x:{uid}:{uid}::/home/{name}:/bin/bash\n"));
        fs::write(passwd, text).unwrap();
        fs::create_dir_all(self.world.root().join("home").join(name)).unwrap();
    }

    fn set_live(&self, live: bool) {
        let status = if live {
            r#"{"Services":{"svc:hearth":{"Web":{"hearth.example.ts.net:443":{"Handlers":{"/":{"Proxy":"http://127.0.0.1:18002"}}}}}}}"#
        } else {
            r#"{"Services":{}}"#
        };
        self.world.flag("status.json", status);
    }

    fn write_journal(&self, text: &str) {
        let path = self.world.paths().journal();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn journal(&self) -> Option<String> {
        fs::read_to_string(self.world.paths().journal()).ok()
    }

    fn state(&self) -> Value {
        serde_json::from_str(&fs::read_to_string(self.world.paths().state_file()).unwrap()).unwrap()
    }

    /// The journal as the stand-in `tailscale` found it each time it set a Service.
    fn journal_at_serve(&self) -> String {
        self.world.log("journal-at-serve")
    }

    /// Alpha wants the route `hearth` on port 18002, or none.
    fn run(&self, phases: &[Phase], command: &str, route: bool) -> Run {
        let request = json!({
            "version": 1,
            "apps": {"alpha": {
                "login_key": KEY_A,
                "port": 18002,
                "private": route.then_some("hearth"),
                "environment": null,
                "environment_token": null,
            }},
            "tunnel_token": null,
            "storage": null,
        });
        self.world
            .command_with(phases, command, &request.to_string())
    }
}

fn steps(run: &Run) -> Vec<String> {
    let outcome = Outcome::parse(&run.document()).unwrap();
    outcome
        .steps
        .iter()
        .map(|step| serde_json::to_string(step).unwrap())
        .collect()
}

#[test]
fn a_service_set_for_an_app_the_state_lacks_stays_open_when_the_users_phase_fails_after_it() {
    let server = Server::new();
    server.world.flag("useradd-fails", "");

    let run = server.run(&BOTH, "apply", true);

    assert_eq!(run.failed().0, "users");
    assert_eq!(
        (server.state()["apps"].clone(), server.journal()),
        (json!({}), Some(SET_HEARTH.to_owned()))
    );
}

#[test]
fn a_service_that_failed_to_be_set_keeps_its_step_open_and_the_rerun_closes_it() {
    let server = Server::new();
    server.record_alpha();
    server.world.flag("serve-fails", "");

    let failed = server.run(&SERVICES, "apply", true);

    assert_eq!(failed.failed().0, "services");
    assert_eq!(
        (
            server.state()["apps"]["alpha"]["private"].clone(),
            server.journal()
        ),
        (json!([]), Some(SET_HEARTH.to_owned()))
    );

    fs::remove_file(server.world.dir.join("log/serve-fails")).unwrap();
    let rerun = server.run(&SERVICES, "apply", true);

    rerun.ok();
    assert_eq!(
        (
            server.state()["apps"]["alpha"]["private"].clone(),
            server.journal()
        ),
        (json!([{"name": "hearth", "port": 18002}]), None)
    );
}

#[test]
fn the_rerun_after_a_failed_users_phase_records_the_route_under_its_app_and_ends_with_no_journal() {
    let server = Server::new();
    server.set_live(true);
    server.write_journal(SET_HEARTH);

    let run = server.run(&BOTH, "apply", true);

    run.ok();
    assert_eq!(
        (
            server.state()["apps"]["alpha"]["private"].clone(),
            server.journal()
        ),
        (json!([{"name": "hearth", "port": 18002}]), None)
    );
}

#[test]
fn an_open_start_of_a_route_the_state_already_records_is_closed_by_the_next_run() {
    // A run killed after it saved the state and before it closed the step.
    let server = Server::new();
    server.set_state(json!({
        "alpha": {
            "uid": uid("alpha"),
            "secrets_item": null,
            "private": [{"name": "hearth", "port": 18002}],
            "retired": false
        }
    }));
    server.set_live(true);
    server.write_journal(SET_HEARTH);

    let run = server.run(&SERVICES, "apply", true);

    run.ok();
    assert_eq!(
        (
            server.state()["apps"]["alpha"]["private"].clone(),
            server.journal(),
            server.journal_at_serve()
        ),
        (
            json!([{"name": "hearth", "port": 18002}]),
            None,
            String::new()
        )
    );
}

#[test]
fn a_run_killed_after_the_set_is_finished_by_the_rerun_without_setting_again() {
    let server = Server::new();
    server.record_alpha();
    server.set_live(true);
    server.write_journal(SET_HEARTH);

    let plan = server.run(&BOTH, "plan", true);
    let applied = server.run(&BOTH, "apply", true);

    let planned = steps(&plan);
    let alpha_changed = user_step("alpha", "changed");
    assert!(planned.contains(&alpha_changed), "{planned:?}");
    assert!(
        planned
            .iter()
            .all(|step| !step.contains(r#""step":"service""#)),
        "{planned:?}"
    );
    applied.ok();
    assert_eq!(
        (
            server.state()["apps"]["alpha"]["private"].clone(),
            server.journal(),
            server.journal_at_serve()
        ),
        (
            json!([{"name": "hearth", "port": 18002}]),
            None,
            String::new()
        )
    );
}

// The phase as it is, but for its wait between the drain and the clear.
fn services_at_once(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let mut io = services::Io {
        drain_wait: Duration::ZERO,
        pause: &|_| (),
    };
    services::apply_with(ctx, &mut io, report)
}

#[test]
fn an_app_that_stays_gets_and_loses_its_private_name_with_nothing_else_done_to_it() {
    let at_once = Phase {
        apply: services_at_once,
        ..SERVICES_ROW
    };
    let phases = [at_once, USERS_ROW];
    let server = Server::new();
    server.record_alpha();
    server.world.script("bin/usermod", SUB_IDS);
    server.run(&phases, "apply", false).ok();
    for program in ["usermod", "loginctl", "useradd", "systemctl"] {
        let log = format!("#!/bin/sh\necho \"{program} $*\" >>__LOG__/calls\n");
        server.world.script(&format!("bin/{program}"), &log);
    }
    let calls = || {
        let all = server.world.log("calls");
        // What only reads: the live Services, and the platform phase's checks as `drydock`.
        let reads = |call: &&str| {
            call.starts_with("runuser -u drydock") || *call == "tailscale serve status --json"
        };
        let changes = all.lines().filter(|call| !reads(call));
        changes.map(str::to_owned).collect::<Vec<_>>()
    };
    let before = calls().len();

    server.run(&phases, "apply", true).ok();
    let on = server.state()["apps"]["alpha"]["private"].clone();
    server.set_live(true);
    server.run(&phases, "apply", false).ok();

    assert_eq!(on, json!([{"name": "hearth", "port": 18002}]));
    assert_eq!(server.state()["apps"]["alpha"]["private"], json!([]));
    assert_eq!(
        calls()[before..],
        [
            "tailscale serve --service=svc:hearth --https=443 http://127.0.0.1:18002",
            "tailscale serve drain svc:hearth",
            "tailscale serve clear svc:hearth",
        ]
    );
}

#[test]
fn a_journal_with_a_bad_line_is_the_failure_of_the_services_phase_in_a_plan_and_an_apply() {
    let server = Server::new();
    server.write_journal("garbage\n");
    let path = server.world.paths().journal();
    let message = format!(
        "{}:1: not a journal line (expected `starting <what>` or `done <what>`)",
        path.display()
    );
    let want = format!("{}\n", doc(&[], &fail("services", &message)));
    let before = server.world.snapshot();

    let plan = server.run(&SERVICES, "plan", true);
    let after_plan = server.world.snapshot();
    let applied = server.run(&SERVICES, "apply", true);

    assert_eq!((plan.out, after_plan), (want.clone(), before));
    assert_eq!(applied.out, want);
    assert_eq!(server.journal().as_deref(), Some("garbage\n"));
}

#[test]
fn a_journal_that_is_a_folder_fails_the_services_phase_after_the_platform_steps() {
    let world = World::new();
    let path = world.paths().journal();
    fs::create_dir_all(&path).unwrap();

    let run = world.command_with(&SERVICES, "plan", &request());

    let (step, message) = run.failed();
    assert_eq!(step, "services");
    assert!(message.starts_with(path.to_str().unwrap()), "{message}");
    let outcome = Outcome::parse(&run.document()).unwrap();
    let found: Vec<String> = outcome
        .steps
        .iter()
        .map(|s| serde_json::to_string(s).unwrap())
        .collect();
    assert_eq!(found, ALL_STEPS);
}
