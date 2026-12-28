//! The call to a server's program: what `Remote` sends to a stand-in `ssh` that models a
//! server, with the tree this program carries.

mod support;

use std::fs;
use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use drydock::model::ServerLists;
use drydock::release_input;
use drydock::remote::{HeldLists, Planned, Remote, ServerToolchain, Switched, UNREACHABLE};
use drydock::server_tree::{self, name, tar};
use drydock::ssh::Login;
use drydock_core::error::Result;
use drydock_core::process::{
    Runner, Secret, apply_cmd, build_cmd, fetch_cmd, plan_cmd, probe_cmd, purge_cmd, stage_cmd,
    stop_tunnel_cmd, toolchain_read_cmd,
};
use drydock_core::request::{Outcome, Request};
use drydock_core::types::{AppName, Package, Profile, ReleaseVersion, ServerRelease, Sha256};
use support::{Scratch, mac_with};

const NO_RESPONSE: &str = "No response from orchard. Check it is online, then run again";

// A server as far as the program can tell, by the last word of the remote text: the probe
// answers the staged name once a build succeeded after the stage; the stage keeps its name and
// its tar; the build and the program answer unless a file `fail-<kind>` holds an exit status
// (its `err-<kind>` is then the standard error, and `prints` makes the program print the outcome
// first); a file `echo` makes a call print its standard input on standard output, a file
// `hang-<kind>` makes the call outlast any wait. A call's standard input is kept
// as `stdin.<kind>`, its arguments in `argv`, its remote text in `texts`, and what the server
// held when the program ran in `ran`. The read of the toolchain prints `toolchain-read`.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
for a; do last=$a; done
printf '%s\n' "$@" >>"$d/argv"
printf '%s\n' "$last" >>"$d/texts"
case $last in
  *"cat /var/lib/drydock/stage/COMMIT"*) kind=probe ;;
  *"tar -x"*) kind=stage ;;
  *"store add --name drydock-server"*) kind=fetch ;;
  *"build --cores"*) kind=build ;;
  *"drydock-server plan"*|*"drydock-server apply"*) kind=program ;;
  *"drydock-server stop-tunnel"*) kind=stop ;;
  *"drydock-server purge"*) kind=purge ;;
  *"toolchain.json"*) kind=toolchain ;;
  *) kind=other ;;
esac
cat >"$d/stdin.$kind"
[ -e "$d/echo" ] && cat "$d/stdin.$kind"
[ -e "$d/hang-$kind" ] && exec sleep 30
if [ -e "$d/fail-$kind" ]; then
  [ "$kind" = program ] && [ -e "$d/prints" ] && cat "$d/outcome"
  cat "$d/err-$kind" >&2 2>/dev/null
  exit "$(cat "$d/fail-$kind")"
fi
case $kind in
  probe) if [ -e "$d/built" ]; then cat "$d/staged"; else exit 1; fi ;;
  stage) rm -f "$d/built"; echo "${last##* }" >"$d/staged"; cp "$d/stdin.stage" "$d/stage.tar" ;;
  build|fetch) touch "$d/built" ;;
  program) printf '%s %s\n' "$(cat "$d/staged")" "$([ -e "$d/built" ] && echo built || echo unbuilt)" >>"$d/ran"; cat "$d/outcome" ;;
  stop) echo "tunnel stopped" ;;
  purge) echo "purged" ;;
  toolchain) cat "$d/toolchain-read" ;;
esac
"#;

const OUTCOME: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created","uid":20001}],"notes":["n"],"failed":null}"#;

const REQUEST: &str = r#"{"version":1,"apps":{"tally":{"login_key":"ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee app-tally","port":18080,"private":"tally","environment":null,"environment_token":null}},"tunnel_token":null,"storage":null}"#;

const HOST: &str = "orchard.example.test";

// A name no tree of this program has, for a server that holds the build of another tree.
const ANOTHER_NAME: &str = "ffffffffffffffffffffffffffffffffffffffff";

// What a person is told when another run on the server holds the lock.
const BUSY: &str =
    "another run on the server is still working: run the same command again when it ends";

fn request() -> Request {
    Request::parse(REQUEST).unwrap()
}

struct World {
    scratch: Scratch,
    runner: Runner,
    key: Secret,
}

