//! The `drydock` program as a shell runs it, over the engine rig's work folder and stand-ins and a
//! stand-in `op` that keeps a vault and answers the operator item and the SSH Key item from files.

mod common;
mod engine_rig;
mod support;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};

use drydock::model::{App, AppService, ServerFile};
use drydock::store::{StateFile, Write};
use drydock_core::types::{AppName, Hostname, Port, ServerName, ServiceLabel, ServiceName};
use engine_rig::World;
use serde_json::{Value, json};

// `op item get <title>` answers from the file `item.<title>`, and says as `op` does when there is
// none; any other call is the vault stand-in's.
const OP: &str = r#"#!/bin/sh
d=${0%/*}
# A Ctrl-C to drydock's group in the middle of the first write of a server, as the terminal sends it.
[ "$1 $2" = "item create" ] && [ -f "$d/interrupt-write" ] && { kill -s INT -- "-$(cat "$d/drydock-pgid")"; sleep 0.5; }
# The same, in the store's listing of the server items while the plan is made; the listing
# ignores the Ctrl-C, so only drydock's cancel ends it.
[ "$1 $2" = "item list" ] && [ -f "$d/interrupt-list" ] && { trap '' INT; kill -s INT -- "-$(cat "$d/drydock-pgid")"; sleep 3 >/dev/null 2>&1; }
if [ "$1 $2" = "item get" ] && [ "$3" != - ]; then
    [ -f "$d/item.$3" ] || { echo "[ERROR] \"$3\" isn't an item in the \"drydock\" vault." >&2; exit 1; }
    exec cat "$d/item.$3"
fi
exec "$d/vault-op" "$@"
"#;

const OPERATOR: &str = r#"{"id":"x","vault":{"id":"vault-a","name":"drydock"},"fields":[{"label":"vultr api key","value":"vultr-value"},{"label":"tailscale client id","value":"client-id-value"},{"label":"tailscale client secret","value":"client-secret-value"}]}"#;

const ADMIN_KEY: &str = r#"{"id":"s","fields":[{"label":"private key","value":"private-login-key"},{"label":"public key","value":"ssh-ed25519 AAAAC3public"}]}"#;

// OpenTofu as the rig has it, except that its apply first sends the Ctrl-Cs the file `interrupts`
// counts to the drydock it runs under.
const INTERRUPTING_TOFU: &str = r#"#!/bin/sh
d=${0%/*}
[ "$1" = apply ] && for _ in $(seq "$(cat "$d/interrupts")"); do kill -s INT -- "-$(cat "$d/drydock-pgid")"; sleep 0.5; done
exec "$d/tofu-real" "$@"
"#;

// OpenTofu as the rig has it, except that its plan first sends one Ctrl-C to the drydock it runs
// under, as a terminal does to the whole group, and then keeps running: it ignores the Ctrl-C, so
// only drydock's own cancel can end it.
const INTERRUPTING_PLAN: &str = r#"#!/bin/sh
d=${0%/*}
[ "$1" = plan ] && { trap '' INT; kill -s INT -- "-$(cat "$d/drydock-pgid")"; sleep 5 >/dev/null 2>&1; }
exec "$d/tofu-real" "$@"
"#;

// The variable that names each program, and its stand-in in the rig.
const PROGRAMS: [(&str, &str); 8] = [
    ("DRYDOCK_OP", "op"),
    ("DRYDOCK_TOFU", "tofu"),
    ("DRYDOCK_SSH", "ssh"),
    ("DRYDOCK_SSH_AGENT", "ssh-agent"),
    ("DRYDOCK_SSH_ADD", "ssh-add"),
    ("DRYDOCK_CURL", "curl"),
    ("DRYDOCK_NIX", "nix"),
    ("DRYDOCK_ID", "id"),
];

const FIRST_CTRL_C: &str =
    "drydock: Ctrl-C: stopping after this step; drydock never cuts a step halfway\n";
const SECOND_CTRL_C: &str =
    "drydock: Ctrl-C again: still waiting for this step to finish; nothing is cut\n";

type Lines = (String, String, Option<i32>);

struct Rig {
    world: World,
    dir: PathBuf,
}

impl Rig {
    fn new() -> Rig {
        let world = World::over_vault();
        let dir = world.work.parent().unwrap().to_owned();
        let rig = Rig { world, dir };
        rig.script("vault-op", &rig.world.recorded("op"));
        rig.script("op", OP);
        fs::write(rig.dir.join("item.operator"), OPERATOR).unwrap();
        fs::write(rig.dir.join("item.admin key"), ADMIN_KEY).unwrap();
        rig
    }

    fn script(&self, name: &str, body: &str) {
        let path = self.dir.join(name);
        fs::write(&path, body).unwrap();
        fs::set_permissions(&path, fs::Permissions::from_mode(0o755)).unwrap();
    }

    fn ready_to_destroy(self) -> Rig {
        Rig {
            world: self.world.ready_to_destroy(),
            dir: self.dir,
        }
    }

    // The apply sends `times` Ctrl-Cs.
    fn interrupt_in_apply(&self, times: &str) {
        self.script("tofu-real", &self.world.recorded("tofu"));
        self.script("tofu", INTERRUPTING_TOFU);
        self.world.set("interrupts", times);
    }

    // The plan sends a Ctrl-C.
    fn interrupt_in_plan(&self) {
        self.script("tofu-real", &self.world.recorded("tofu"));
        self.script("tofu", INTERRUPTING_PLAN);
    }

    // `drydock <line>` with no terminal, in a process group of its own as a terminal's Ctrl-C
    // reaches it.
    fn spawn(&self, line: &str) -> Child {
        let mut command = Command::new(env!("CARGO_BIN_EXE_drydock"));
        command
            .args(line.split_whitespace())
            .env_remove("DRYDOCK_VAULT")
            .env_remove("XDG_CONFIG_HOME")
            .env("HOME", &self.dir)
            .env("XDG_STATE_HOME", self.dir.join("state"));
        for (var, file) in PROGRAMS {
            command.env(var, self.dir.join(file));
        }
        let child = command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .process_group(0)
            .spawn()
            .unwrap();
        fs::write(self.dir.join("drydock-pgid"), child.id().to_string()).unwrap();
        child
    }

    fn drydock(&self, line: &str) -> Lines {
        let out = self.spawn(line).wait_with_output().unwrap();
        (
            String::from_utf8_lossy(&out.stdout).into_owned(),
            String::from_utf8_lossy(&out.stderr).into_owned(),
            out.status.code(),
        )
    }

    // The server folders a run leaves in the state folder.
    fn server_folders(&self) -> usize {
        fs::read_dir(self.dir.join("state/drydock/servers"))
            .unwrap()
            .count()
    }
}

#[test]
fn a_mistake_in_the_command_line_exits_2_before_1password_is_asked_anything() {
    // What standard error starts with.
    let rows = [
        ("frobnicate", "drydock: unknown command \"frobnicate\"\n"),
        ("cloudflare", "drydock: unknown command \"cloudflare\"\n"),
        ("server new", "drydock: usage: drydock server new <name>"),
        ("app", "drydock: usage: drydock app add <server> <app>"),
        (
            "toolchain",
            "drydock: usage: drydock toolchain (<server> | --local)",
        ),
        (
            "server new orchard --nope",
            "drydock: unknown option --nope\n",
        ),
    ];
    let rig = Rig::new();

    for (line, said) in rows {
        let (out, err, code) = rig.drydock(line);

        assert_eq!((out.as_str(), code), ("", Some(2)), "{line}");
        assert!(err.starts_with(said), "{line}: {err}");
    }
}

#[test]
fn help_is_printed_wherever_it_is_asked_for_and_nothing_is_started() {
    // What standard output starts with.
    let list = "drydock: your own cloud, private by default\n\nUsage:\n";
    let destroy = "drydock server destroy: Remove a server\n\nUsage:\n";
    let rows = [
        ("help", list),
        ("--help", list),
        ("-h", list),
        ("help server", "Commands of drydock server:\n"),
        ("server -h", "Commands of drydock server:\n"),
        ("help server destroy", destroy),
        ("server destroy test1 --yes --help", destroy),
        ("--help server destroy test1 --yes", destroy),
        ("server --help destroy test1 --yes", destroy),
        ("server destroy test1 --yes -- --help", destroy),
        (
            "server new test1 --yes --region --help",
            "drydock server new: ",
        ),
        ("toolchain --local --yes -h", "drydock toolchain: "),
        ("storage list --help", "drydock storage list: "),
        ("update --help", "drydock update: "),
        ("upgrade --help", "drydock update: "),
        ("--version --help", "drydock --version: "),
        ("help help", "drydock help: "),
    ];
    let rig = Rig::new();
    // No first start, and any program that is started leaves a file behind.
    fs::remove_file(rig.dir.join("item.operator")).unwrap();
    for name in PROGRAMS.map(|(_, file)| file) {
        rig.script(name, "#!/bin/sh\ntouch \"${0%/*}/started\"\nexit 1\n");
    }

    for (line, said) in rows {
        let (out, err, code) = rig.drydock(line);

        assert_eq!((err.as_str(), code), ("", Some(0)), "{line}");
        assert!(out.starts_with(said), "{line}: {out}");
        assert!(!rig.dir.join("started").exists(), "{line}");
    }
    assert!(!rig.dir.join("state").exists());
}

#[test]
fn the_version_flag_prints_the_crate_version_and_asks_1password_nothing() {
    let rig = Rig::new();
    let before = rig.world.op_calls();

    let (out, err, code) = rig.drydock("--version");

    let said = format!("drydock {}\n", env!("CARGO_PKG_VERSION"));
    assert_eq!((out, err.as_str(), code), (said, "", Some(0)));
    assert_eq!(rig.world.op_calls(), before);
}

// Three servers: one with two apps, the first with a service, one with none, and one whose making
// was cut off.
fn rig_with_servers() -> Rig {
    let rig = Rig::new();
    let port = |port: u32| Port::try_from(port).unwrap();
    let mut web = App {
        port: port(10000),
        private: Some(ServiceName::try_from("web".to_owned()).unwrap()),
        public: Some(Hostname::try_from("web.example.com".to_owned()).unwrap()),
        services: Default::default(),
        secrets: Default::default(),
        environment: None,
        login_key: None,
    };
    let blog = App {
        port: port(10001),
        private: None,
        public: Some(Hostname::try_from("blog.example.com".to_owned()).unwrap()),
        ..web.clone()
    };
    web.services.insert(
        ServiceLabel::try_from("admin".to_owned()).unwrap(),
        AppService {
            port: port(10002),
            private: Some(ServiceName::try_from("web-admin".to_owned()).unwrap()),
            public: None,
        },
    );
    let app = |name: &str| AppName::try_from(name.to_owned()).unwrap();
    let apps = BTreeMap::from([(app("web"), web), (app("blog"), blog)]);
    for (name, making, apps) in [
        ("test1", false, apps),
        ("test2", false, BTreeMap::new()),
        ("test3", true, BTreeMap::new()),
    ] {
        let state = engine_rig::state_text(1, name, "");
        (rig.world.store())
            .write(Write {
                server: ServerName::try_from(name.to_owned()).unwrap(),
                record: ServerFile {
                    making,
                    apps,
                    ..support::server()
                },
                state: Some(StateFile::parse(state.into_bytes()).unwrap()),
            })
            .unwrap();
    }
    rig
}

#[test]
fn the_list_has_a_row_for_each_server_app_and_service() {
    let rig = rig_with_servers();
    let net = support::settings().tailnet;
    let (web, admin) = (format!("web.{net}"), format!("web-admin.{net}"));
    let rows = [
        ["SERVER", "APP", "PORT", "PRIVATE", "PUBLIC"],
        ["test1", "blog", "10001", "-", "blog.example.com"],
        ["test1", "web", "10000", &web, "web.example.com"],
        ["test1", "web-admin", "10002", &admin, "-"],
        ["test2", "-", "-", "-", "-"],
        ["test3 (not finished)", "-", "-", "-", "-"],
    ];

    let (out, err, code) = rig.drydock("list");

    assert_eq!((err.as_str(), code), ("", Some(0)));
    let private = admin.len();
    let said: String = (rows.iter())
        .map(|[a, b, c, d, e]| format!("{a:<20}  {b:<9}  {c:<5}  {d:<private$}  {e}\n"))
        .collect();
    assert_eq!(out, said);
}

#[test]
fn the_list_as_json_has_the_fields_that_the_manual_lists() {
    let rig = rig_with_servers();

    let (out, err, code) = rig.drydock("list --json");

    assert_eq!((err.as_str(), code), ("", Some(0)));
    let list: Value = serde_json::from_str(&out).unwrap();
    let mut fields = BTreeSet::new();
    fields_of(&list, "", &mut fields);
    let page = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs/reference/list.md");
    let page = fs::read_to_string(page).unwrap();
    let listed: BTreeSet<String> = (page.lines())
        .filter_map(|line| line.strip_prefix("| `")?.split_once('`'))
        .map(|(field, _)| field.to_owned())
        .collect();
    assert_eq!(fields, listed);
    // What there is none of, and which server is not finished.
    let servers = &list["servers"];
    let finished = [0, 1, 2].map(|at| servers[at]["finished"].as_bool());
    assert_eq!(finished, [Some(true), Some(true), Some(false)]);
    assert_eq!(servers[1]["apps"], json!([]));
    let (blog, web) = (&servers[0]["apps"][0], &servers[0]["apps"][1]);
    assert_eq!(
        (&blog["private"], &blog["services"]),
        (&Value::Null, &json!([]))
    );
    assert_eq!(web["services"][0]["name"], "web-admin");
}

// The path of every field in `value`, with `[]` for the elements of an array.
fn fields_of(value: &Value, at: &str, into: &mut BTreeSet<String>) {
    match value {
        Value::Object(fields) => {
            for (name, value) in fields {
                let at = format!("{at}{name}");
                fields_of(value, &at, into);
                into.insert(at);
            }
        }
        Value::Array(all) => (all.iter()).for_each(|one| fields_of(one, &format!("{at}[]."), into)),
        _ => {}
    }
}

#[test]
fn a_list_of_nothing_says_so_in_both_forms() {
    let rig = Rig::new();

    assert_eq!(rig.drydock("list").0, "no servers\n");
    let json: Value = serde_json::from_str(&rig.drydock("list --json").0).unwrap();
    assert_eq!(json, json!({"servers": []}));
}

#[test]
fn the_list_reads_the_vault_in_two_calls_and_starts_nothing_else() {
    let rig = rig_with_servers();
    fs::remove_file(rig.dir.join("item.operator")).unwrap();
    for name in PROGRAMS
        .map(|(_, file)| file)
        .iter()
        .filter(|file| **file != "op")
    {
        rig.script(name, "#!/bin/sh\ntouch \"${0%/*}/started\"\nexit 1\n");
    }
    let before = rig.world.op_calls();

    let (_, err, code) = rig.drydock("list");

    assert_eq!((err.as_str(), code), ("", Some(0)));
    assert_eq!(rig.world.op_calls() - before, 2);
    assert!(!rig.dir.join("started").exists());
}

#[test]
fn the_screen_without_a_terminal_says_so_and_asks_1password_nothing() {
    let rig = Rig::new();
    let before = rig.world.op_calls();

    let (out, err, code) = rig.drydock("");

    let said = "drydock: the screen needs a terminal\n";
    assert_eq!((out.as_str(), err.as_str(), code), ("", said, Some(1)));
    assert_eq!(rig.world.op_calls(), before);
}

#[test]
fn a_dry_run_prints_the_plan_and_reads_the_vault_in_two_calls_and_the_operator_item_in_two() {
    let rig = Rig::new();
    let before = rig.world.op_calls();

    let (out, err, code) = rig.drydock("server new orchard --dry-run");

    assert_eq!(code, Some(0), "{err}");
    assert!(
        out.ends_with(
            "6. 1Password record server: orchard\nUndo: drydock server destroy orchard\n"
        ),
        "{out}"
    );
    assert_eq!(rig.world.op_calls() - before, 2, "the store's calls");
    assert_eq!(err, "");
}

#[test]
fn a_confirmed_new_records_the_server_and_leaves_no_state_in_the_state_folder() {
    let rig = Rig::new();

    let (out, err, code) = rig.drydock("server new orchard --yes");

    assert_eq!(code, Some(0), "{err}");
    let ends = "note: to log in, run ssh admin@orchard\nfinished: done\n";
    assert!(out.ends_with(ends), "{out}");
    assert_eq!(err, "");
    assert!(rig.world.row().is_some());
    assert_eq!(rig.server_folders(), 0);
}

#[test]
fn ctrl_c_during_the_write_to_1password_does_not_cut_it_and_the_run_stops_after_its_step() {
    let rig = Rig::new();
    rig.world.set("interrupt-write", "");

    let (out, err, code) = rig.drydock("server new orchard --yes");

    assert!(out.ends_with("finished: stopped\n"), "{out}{err}");
    assert_eq!(code, Some(1), "{err}");
    assert!(rig.world.row().is_some(), "the write was cut: {err}");
}

#[test]
fn a_destroy_deletes_the_servers_item_and_leaves_no_state_in_the_state_folder() {
    let rig = Rig::new();
    rig.drydock("server new orchard --yes");
    let rig = rig.ready_to_destroy();

    let (out, err, code) = rig.drydock("server destroy orchard --yes");

    assert_eq!(code, Some(0), "{err}");
    assert!(out.ends_with("finished: done\n"), "{out}");
    assert_eq!(err, "");
    assert_eq!(rig.world.vault_titles(), ["settings"]);
    assert_eq!(rig.server_folders(), 0);
}

#[test]
fn a_vault_with_no_operator_item_is_refused_and_nothing_is_changed() {
    let rig = Rig::new();
    fs::remove_file(rig.dir.join("item.operator")).unwrap();

    let (out, err, code) = rig.drydock("server new orchard --yes");

    let said = "drydock: there is no operator item in vault drydock: the first start has not been done (run drydock with no arguments to do it)\n";
    assert_eq!((out.as_str(), err.as_str(), code), ("", said, Some(1)));
    assert_eq!(rig.world.vault_titles(), ["settings"]);
}

#[test]
fn a_mac_toolchain_plan_reads_no_operator_item_and_makes_no_op_call() {
    let rig = Rig::new();
    fs::remove_file(rig.dir.join("item.operator")).unwrap();
    let uid = fs::metadata(&rig.dir).unwrap().uid();
    rig.script("nix", "#!/bin/sh\n");
    rig.script("id", &format!("#!/bin/sh\necho {uid}\n"));

    let (out, err, code) = rig.drydock("toolchain --local --dry-run");

    let file = rig.dir.join(".config/drydock/toolchain.json");
    let first = format!(
        "Toolchain of this Mac\n1. this Mac record lists: {}\n",
        file.display()
    );
    assert_eq!((code, err.as_str()), (Some(0), ""));
    assert!(out.starts_with(&first), "{out}");
    assert!(!file.exists());
}

#[test]
fn a_plan_without_opentofu_says_how_to_get_it_and_changes_nothing() {
    let rig = Rig::new();
    fs::remove_file(rig.dir.join("tofu")).unwrap();

    let (out, err, code) = rig.drydock("server new orchard --yes");

    let said = "drydock: OpenTofu is not installed: drydock needs the program \"tofu\" on its PATH (https://opentofu.org/docs/intro/install/); or set DRYDOCK_TOFU to where it is\n";
    assert_eq!((out.as_str(), code), ("", Some(1)));
    assert!(err.ends_with(said), "{err}");
    assert_eq!(rig.world.vault_titles(), ["settings"]);
}

#[test]
fn ctrl_c_during_a_step_ends_the_run_stopped_after_the_record_and_cuts_nothing() {
    // How many Ctrl-Cs, and what was said of them.
    let rows = [
        ("1", FIRST_CTRL_C.to_owned()),
        ("2", format!("{FIRST_CTRL_C}{SECOND_CTRL_C}")),
    ];
    for (times, said) in rows {
        let rig = Rig::new();
        rig.interrupt_in_apply(times);

        let (out, err, code) = rig.drydock("server new orchard --yes");

        assert!(out.ends_with("finished: stopped\n"), "{times}: {out}");
        assert!(
            !out.contains("2/4"),
            "{times}: no step after the one running"
        );
        let stopped =
            "drydock: the run stopped after a step: run the same command again to finish it\n";
        assert_eq!(err, format!("{said}{stopped}"), "{times}");
        assert_eq!(code, Some(1), "{times}");
        assert_eq!(rig.world.applies(), 1, "{times}");
    }
}

#[test]
fn ctrl_c_while_the_plan_is_made_ends_with_130_and_leaves_no_state_in_the_state_folder() {
    let rig = Rig::new();
    rig.drydock("server new orchard --yes");
    let rig = rig.ready_to_destroy();
    rig.interrupt_in_plan();

    let started = std::time::Instant::now();
    let (out, err, code) = rig.drydock("server destroy orchard --yes");
    // The plan would run for five seconds more: only drydock's cancel ends it sooner.
    assert!(started.elapsed().as_secs() < 4, "{:?}", started.elapsed());

    assert_eq!(out, "");
    assert!(
        err.ends_with("drydock: stopped by Ctrl-C: nothing was changed\n"),
        "{err}"
    );
    assert_eq!(code, Some(130));
    assert_eq!(rig.server_folders(), 0);
    assert_eq!(rig.world.vault_titles(), ["server orchard", "settings"]);
}

#[test]
fn ctrl_c_while_the_plan_is_made_ends_the_run_though_standard_error_cannot_be_written() {
    let rig = Rig::new();
    rig.drydock("server new orchard --yes");
    let rig = rig.ready_to_destroy();
    rig.interrupt_in_plan();

    let started = std::time::Instant::now();
    let mut child = rig.spawn("server destroy orchard --yes");
    drop(child.stderr.take());
    let status = child.wait().unwrap();

    // The plan would run for five seconds more: only drydock's cancel ends it sooner.
    assert!(started.elapsed().as_secs() < 4, "{:?}", started.elapsed());
    assert_eq!(status.code(), Some(130));
}

#[test]
fn ctrl_c_while_the_store_is_read_for_the_plan_ends_the_listing_and_goes_no_further() {
    let rig = Rig::new();
    rig.world.set("interrupt-list", "");
    let before = rig.world.op_calls();

    let started = std::time::Instant::now();
    let (_, err, code) = rig.drydock("server new orchard --yes");
    // The listing would run for three seconds more: only the cancel ends it sooner.
    assert!(started.elapsed().as_secs() < 2, "{:?}", started.elapsed());

    assert_eq!(code, Some(130), "{err}");
    assert_eq!(
        rig.world.op_calls() - before,
        0,
        "the listing never got to the vault"
    );
}
