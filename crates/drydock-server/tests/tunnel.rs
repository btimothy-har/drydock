//! The tunnel phase and its token: the run token placed once for `drydock` from the request,
//! the unit installed, enabled and restarted only when cloudflared or the unit changed, in a
//! scratch root with stand-ins for `runuser` (which also plays `systemctl --user`) and for
//! the program that writes the token.

mod common;

use std::fs;
use std::io::Cursor;
use std::os::unix::fs::{MetadataExt, PermissionsExt, symlink};
use std::path::Path;

use common::world::{
    COMMIT_1, KEY_H, VAULT, World, outcome, shown, sshd_step, tools_step, vault_step,
};
use drydock_core::error::Result;
use drydock_core::process::Secret;
use drydock_core::request::Request;
use drydock_server::tunnel::{place_token, put_private, stop};
use drydock_server::{Ctx, PHASES, Report};
use serde_json::{Value, json};

const TOKEN: &str = "eyJhIjoiMSJ9+/x==";
const UNIT_TEXT: &str = "[Service]\nExecStart=%h/.nix-profile/bin/cloudflared tunnel run\n";

const TOKEN_STEP: &str = r#"{"step":"tunnel-token","did":"created"}"#;
const UNIT_STEP: &str = r#"{"step":"tunnel-unit","did":"changed"}"#;
const ENABLE_STEP: &str = r#"{"step":"tunnel-enable","did":"changed"}"#;
const RESTART_STEP: &str = r#"{"step":"tunnel-restart","did":"changed"}"#;
const NO_TOKEN_NOTE: &str =
    "tunnel: no run token placed and the request carries none, so the tunnel is left alone";

/// The document of a run that stopped at no failure.
fn document(steps: &[&str]) -> String {
    format!(
        "{{\"version\":1,\"steps\":[{}],\"notes\":[],\"failed\":null}}\n",
        steps.join(",")
    )
}

// Writes down each call and the environment it got. `sh -c` runs as itself (or fails with status 1, as a
// `runuser` that cannot switch account does); `env .. systemctl
// --user <verb>` is a systemctl that fails when `fail-<verb>` exists and, for `enable`, links
// the unit as the real one does.
const RUNUSER: &str = r#"#!/bin/sh
d=@DIR@; root=@ROOT@
{ printf runuser; for a in "$@"; do printf ' [%s]' "$a"; done; echo; } >>"$d/calls"
env >>"$d/envs"
shift 3
case $1 in
  sh) [ -e "$d/fail-sh" ] && exit 1; shift; exec /bin/sh "$@" ;;
  env)
    shift
    while case $1 in *=*) true;; *) false;; esac; do shift; done
    verb=$3
    [ -e "$d/fail-$verb" ] && exit 1
    if [ "$verb" = disable ]; then
      rm -f "$root/home/drydock/.config/systemd/user/default.target.wants/drydock-tunnel.service"
    fi
    if [ "$verb" = enable ]; then
      w="$root/home/drydock/.config/systemd/user/default.target.wants"
      mkdir -p "$w"; ln -sfn /etc/systemd/user/drydock-tunnel.service "$w/drydock-tunnel.service"
    fi
    exit 0 ;;
  *) exec "$@" ;;
esac
"#;