impl World {
    // A server that holds nothing and an outcome for the program to print.
    fn new() -> World {
        let scratch = Scratch::new();
        let key = scratch.path("key");
        let made = Command::new("ssh-keygen")
            .args(["-q", "-t", "ed25519", "-N", "", "-f"])
            .arg(&key)
            .status()
            .unwrap();
        assert!(made.success());
        let key = Secret::text(fs::read_to_string(key).unwrap()).unwrap();
        let ssh = scratch.script("ssh", SSH);
        fs::write(scratch.path("outcome"), OUTCOME).unwrap();
        World {
            scratch,
            runner: mac_with(vec![("DRYDOCK_SSH", ssh)]),
            key,
        }
    }

    // One call over a login of its own, as each action makes; the remote texts it sent.
    fn call<T>(&self, act: impl FnOnce(&Remote) -> Result<T>) -> (Result<T>, Vec<String>) {
        self.call_with(|login| Remote::new(login), act)
    }

    // The same call by a `Remote` that carries the given release.
    fn call_release<T>(
        &self,
        release: Option<ServerRelease>,
        act: impl FnOnce(&Remote) -> Result<T>,
    ) -> (Result<T>, Vec<String>) {
        self.call_with(|login| Remote::with_release(login, release), act)
    }

    fn call_with<T>(
        &self,
        make: impl for<'l> FnOnce(&'l Login<'l>) -> Remote<'l>,
        act: impl FnOnce(&Remote) -> Result<T>,
    ) -> (Result<T>, Vec<String>) {
        let before = self.texts().len();
        let login =
            Login::start(&self.runner, &self.key, HOST, None, Duration::from_secs(5)).unwrap();
        let result = act(&make(&login));
        (result, self.texts()[before..].to_vec())
    }

    fn texts(&self) -> Vec<String> {
        self.scratch
            .read("texts")
            .lines()
            .map(str::to_owned)
            .collect()
    }

    fn path(&self, file: &str) -> PathBuf {
        self.scratch.path(file)
    }

    // The name the stand-in server was last staged with.
    fn staged_name(&self) -> String {
        self.scratch.read("staged").trim().to_owned()
    }

    // Makes the stand-in's call `kind` exit with `status` after it said `said`.
    fn fail(&self, kind: &str, status: i32, said: &str) {
        fs::write(self.path(&format!("fail-{kind}")), status.to_string()).unwrap();
        fs::write(self.path(&format!("err-{kind}")), said).unwrap();
    }

    // The server has the build of a tree this program does not carry.
    fn holds_another_build(&self) {
        fs::write(self.path("staged"), format!("{ANOTHER_NAME}\n")).unwrap();
        fs::write(self.path("built"), "").unwrap();
    }

    fn loses_its_build(&self) {
        fs::remove_file(self.path("built")).unwrap();
    }
}

#[test]
fn the_first_call_stages_the_tree_builds_it_and_then_runs_the_program() {
    let world = World::new();

    let (result, texts) = world.call(|remote| remote.apply(&request()));

    assert_eq!(
        texts,
        [
            probe_cmd().as_str(),
            stage_cmd(&name()).as_str(),
            build_cmd().as_str(),
            apply_cmd().as_str()
        ]
    );
    assert_eq!(world.staged_name(), name().as_str());
    assert_eq!(fs::read(world.path("stage.tar")).unwrap(), tar().unwrap());
    assert_eq!(
        Request::parse(&world.scratch.read("stdin.program")).unwrap(),
        request()
    );
    assert_eq!(result.unwrap(), Outcome::parse(OUTCOME).unwrap());
}

fn release() -> ServerRelease {
    ServerRelease {
        version: ReleaseVersion::try_from("1.2.3".to_owned()).unwrap(),
        sha256_x86_64: Sha256::try_from("a".repeat(64)).unwrap(),
        sha256_aarch64: Sha256::try_from("b".repeat(64)).unwrap(),
    }
}

#[test]
fn a_release_build_fetches_the_program_instead_of_building_it() {
    let world = World::new();

    let (result, texts) = world.call_release(Some(release()), |remote| remote.apply(&request()));

    result.unwrap();
    assert_eq!(
        texts,
        [
            probe_cmd().as_str(),
            stage_cmd(&name()).as_str(),
            fetch_cmd(&release()).as_str(),
            apply_cmd().as_str()
        ]
    );
}

#[test]
fn a_release_build_whose_server_holds_this_build_sends_neither_stage_nor_fetch() {
    let world = World::new();
    world
        .call_release(Some(release()), |remote| remote.apply(&request()))
        .0
        .unwrap();

    let (result, texts) = world.call_release(Some(release()), |remote| remote.apply(&request()));

    result.unwrap();
    assert_eq!(texts, [probe_cmd().as_str(), apply_cmd().as_str()]);
}

#[test]
fn a_build_without_a_release_builds_on_the_server_as_before() {
    let world = World::new();

    let (result, texts) = world.call_release(None, |remote| remote.apply(&request()));

    result.unwrap();
    assert_eq!(texts[2], build_cmd().as_str());
}

#[test]
fn a_failed_fetch_is_a_failed_install_that_runs_no_program() {
    let url = "the release has no server program at https://example.test/v1.2.3/drydock-server-x86_64-linux";
    for (status, message) in [
        (
            1,
            format!("the server program could not be installed (status 1): {url}"),
        ),
        (255, format!("{UNREACHABLE} (status 255): {url}")),
        (99, BUSY.to_owned()),
    ] {
        let world = World::new();
        world.fail("fetch", status, url);

        let (result, texts) =
            world.call_release(Some(release()), |remote| remote.apply(&request()));

        assert_eq!(result.unwrap_err().message, message, "{status}");
        assert_eq!(
            texts,
            [
                probe_cmd().as_str(),
                stage_cmd(&name()).as_str(),
                fetch_cmd(&release()).as_str()
            ],
            "{status}"
        );
    }
}

fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}
// What the release build gives (`.github/workflows/release.yml` sets the two variables when it
// builds, and again when it runs this test); a build from a clone gives none.
#[test]
fn a_program_carries_the_release_its_build_was_given_and_asks_the_server_for_its_assets() {
    let given = |var| std::env::var(var).ok();
    let (Some(x86_64), Some(aarch64)) = (
        given(release_input::X86_64_VAR),
        given(release_input::AARCH64_VAR),
    ) else {
        assert_eq!(server_tree::release(), None);
        return;
    };
    let release = server_tree::release().unwrap();
    assert_eq!(release.sha256_x86_64.as_str(), x86_64);
    assert_eq!(release.sha256_aarch64.as_str(), aarch64);

    let world = World::new();
    let (result, texts) =
        world.call_release(server_tree::release(), |remote| remote.apply(&request()));

    result.unwrap();
    let fetch = &texts[2];
    for cpu in ["x86_64", "aarch64"] {
        let asset = Command::new(root().join("dev/build-server.sh"))
            .args(["--asset", cpu])
            .output()
            .unwrap();
        let asset = String::from_utf8(asset.stdout)
            .unwrap()
            .replace(cpu, "$cpu");
        assert!(fetch.contains(asset.trim()), "{asset}: {fetch}");
    }
    assert_eq!(fetch, fetch_cmd(&release).as_str());
    assert!(fetch.contains(&format!("{x86_64} {aarch64}")), "{fetch}");
}

#[test]
fn stopping_the_tunnel_stages_and_builds_a_server_that_lacks_the_tree_first_and_returns_the_servers_line()
 {
    let world = World::new();

    let (result, texts) = world.call(|remote| remote.stop_tunnel());

    assert_eq!(
        texts,
        [
            probe_cmd().as_str(),
            stage_cmd(&name()).as_str(),
            build_cmd().as_str(),
            stop_tunnel_cmd().as_str()
        ]
    );
    assert_eq!(result.unwrap(), "tunnel stopped");
}

#[test]
fn stopping_the_tunnel_with_the_build_the_server_holds_sends_only_the_stop() {
    let world = World::new();
    world.holds_another_build();

    let (result, texts) = world.call(|remote| remote.stop_tunnel_held(Duration::from_secs(5)));

    assert_eq!(texts, [stop_tunnel_cmd().as_str()]);
    assert_eq!(result.unwrap(), "tunnel stopped");
}

#[test]
fn a_server_that_does_not_answer_the_stop_in_time_is_given_up() {
    let world = World::new();
    fs::write(world.path("hang-stop"), "").unwrap();

    // Long enough for a loaded machine to start the stand-in's shell before the call is given up.
    let (result, texts) = world.call(|remote| remote.stop_tunnel_held(Duration::from_secs(2)));

    assert!(result.is_err());
    assert_eq!(texts, [stop_tunnel_cmd().as_str()]);
}