// Stands for `drydock-server put-private`: keeps the first line of standard input.
const PUT_PRIVATE: &str = r#"#!/bin/sh
d=${0%/*}
[ -e "$d/fail-put-private" ] && exit 1
IFS= read -r line
printf '%s' "$line" >"$d/stdin"
"#;

struct Host {
    world: World,
}

impl Host {
    /// A server whose profile has cloudflared and whose stage has the unit, and which has no
    /// token yet.
    fn new() -> Host {
        let world = World::new();
        let dir = &world.standins.dir;
        let runuser = RUNUSER
            .replace("@DIR@", dir.to_str().unwrap())
            .replace("@ROOT@", world.root.to_str().unwrap());
        world.standins.script("runuser", &runuser);
        world.standins.script("drydock-server", PUT_PRIVATE);
        // A profile is a chain: `.nix-profile` links to a generation, whose cloudflared links to the store.
        let home = world.paths.drydock_home();
        for generation in ["profile-1", "profile-2"] {
            let bin = home.join(generation).join("bin");
            fs::create_dir_all(&bin).unwrap();
            symlink(dir.join("cf-1"), bin.join("cloudflared")).unwrap();
            let op = bin.join("op");
            fs::write(&op, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&op, fs::Permissions::from_mode(0o755)).unwrap();
        }
        symlink(home.join("profile-1"), home.join(".nix-profile")).unwrap();
        for store_file in ["cf-1", "cf-2"] {
            let file = dir.join(store_file);
            fs::write(&file, "#!/bin/sh\n").unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o755)).unwrap();
        }
        // The platform has switched the profile for the staged commit.
        let applied = world.paths.applied_commit();
        fs::create_dir_all(applied.parent().unwrap()).unwrap();
        fs::write(applied, COMMIT_1).unwrap();
        let host = Host { world };
        host.stage_unit(UNIT_TEXT);
        host.write_state(&json!({
            "version": 1, "vault": null, "drydock_commit": "0".repeat(40),
            "cloudflare_hash": null, "tunnel_applied": null, "apps": {},
        }));
        host
    }

    fn with_token() -> Host {
        let host = Host::new();
        let token = host.world.paths.tunnel_token();
        fs::create_dir_all(token.parent().unwrap()).unwrap();
        fs::write(token, TOKEN).unwrap();
        host
    }

    /// A server whose tunnel is done.
    fn applied() -> Host {
        let host = Host::with_token();
        host.apply().unwrap();
        host.world.clear_calls();
        host
    }

    /// The stand-in `tailscale` of a server with no Service.
    fn stand_in_tailscale(&self) {
        self.world.standins.script(
            "tailscale",
            "#!/bin/sh\n[ \"$*\" = \"serve status --json\" ] && echo '{}'\nexit 0\n",
        );
    }

    /// The state the users phase made before this phase: no apps, the commit of no run.
    fn write_state(&self, state: &Value) {
        let file = self.world.state_file();
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, state.to_string()).unwrap();
    }

    fn stage_unit(&self, text: &str) {
        let unit = self.world.stage.join("tree/units/drydock-tunnel.service");
        fs::create_dir_all(unit.parent().unwrap()).unwrap();
        fs::write(unit, text).unwrap();
    }

    fn point_cloudflared_at(&self, store_file: &str) {
        let link = self
            .world
            .paths
            .drydock_home()
            .join(".nix-profile/bin/cloudflared");
        fs::remove_file(&link).unwrap();
        symlink(self.world.standins.dir.join(store_file), link).unwrap();
    }

    fn with_ctx<T>(&self, f: impl FnOnce(&Ctx) -> T) -> T {
        let runner = self.world.runner();
        let request: Request = serde_json::from_value(self.world.request()).unwrap();
        f(&Ctx {
            paths: &self.world.paths,
            runner: &runner,
            request: &request,
            stage: &self.world.stage,
            exe: &self.world.exe,
            held_back: Default::default(),
        })
    }

    fn plan(&self) -> Result<Vec<String>> {
        self.world.plan("tunnel")
    }

    fn apply(&self) -> Result<Vec<String>> {
        self.world.apply("tunnel")
    }

    /// What placing the token reported, steps first.
    fn place(&self, token: &str) -> (Result<()>, Vec<String>) {
        let exe = self.world.standins.dir.join("drydock-server");
        let secret = Secret::token(token.to_owned()).unwrap();
        let mut report = Report::default();
        let result = self.with_ctx(|ctx| place_token(ctx, &exe, secret, &mut report));
        (result, shown(&report))
    }

    /// Puts the token (or none) in the request the next run reads.
    fn supply(&self, token: Option<&str>) {
        let mut request = self.world.request();
        request["tunnel_token"] = json!(token);
        self.world.set_request(&request);
    }

    fn home(&self) -> String {
        self.world.paths.drydock_home().display().to_string()
    }

    /// The `runuser` line of a `systemctl --user <args>` call as `drydock`.
    fn systemctl_line(&self, uid: u32, args: &[&str]) -> String {
        let args: String = args.iter().map(|a| format!(" [{a}]")).collect();
        format!(
            "runuser [-u] [drydock] [--] [env] [HOME={}] [XDG_RUNTIME_DIR=/run/user/{uid}] [systemctl] [--user]{args}",
            self.home()
        )
    }

    fn systemctl_calls(&self) -> Vec<String> {
        self.world
            .calls()
            .into_iter()
            .filter(|c| c.contains("[systemctl]"))
            .collect()
    }

    /// The verbs of every systemctl call, in order.
    fn verbs(&self) -> Vec<String> {
        self.systemctl_calls()
            .iter()
            .map(|c| {
                c.split(" [--user] [")
                    .nth(1)
                    .unwrap()
                    .trim_end_matches(']')
                    .split("] [")
                    .next()
                    .unwrap()
                    .to_owned()
            })
            .collect()
    }

    /// What the state file says the tunnel was last restarted for.
    fn marker(&self) -> Option<String> {
        let state = fs::read_to_string(self.world.state_file()).ok()?;
        let state: serde_json::Value = serde_json::from_str(&state).unwrap();
        state["tunnel_applied"].as_str().map(str::to_owned)
    }

    fn envs(&self) -> String {
        self.world.standins.recorded("envs").unwrap_or_default()
    }
}

fn lines(text: &[&str]) -> Vec<String> {
    text.iter().map(|l| (*l).to_owned()).collect()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().mode() & 0o777
}

#[test]
fn without_the_token_the_plan_says_the_tunnel_is_left_alone_and_changes_and_runs_nothing_else() {
    let host = Host::new();
    let before = host.world.snapshot();

    assert_eq!(host.plan().unwrap(), [NO_TOKEN_NOTE]);
    assert_eq!(host.world.snapshot(), before);
    assert_eq!(host.systemctl_calls(), Vec::<String>::new());
}

#[test]
fn without_the_token_an_apply_reports_the_same_note_and_no_failure_and_installs_nothing() {
    let host = Host::new();
    let before = host.world.snapshot();

    assert_eq!(
        host.world.document(&["tunnel"], true),
        outcome(&[], &[NO_TOKEN_NOTE], None)
    );

    assert_eq!(host.world.snapshot(), before);
    assert_eq!(host.systemctl_calls(), Vec::<String>::new());
}

#[test]
fn with_the_token_a_fresh_server_plans_the_unit_its_enabling_and_the_start() {
    let host = Host::with_token();

    assert_eq!(host.plan().unwrap(), [UNIT_STEP, ENABLE_STEP, RESTART_STEP]);
}

#[test]
fn a_plan_with_the_token_in_the_request_says_what_the_apply_will_do_and_changes_nothing() {
    let host = Host::new();
    host.supply(Some(TOKEN));
    let before = host.world.snapshot();

    assert_eq!(
        host.plan().unwrap(),
        [TOKEN_STEP, UNIT_STEP, ENABLE_STEP, RESTART_STEP]
    );

    assert_eq!(host.world.snapshot(), before);
    assert_eq!(host.systemctl_calls(), Vec::<String>::new());
}

#[test]
fn the_first_apply_prints_its_plan_installs_the_unit_and_writes_the_marker_of_what_it_started() {
    let host = Host::with_token();
    let outside_config = |host: &Host| {
        host.world
            .snapshot()
            .lines()
            .filter(|l| l.starts_with("home/drydock/") && !l.contains(".config"))
            .map(str::to_owned)
            .collect::<Vec<_>>()
    };
    let drydock_home_before = outside_config(&host);

    let printed = host.apply().unwrap();

    // Root writes nothing in drydock's home; only drydock's own `systemctl enable` links the unit.
    assert_eq!(outside_config(&host), drydock_home_before);

    assert_eq!(printed, [UNIT_STEP, ENABLE_STEP, RESTART_STEP]);
    let unit = host.world.paths.tunnel_unit();
    assert_eq!(
        (fs::read_to_string(&unit).unwrap(), mode(&unit)),
        (UNIT_TEXT.to_owned(), 0o644)
    );
    let cloudflared = fs::canonicalize(host.world.standins.dir.join("cf-1")).unwrap();
    assert_eq!(
        host.marker().unwrap(),
        format!("{}\n{UNIT_TEXT}", cloudflared.display())
    );
    host.world.assert_state_shape();
}

#[test]
fn the_first_apply_reloads_enables_then_restarts_as_drydock_with_its_runtime_folder() {
    let host = Host::with_token();

    host.apply().unwrap();

    assert_eq!(
        host.systemctl_calls(),
        [
            host.systemctl_line(995, &["daemon-reload"]),
            host.systemctl_line(995, &["enable", "drydock-tunnel.service"]),
            host.systemctl_line(995, &["restart", "drydock-tunnel.service"]),
        ]
    );
}

#[test]
fn the_runtime_folder_is_the_one_of_the_account_drydock_has() {
    let host = Host::with_token();
    let passwd = host.world.paths.passwd();
    let text = fs::read_to_string(&passwd)
        .unwrap()
        .replace("drydock:x:995:995", "drydock:x:4242:4242");
    fs::write(passwd, text).unwrap();

    host.apply().unwrap();

    assert_eq!(
        host.systemctl_calls()[0],
        host.systemctl_line(4242, &["daemon-reload"])
    );
}

#[test]
fn a_converged_server_plans_and_prints_nothing_changes_no_byte_and_runs_no_systemctl() {
    let host = Host::applied();
    let before = host.world.snapshot();

    assert_eq!(host.plan().unwrap(), Vec::<String>::new());
    assert_eq!(host.apply().unwrap(), Vec::<String>::new());

    assert_eq!(host.world.snapshot(), before);
    assert_eq!(host.systemctl_calls(), Vec::<String>::new());
}

#[test]
fn only_what_changed_is_redone_and_the_tunnel_restarts_only_for_cloudflared_or_the_unit() {
    type Change = fn(&Host);
    let rows: [(&str, Change, &[&str], &[&str]); 6] = [
        (
            "a new commit with the same cloudflared and unit",
            |h| {
                let commit = "b".repeat(40);
                h.world.commit(&commit);
                fs::write(h.world.paths.applied_commit(), commit).unwrap();
            },
            &[],
            &[],
        ),
        (
            "a new profile generation with the same cloudflared",
            |h| {
                let link = h.world.paths.drydock_home().join(".nix-profile");
                fs::remove_file(&link).unwrap();
                symlink(h.world.paths.drydock_home().join("profile-2"), link).unwrap();
            },
            &[],
            &[],
        ),
        (
            "a new cloudflared",
            |h| h.point_cloudflared_at("cf-2"),
            &[RESTART_STEP],
            &["daemon-reload", "restart"],
        ),
        (
            "a changed unit",
            |h| h.stage_unit("[Service]\nExecStart=changed\n"),
            &[UNIT_STEP, RESTART_STEP],
            &["daemon-reload", "restart"],
        ),
        (
            "an installed unit that was edited by hand",
            |h| fs::write(h.world.paths.tunnel_unit(), "edited\n").unwrap(),
            &[UNIT_STEP],
            &["daemon-reload"],
        ),
        (
            "a unit that is no longer enabled",
            |h| {
                fs::remove_file(
                    h.world
                        .paths
                        .drydock_home()
                        .join(".config/systemd/user/default.target.wants/drydock-tunnel.service"),
                )
                .unwrap()
            },
            &[ENABLE_STEP],
            &["daemon-reload", "enable"],
        ),
    ];
    for (name, change, want_plan, want_verbs) in rows {
        let host = Host::applied();
        change(&host);

        assert_eq!(host.plan().unwrap(), lines(want_plan), "{name}: plan");
        assert_eq!(host.apply().unwrap(), lines(want_plan), "{name}: printed");
        assert_eq!(host.verbs(), lines(want_verbs), "{name}: systemctl verbs");
        assert_eq!(
            host.plan().unwrap(),
            Vec::<String>::new(),
            "{name}: converged afterwards"
        );
    }
}

#[test]
fn while_the_profile_step_is_due_the_plan_names_the_restart_and_needs_no_cloudflared_in_it() {
    type Row<'a> = (&'a str, fn() -> Host, &'a [&'a str]);
    let rows: [Row; 2] = [
        (
            "a new commit, whatever cloudflared the old profile has",
            Host::applied,
            &[RESTART_STEP],
        ),
        (
            "a new commit and an old profile without cloudflared",
            || {
                let host = Host::with_token();
                let cloudflared = host.world.paths.drydock_home().join(".nix-profile/bin");
                fs::remove_file(cloudflared.join("cloudflared")).unwrap();
                host
            },
            &[UNIT_STEP, ENABLE_STEP, RESTART_STEP],
        ),
    ];
    for (name, host, want) in rows {
        let host = host();
        host.world.commit(&"b".repeat(40));

        assert_eq!(host.plan().unwrap(), lines(want), "{name}");
    }
}

#[test]
fn a_step_that_fails_ends_the_apply_after_the_steps_before_it_writes_no_marker_and_is_repeated_by_the_next()
 {
    let rows: [(&str, &[&str]); 3] = [
        ("daemon-reload", &[UNIT_STEP]),
        ("enable", &[UNIT_STEP]),
        ("restart", &[UNIT_STEP, ENABLE_STEP]),
    ];
    for (verb, steps_before) in rows {
        let host = Host::with_token();
        host.world.fail(verb);

        let printed = host.world.document(&["tunnel"], true);

        let steps: Vec<String> = steps_before.iter().map(|s| (*s).to_owned()).collect();
        let message = format!("systemctl {verb} failed (exit 1)");
        assert_eq!(
            printed,
            outcome(&steps, &[], Some(("tunnel", &message))),
            "{verb}: document"
        );
        assert_eq!(host.marker(), None, "{verb}: marker");
        fs::remove_file(host.world.standins.dir.join(format!("fail-{verb}"))).unwrap();
        host.apply().unwrap();
        assert_eq!(
            host.plan().unwrap(),
            Vec::<String>::new(),
            "{verb}: converged after the repeat"
        );
    }
}

#[test]
fn a_failed_restart_keeps_the_marker_of_what_was_running() {
    let host = Host::applied();
    let running = host.marker();
    host.point_cloudflared_at("cf-2");
    host.world.fail("restart");

    assert!(host.apply().is_err());

    assert_eq!(host.marker(), running);
    assert_eq!(host.plan().unwrap(), lines(&[RESTART_STEP]));
}

#[test]
fn the_memo_is_added_to_the_state_there_is_with_nothing_else_changed() {
    let mut want = json!({
        "version": 1,
        "vault": VAULT,
        "drydock_commit": "a".repeat(40),
        "cloudflare_hash": null,
        "tunnel_applied": null,
        "apps": {"alpha": {
            "uid": 20001,
            "secrets_item": "app-alpha",
            "private": [{"name": "hearth", "port": 18002}],
            "retired": false,
        }},
    });
    let host = Host::with_token();
    let mut request = host.world.request();
    request["vault"] = json!("another-vault");
    host.world.set_request(&request);
    host.write_state(&want);

    host.apply().unwrap();

    let cloudflared = fs::canonicalize(host.world.standins.dir.join("cf-1")).unwrap();
    want["tunnel_applied"] = json!(format!("{}\n{UNIT_TEXT}", cloudflared.display()));
    assert_eq!(host.world.state_json(), want);
}

#[test]
fn a_server_with_no_state_is_an_error_naming_the_file_and_no_state_is_made() {
    let host = Host::with_token();
    let mut request = host.world.request();
    request["vault"] = json!(VAULT);
    host.world.set_request(&request);
    let file = host.world.state_file();
    fs::remove_file(&file).unwrap();

    let error = host.apply().unwrap_err();

    assert_eq!(
        error.message,
        format!(
            "{} not found: the users phase makes the state",
            file.display()
        )
    );
    assert!(!file.exists());
}

#[test]
fn a_profile_without_cloudflared_is_refused_and_changes_nothing() {
    let host = Host::with_token();
    fs::remove_file(
        host.world
            .paths
            .drydock_home()
            .join(".nix-profile/bin/cloudflared"),
    )
    .unwrap();
    let before = host.world.snapshot();

    let failed = r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"tunnel","message":"the profile has no cloudflared"}}"#;
    assert_eq!(
        host.world.document(&["tunnel"], false),
        format!("{failed}\n")
    );
    assert_eq!(
        host.world.document(&["tunnel"], true),
        format!("{failed}\n")
    );

    assert_eq!(host.world.snapshot(), before);
    assert_eq!(host.systemctl_calls(), Vec::<String>::new());
}

#[test]
fn a_stage_without_the_unit_is_refused() {
    let host = Host::with_token();
    fs::remove_file(host.world.stage.join("tree/units/drydock-tunnel.service")).unwrap();

    assert!(
        host.apply()
            .unwrap_err()
            .message
            .contains("drydock-tunnel.service")
    );
}

#[test]
fn a_server_without_the_account_drydock_is_refused_before_any_change() {
    let host = Host::with_token();
    let passwd = host.world.paths.passwd();
    fs::write(&passwd, "root:x:0:0::/root:/bin/sh\n").unwrap();
    let before = host.world.snapshot();

    assert!(
        host.apply()
            .unwrap_err()
            .message
            .contains("no drydock account")
    );

    assert_eq!(host.world.snapshot(), before);
}

#[test]
fn an_ordinary_user_is_refused_by_the_apply_before_anything_runs_as_drydock() {
    let host = Host::with_token();
    host.world.run_as(995);

    let applied = host.apply().unwrap_err();

    assert!(applied.message.contains("apply must run as root"));
    assert!(host.world.calls().iter().all(|c| c.starts_with("id ")));
}

#[test]
fn placing_runs_put_private_as_drydock_with_the_token_on_standard_input_and_says_so() {
    let host = Host::new();

    let (placed, out) = host.place(TOKEN);

    placed.unwrap();
    assert_eq!(out, [TOKEN_STEP]);
    let exe = host.world.standins.dir.join("drydock-server");
    let token_file = host.world.paths.tunnel_token();
    let put = format!(
        "runuser [-u] [drydock] [--] [{}] [put-private] [{}]",
        exe.display(),
        token_file.display()
    );
    assert_eq!(
        host.world
            .calls()
            .iter()
            .filter(|c| c.contains("put-private"))
            .collect::<Vec<_>>(),
        [&put]
    );
    assert_eq!(host.world.standins.recorded("stdin").unwrap(), TOKEN);
}

#[test]
fn a_supplied_token_is_placed_privately_and_the_unit_follows_in_the_same_apply() {
    let host = Host::new();
    // The real `put-private`, as the program runs it as `drydock`.
    host.world.standins.script(
        "drydock-server",
        &format!(
            "#!/bin/sh\nexec {} \"$@\"\n",
            env!("CARGO_BIN_EXE_drydock-server")
        ),
    );
    host.supply(Some(TOKEN));

    let document = host.world.document(&["tunnel"], true);

    assert_eq!(
        document,
        self::document(&[TOKEN_STEP, UNIT_STEP, ENABLE_STEP, RESTART_STEP])
    );
    let file = host.world.paths.tunnel_token();
    assert_eq!(fs::read_to_string(&file).unwrap(), TOKEN);
    assert_eq!((mode(&file), mode(file.parent().unwrap())), (0o600, 0o700));
    let everything = [host.world.calls().join("\n"), host.envs(), document];
    assert_eq!(
        everything
            .iter()
            .filter(|text| text.contains(TOKEN))
            .count(),
        0
    );
}

#[test]
fn a_token_that_is_placed_is_never_replaced_and_the_request_token_is_ignored() {
    let host = Host::applied();

    let (result, printed) = host.place("other-token");

    result.unwrap();
    assert_eq!(printed, Vec::<String>::new());
    assert_eq!(
        host.world
            .calls()
            .iter()
            .filter(|c| c.contains("put-private"))
            .count(),
        0
    );
    assert_eq!(
        fs::read_to_string(host.world.paths.tunnel_token()).unwrap(),
        TOKEN
    );
}

#[test]
fn an_apply_with_a_token_in_the_request_reports_nothing_when_the_token_is_placed() {
    let host = Host::applied();
    host.supply(Some("other-token"));

    let printed = host.apply().unwrap();

    assert_eq!(printed, Vec::<String>::new());
    assert_eq!(
        fs::read_to_string(host.world.paths.tunnel_token()).unwrap(),
        TOKEN
    );
}

#[test]
fn a_put_private_that_fails_ends_the_apply_as_the_failure_of_the_token_without_quoting_it() {
    let host = Host::new();
    host.supply(Some(TOKEN));
    host.world.fail("put-private");

    let printed = host.world.document(&["tunnel"], true);

    assert_eq!(
        printed,
        outcome(
            &[],
            &[],
            Some(("tunnel-token", "placing the tunnel token failed (exit 1)"))
        )
    );
    assert!(!printed.contains(TOKEN));
}

#[test]
fn put_private_writes_the_bare_token_for_its_owner_alone_by_rename_replacing_a_link() {
    let dir = std::env::temp_dir().join(format!("drydock-put-private-link-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    let target = dir.join("victim");
    let file = dir.join("drydock/tunnel-token");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&target, "untouched").unwrap();
    symlink(&target, &file).unwrap();

    put_private(&file, &mut Cursor::new(format!("{TOKEN}\n"))).unwrap();

    assert_eq!(fs::read_to_string(&file).unwrap(), TOKEN);
    assert_eq!(fs::read_to_string(&target).unwrap(), "untouched");
    assert_eq!(mode(&file), 0o600);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn put_private_makes_the_folder_private_and_refuses_an_empty_or_malformed_token_writing_nothing() {
    let dir =
        std::env::temp_dir().join(format!("drydock-put-private-folder-{}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    put_private(
        &dir.join("new/tunnel-token"),
        &mut Cursor::new(format!("{TOKEN}\n")),
    )
    .unwrap();
    assert_eq!(mode(&dir.join("new")), 0o700);

    for input in ["", "\n", "bad token;rm\n"] {
        let file = dir.join("refused/tunnel-token");
        assert!(
            put_private(&file, &mut Cursor::new(input)).is_err(),
            "{input:?}"
        );
        assert!(
            !file.exists() && !dir.join("refused").exists(),
            "{input:?}: something was written"
        );
    }
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn a_check_that_cannot_run_as_drydock_is_an_error_never_taken_for_no_token() {
    let host = Host::with_token();
    host.world.fail("sh");

    assert!(
        host.plan()
            .unwrap_err()
            .message
            .contains("cannot run a check as drydock")
    );
    assert!(
        host.apply()
            .unwrap_err()
            .message
            .contains("cannot run a check as drydock")
    );
    let (placed, out) = host.place(TOKEN);
    assert!(
        placed
            .unwrap_err()
            .message
            .contains("cannot run a check as drydock")
    );
    assert_eq!(out, Vec::<String>::new());
    assert_eq!(
        host.world
            .calls()
            .iter()
            .filter(|c| c.contains("put-private"))
            .count(),
        0
    );
}

#[test]
fn put_private_makes_a_folder_that_already_exists_private_too() {
    let dir = std::env::temp_dir().join(format!("drydock-put-private-{}", std::process::id()));
    let folder = dir.join("existing");
    fs::create_dir_all(&folder).unwrap();
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();

    put_private(
        &folder.join("tunnel-token"),
        &mut Cursor::new(format!("{TOKEN}\n")),
    )
    .unwrap();

    assert_eq!(mode(&folder), 0o700);
    fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn services_users_and_tunnel_are_planned_and_applied_as_one_run_in_the_order_of_the_phase_table() {
    let host = Host::with_token();
    host.stand_in_tailscale();
    host.world.set_request(&json!({
        "version": 1,
        "vault": VAULT,
        "apps": {"hearth": {"login_key": KEY_H, "port": 18002, "private": "hearth", "secrets_item": null}},
        "tunnel_token": null,
        "vault_token": null,
    }));
    let rows: Vec<&str> = PHASES.iter().map(|phase| phase.name).collect();

    let planned = host.world.plan_in_one_run(&rows).unwrap();
    let applied = host.world.apply_in_one_run(&rows).unwrap();

    assert_eq!(
        planned,
        [
            r#"{"step":"service","app":"hearth","did":"created"}"#,
            r#"{"step":"tools","did":"changed"}"#,
            r#"{"step":"sshd","did":"changed"}"#,
            r#"{"step":"vault","did":"changed"}"#,
            r#"{"step":"user","app":"hearth","did":"created","uid":20000}"#,
            r#"{"step":"key","app":"hearth","did":"changed"}"#,
            r#"{"step":"secrets-folder","app":"hearth","did":"changed"}"#,
            UNIT_STEP,
            ENABLE_STEP,
            RESTART_STEP,
        ]
    );
    assert_eq!(applied, planned);
}

#[test]
fn a_server_with_no_token_placed_and_none_in_the_request_plans_and_applies_the_same_note_in_a_whole_run()
 {
    let host = Host::new();
    host.stand_in_tailscale();
    let rows: Vec<&str> = PHASES.iter().map(|phase| phase.name).collect();

    let planned = host.world.document(&rows, false);
    let applied = host.world.document(&rows, true);

    assert_eq!(
        planned,
        outcome(
            &[tools_step(), sshd_step(), vault_step()],
            &[NO_TOKEN_NOTE],
            None
        )
    );
    assert_eq!(applied, planned);
}

#[test]
fn after_a_stop_an_apply_with_the_token_places_it_and_starts_the_tunnel_again_not_only_enables_it()
{
    let host = Host::applied();
    let mut said = Vec::new();
    stop(&host.world.paths, &host.world.runner(), &mut said).unwrap();
    // `put-private` as the real one does: the token lands in the platform user's file.
    let token = host.world.paths.tunnel_token();
    let put = format!(
        "#!/bin/sh\nIFS= read -r line\nprintf '%s' \"$line\" >{}\n",
        token.display()
    );
    host.world.standins.script("drydock-server", &put);
    host.supply(Some(TOKEN));
    host.world.clear_calls();

    let printed = host.apply().unwrap();

    assert_eq!(printed, [TOKEN_STEP, ENABLE_STEP, RESTART_STEP]);
}