#[test]
fn purging_an_app_runs_only_the_purge_and_returns_the_servers_line() {
    let world = World::new();
    let app = AppName::try_from("tally".to_owned()).unwrap();

    let (result, texts) = world.call(|remote| remote.purge(&app, None));

    assert_eq!(texts, [purge_cmd(&app, None).as_str()]);
    assert_eq!(result.unwrap(), "purged");
}

#[test]
fn a_toolchain_read_gives_the_servers_lists_beside_its_last_switch_in_one_call() {
    let lists = |profiles: &[Profile], packages: &[&str]| ServerLists {
        profiles: profiles.to_vec(),
        packages: (packages.iter())
            .map(|p| Package::try_from(p.to_string()).unwrap())
            .collect(),
    };
    // How the server prints a file it read: where from, its length in bytes, its bytes.
    let part = |source: &str, text: &str| format!("{source} {}\n{text}", text.len());
    let switch = "1797000000\n{}\n";
    let switched = Some(Switched {
        at: 1797000000,
        lock: Some(b"{}\n".to_vec()),
    });
    let file = r#"{
  "profiles": ["base", "desk", "desk"],
  "packages": ["sqlite", "sqlite"]
}
"#;
    let values = r#"{"version":1,"user":"admin","home":"/home/admin","profiles":["base","private","development"],"packages":["jq","jq"],"private":null}"#;
    // (case, what the server prints, what the read gives: `None` when it fails)
    let rows = [
        (
            "the server's file, with base and repeats in it",
            part("file", file) + switch,
            Some(ServerToolchain {
                switched: switched.clone(),
                lists: HeldLists::Recorded(lists(&[Profile::Desk], &["sqlite"])),
            }),
        ),
        (
            "no file: the installed tree",
            part("tree", values) + switch,
            Some(ServerToolchain {
                switched: switched.clone(),
                lists: HeldLists::Installed(lists(&[Profile::Development], &["jq"])),
            }),
        ),
        (
            "neither, and no switch",
            "none 0\n".to_owned(),
            Some(ServerToolchain {
                switched: None,
                lists: HeldLists::Absent,
            }),
        ),
        (
            "a file with a field it does not know",
            part("file", "{\"pakages\": []}") + switch,
            Some(ServerToolchain {
                switched: switched.clone(),
                lists: HeldLists::Invalid(
                    "orchard:~/.config/drydock/toolchain.json: unknown field `pakages`, expected `profiles` or `packages` at line 1 column 10".to_owned(),
                ),
            }),
        ),
        (
            "a file whose error repeats a terminal control",
            part("file", "{\"\\u001b[2J\": []}") + switch,
            Some(ServerToolchain {
                switched: switched.clone(),
                lists: HeldLists::Invalid(
                    "orchard:~/.config/drydock/toolchain.json: unknown field `?[2J`, expected `profiles` or `packages` at line 1 column 12".to_owned(),
                ),
            }),
        ),
        (
            "no file and tree values that are not valid",
            part("tree", "{}") + switch,
            Some(ServerToolchain {
                switched: switched.clone(),
                lists: HeldLists::Invalid(
                    "orchard:~/.local/state/drydock/toolchain/machine/values.json: missing field `profiles` at line 1 column 2".to_owned(),
                ),
            }),
        ),
        (
            "a file that cannot be read",
            "unreadable 0\n".to_owned() + switch,
            Some(ServerToolchain {
                switched,
                lists: HeldLists::Invalid(
                    "orchard:~/.config/drydock/toolchain.json: cannot be read".to_owned(),
                ),
            }),
        ),
        ("a file cut short", "file 99\n{}".to_owned(), None),
    ];
    for (case, printed, wanted) in rows {
        let world = World::new();
        fs::write(world.path("toolchain-read"), printed).unwrap();

        let (result, texts) = world.call(|remote| remote.read_toolchain());

        assert_eq!(texts, [toolchain_read_cmd().as_str()], "{case}");
        assert_eq!(result.ok(), wanted, "{case}");
    }
}

#[test]
fn a_plan_on_a_server_that_holds_this_tree_runs_only_the_plan_program() {
    let world = World::new();
    world.call(|remote| remote.apply(&request())).0.unwrap();

    let (result, texts) = world.call(|remote| remote.plan(&request()));

    assert_eq!(texts, [probe_cmd().as_str(), plan_cmd().as_str()]);
    assert_eq!(
        result.unwrap(),
        Planned::Steps(Outcome::parse(OUTCOME).unwrap())
    );
}

#[test]
fn a_plan_on_a_server_that_does_not_hold_this_tree_sends_only_the_probe_and_is_not_installed() {
    type Before = fn(&World);
    // What the server held before: nothing, the build of another tree, a build it lost.
    let rows: [(&str, Before); 3] = [
        ("nothing", |_| {}),
        ("another tree", World::holds_another_build),
        ("a lost build", |world| {
            world.call(|remote| remote.apply(&request())).0.unwrap();
            world.loses_its_build();
        }),
    ];
    for (held, before) in rows {
        let world = World::new();
        before(&world);

        let (result, texts) = world.call(|remote| remote.plan(&request()));

        assert_eq!(texts, [probe_cmd().as_str()], "{held}");
        assert_eq!(result.unwrap(), Planned::NotInstalled, "{held}");
    }
}

#[test]
fn a_plan_whose_probe_cannot_reach_the_server_is_unreachable_and_sends_nothing_more() {
    let world = World::new();
    world.fail("probe", 255, "ssh: connect to host failed\n");

    let (result, texts) = world.call(|remote| remote.plan(&request()));

    assert_eq!(result.unwrap_err().message, NO_RESPONSE);
    assert_eq!(texts, [probe_cmd().as_str()]);
}

#[test]
fn a_call_that_gives_no_document_is_a_failure_that_says_where_and_what_the_server_said() {
    let twelve = (1..=12).map(|n| format!("l{n}\n")).collect::<String>();
    let last_ten = (3..=12)
        .map(|n| format!("l{n}"))
        .collect::<Vec<_>>()
        .join("\n");
    let many = format!("server unreachable (status 1): {last_ten}");
    // (the call that fails, its status, what it said, whether the program printed an outcome
    // first, the message, how many remote texts were sent)
    let rows = [
        (
            "probe",
            255,
            "ssh: connect to host failed\n",
            false,
            NO_RESPONSE,
            1,
        ),
        (
            "probe",
            255,
            "admin@orchard: Permission denied (publickey).\n",
            false,
            "server unreachable (status 255): admin@orchard: Permission denied (publickey).",
            1,
        ),
        (
            "program",
            1,
            "sudo: a password is required\n",
            false,
            "server unreachable (status 1): sudo: a password is required",
            4,
        ),
        ("program", 1, "", true, "server unreachable (status 1)", 4),
        (
            "program",
            255,
            "",
            false,
            "server unreachable (status 255)",
            4,
        ),
        ("program", 1, twelve.as_str(), false, many.as_str(), 4),
        (
            "program",
            1,
            "bad \u{1b}[31mred\n",
            false,
            "server unreachable (status 1): bad ?[31mred",
            4,
        ),
        (
            "stage",
            1,
            "tar: error\n",
            false,
            "the server code could not be staged (status 1): tar: error",
            2,
        ),
        (
            "stage",
            255,
            "",
            false,
            "server unreachable (status 255)",
            2,
        ),
        (
            "build",
            1,
            "error: out of memory\n",
            false,
            "the build on the server failed (status 1): error: out of memory",
            3,
        ),
        (
            "build",
            255,
            "",
            false,
            "server unreachable (status 255)",
            3,
        ),
        ("stage", 99, "", false, BUSY, 2),
        ("build", 99, "", false, BUSY, 3),
        ("program", 99, "", false, BUSY, 4),
    ];
    for (kind, status, said, prints, message, sent) in rows {
        let world = World::new();
        world.fail(kind, status, said);
        if prints {
            fs::write(world.path("prints"), "").unwrap();
        }

        let (result, texts) = world.call(|remote| remote.apply(&request()));

        assert_eq!(result.unwrap_err().message, message, "{kind} {status}");
        assert_eq!(texts.len(), sent, "{kind} {status}");
    }
}

#[test]
fn a_program_that_exits_0_with_no_outcome_is_refused_as_not_a_result() {
    for printed in ["", r#"{"x":1}"#] {
        let world = World::new();
        fs::write(world.path("outcome"), printed).unwrap();

        let (result, _) = world.call(|remote| remote.apply(&request()));

        assert_eq!(
            result.unwrap_err().message,
            "the server's answer is not a result",
            "{printed:?}"
        );
    }
}

#[test]
fn control_characters_in_the_servers_notes_and_failure_message_never_reach_the_caller() {
    let world = World::new();
    let printed = r#"{"version":1,"steps":[],"notes":["a\u001b[31mred\nnext"],"failed":{"step":"user","message":"bad\u001b]0;x\u0007"}}"#;
    fs::write(world.path("outcome"), printed).unwrap();

    let (result, _) = world.call(|remote| remote.apply(&request()));

    let outcome = result.unwrap();
    assert_eq!(outcome.notes, ["a?[31mred\nnext"]);
    assert_eq!(outcome.failed.unwrap().message, "bad?]0;x?");
}

#[test]
fn a_failed_build_runs_no_program_and_the_next_call_stages_again() {
    let world = World::new();
    world.fail("build", 1, "error: out of memory\n");
    let (failed, texts) = world.call(|remote| remote.apply(&request()));
    assert!(failed.is_err());
    assert_eq!(
        texts,
        [
            probe_cmd().as_str(),
            stage_cmd(&name()).as_str(),
            build_cmd().as_str()
        ]
    );
    fs::remove_file(world.path("fail-build")).unwrap();

    let (result, texts) = world.call(|remote| remote.apply(&request()));

    result.unwrap();
    assert_eq!(
        texts,
        [
            probe_cmd().as_str(),
            stage_cmd(&name()).as_str(),
            build_cmd().as_str(),
            apply_cmd().as_str()
        ]
    );
}

#[test]
fn tokens_reach_the_server_on_standard_input_and_nowhere_else() {
    let world = World::new();
    world.fail("program", 1, "sudo: a password is required\n");
    fs::write(world.path("echo"), "").unwrap();
    let json = REQUEST
        .replace(
            r#""tunnel_token":null"#,
            r#""tunnel_token":"tunnel-secret-1""#,
        )
        .replace(
            r#""environment_token":null"#,
            r#""environment_token":"app-secret-1""#,
        );
    let request = Request::parse(&json).unwrap();

    let (result, _) = world.call(|remote| remote.apply(&request));

    let sent = world.scratch.read("stdin.program");
    let leaks = |text: &str| ["tunnel-secret-1", "app-secret-1"].map(|t| text.contains(t));
    assert_eq!(leaks(&sent), [true, true]);
    assert_eq!(leaks(&world.scratch.read("argv")), [false, false]);
    // The server printed the request on standard output; only what it said on standard error
    // is shown.
    let message = result.unwrap_err().message;
    assert!(message.contains("a password is required"), "{message}");
    assert_eq!(leaks(&message), [false, false]);
}

#[derive(Clone, Copy)]
enum Event {
    Call,
    ServerHoldsAnotherBuild,
    ServerLosesItsBuild,
}

#[test]
fn in_every_order_of_calls_and_server_changes_the_program_runs_on_the_build_of_this_tree() {
    use Event::*;
    // (the events, and for each call whether the server is staged again)
    let rows: [(&[Event], &[bool]); 4] = [
        (&[Call, Call], &[true, false]),
        (&[Call, ServerLosesItsBuild, Call], &[true, true]),
        (&[Call, ServerHoldsAnotherBuild, Call], &[true, true]),
        (
            &[Call, ServerHoldsAnotherBuild, Call, Call],
            &[true, true, false],
        ),
    ];
    for (events, restages) in rows {
        let world = World::new();
        let mut staged = Vec::new();
        for event in events {
            match event {
                Call => {
                    let (result, texts) = world.call(|remote| remote.apply(&request()));
                    result.unwrap();
                    staged.push(texts.iter().filter(|t| t.contains("tar -x")).count() == 1);
                }
                ServerHoldsAnotherBuild => world.holds_another_build(),
                ServerLosesItsBuild => world.loses_its_build(),
            }
        }
        assert_eq!(staged, restages);
        // Every run of the program, and there was one per call, found this tree built.
        let ran = world.scratch.read("ran");
        let built = format!("{} built", name());
        assert_eq!(ran.lines().count(), staged.len());
        assert!(ran.lines().all(|line| line == built), "{ran}");
    }
}
