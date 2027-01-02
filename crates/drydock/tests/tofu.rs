//! The OpenTofu driver, against a stand-in `tofu` that writes down what it was given and
//! answers what the test scripted. No real `tofu` is started.

mod common;

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use common::{FakeOp, Standins};
use drydock::tofu::address::{Action, Resource};
use drydock::tofu::machine::{Machine, inputs};
use drydock::tofu::{Mode, Summary, Tofu};
use drydock_core::process::Runner;
use drydock_core::types::ServerName;
use serde_json::json;

// Call number n writes its arguments (one per line) to `argv.n`, its environment to `env.n` and
// its folder to `cwd.n`, then answers with `out.n`, `err.n` and `status.n`; a call beyond the
// last reply gets `*.last`.
const TOFU: &str = r#"#!/bin/sh
d=${0%/*}
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo $n >"$d/count"
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv.$n"
for a in "$@"; do case $a in -out=*) echo plan >"${a#-out=}" ;; esac; done
env >"$d/env.$n"
pwd >"$d/cwd.$n"
umask >"$d/umask.$n"
[ -f "$d/out.$n" ] || n=last
cat "$d/out.$n"
cat "$d/err.$n" >&2
exit $(cat "$d/status.$n")
"#;

const PUBLIC_KEY: &str = "ssh-ed25519 AAAAC3public";

const CREDENTIALS: [(&str, &str); 3] = [
    ("vultr api key", "vultr-value"),
    ("tailscale client id", "client-id-value"),
    ("tailscale client secret", "client-secret-value"),
];

// The operator item as 1Password gives it, without the field labelled `skip`, and the SSH Key
// item that holds the admin key, whose public half is `public`.
fn operator_item(skip: &str, public: &str) -> drydock::op::Item {
    let fields: Vec<_> = CREDENTIALS
        .iter()
        .filter(|(label, _)| *label != skip)
        .map(|(label, value)| json!({"label": label, "value": value}))
        .collect();
    let operator = json!({"id": "x", "title": "operator", "fields": fields}).to_string();
    let ssh = json!({"id": "s", "title": "admin key", "fields": [
        {"id": "private_key", "type": "SSHKEY", "label": "private key", "value": "PKCS8",
         "ssh_formats": {"openssh": {"value": "private-login-key"}}},
        {"id": "public_key", "type": "STRING", "label": "public key", "value": public},
    ]})
    .to_string();
    let op = FakeOp::new(&[(&operator, "", 0), (&ssh, "", 0)]);
    op.child().operator_item(|_| {}).unwrap().unwrap()
}

struct World {
    standins: Standins,
    runner: Runner,
    dir: PathBuf,
    state: PathBuf,
    item: drydock::op::Item,
}

fn world() -> World {
    // Before the stand-ins of the world: one test holds one set at a time.
    let item = operator_item("", PUBLIC_KEY);
    let standins = Standins::new();
    let script = standins.script("tofu", TOFU);
    let runner =
        Runner::mac_with(move |name| (name == "DRYDOCK_TOFU").then(|| OsString::from(&script)));
    let dir = standins.dir.join("recipe");
    fs::create_dir_all(&dir).unwrap();
    let state = standins.dir.join("orchard.tfstate");
    World {
        standins,
        runner,
        dir,
        state,
        item,
    }
}

impl World {
    // An earlier run's plan, for a test of the apply alone.
    fn keep_a_plan(&self) {
        fs::write(self.state.with_extension("tfplan"), "plan").unwrap();
    }

    fn reply(&self, n: &str, out: &str, err: &str, status: i32) {
        fs::write(self.standins.dir.join(format!("out.{n}")), out).unwrap();
        fs::write(self.standins.dir.join(format!("err.{n}")), err).unwrap();
        fs::write(
            self.standins.dir.join(format!("status.{n}")),
            status.to_string(),
        )
        .unwrap();
    }

    fn tofu(&self) -> Tofu<'_> {
        let name = ServerName::try_from("orchard".to_owned()).unwrap();
        let machine = Machine {
            name: &name,
            region: "sgp",
            size: "vc2-1c-1gb",
            image: "Ubuntu 24.04 LTS x64",
            network: "drydock",
            network_by_region: true,
            tag: "tag:server",
        };
        let inputs = inputs(&machine, &self.item).unwrap();
        Tofu::new(&self.runner, self.dir.clone(), self.state.clone(), inputs)
    }

    fn recorded(&self, file: &str) -> String {
        self.standins.recorded(file).unwrap()
    }

    fn argv(&self, n: u32) -> Vec<String> {
        self.recorded(&format!("argv.{n}"))
            .lines()
            .map(str::to_owned)
            .collect()
    }
}

const SUMMARY_LINE: &str =
    r#"{"type":"change_summary","changes":{"add":2,"change":1,"remove":0,"operation":"plan"}}"#;

fn planned(addr: &str, action: &str) -> String {
    format!(
        r#"{{"type":"planned_change","change":{{"resource":{{"addr":"{addr}"}},"action":"{action}"}}}}"#
    )
}

fn resource(addr: &str, action: Action) -> Resource {
    Resource {
        addr: addr.to_owned(),
        action,
    }
}

#[test]
fn a_plan_is_the_last_change_summary_in_tofus_json_lines_and_none_means_no_change() {
    let rows = [
        (
            "a count among other lines",
            format!("Initializing...\n{{\"type\":\"version\"}}\n{SUMMARY_LINE}\n"),
            Summary {
                add: 2,
                change: 1,
                remove: 0,
                machine_made: false,
                ..Summary::default()
            },
        ),
        (
            "the last of two counts",
            format!(
                "{SUMMARY_LINE}\n{{\"type\":\"change_summary\",\"changes\":{{\"add\":0,\"change\":0,\"remove\":1}}}}\n"
            ),
            Summary {
                add: 0,
                change: 0,
                remove: 1,
                machine_made: false,
                ..Summary::default()
            },
        ),
        (
            "the instance replaced",
            format!(
                "{}\n{SUMMARY_LINE}\n",
                planned("vultr_instance.server", "replace")
            ),
            Summary {
                add: 2,
                change: 1,
                remove: 0,
                machine_made: true,
                resources: vec![resource("vultr_instance.server", Action::Replace)],
                ..Summary::default()
            },
        ),
        (
            "the instance only updated, and another resource created",
            format!(
                "{}\n{}\n{SUMMARY_LINE}\n",
                planned("vultr_instance.server", "update"),
                planned("tailscale_tailnet_key.join", "create")
            ),
            Summary {
                add: 2,
                change: 1,
                remove: 0,
                machine_made: false,
                resources: vec![
                    resource("vultr_instance.server", Action::Update),
                    resource("tailscale_tailnet_key.join", Action::Create),
                ],
                ..Summary::default()
            },
        ),
        (
            "no count at all",
            "{\"type\":\"version\"}\n".to_owned(),
            Summary::default(),
        ),
    ];

    for (case, stdout, expected) in rows {
        let world = world();
        world.reply("last", &stdout, "", 0);

        let summary = world.tofu().plan(Mode::Apply).unwrap();

        assert_eq!(summary, expected, "{case}");
    }
}

#[test]
fn each_command_runs_in_the_recipe_folder_on_the_servers_own_state_file() {
    let rows = [("a plan", "plan"), ("an apply", "apply")];

    for (case, verb) in rows {
        let world = world();
        world.reply("last", SUMMARY_LINE, "", 0);
        let tofu = world.tofu();

        match verb {
            "plan" => tofu.plan(Mode::Apply).map(drop),
            _ => {
                world.keep_a_plan();
                tofu.apply(&mut Vec::new()).map(drop)
            }
        }
        .unwrap();

        let argv = world.argv(1);
        assert_eq!(argv[0], verb, "{case}");
        assert!(
            argv.contains(&format!("-state={}", world.state.display())),
            "{case}"
        );
        assert!(argv.contains(&"-json".to_owned()), "{case}");
        assert_eq!(
            fs::canonicalize(world.recorded("cwd.1").trim()).unwrap(),
            fs::canonicalize(&world.dir).unwrap(),
            "{case}"
        );
    }
}

#[test]
fn an_apply_runs_the_plan_file_the_plan_kept_and_nothing_else() {
    let world = world();
    world.reply("last", SUMMARY_LINE, "", 0);
    let tofu = world.tofu();

    tofu.plan_to_apply(Mode::Apply).unwrap();
    tofu.apply(&mut Vec::new()).unwrap();

    let kept = world.argv(1);
    let kept = kept.iter().find_map(|a| a.strip_prefix("-out=")).unwrap();
    let applied = world.argv(2);
    assert_eq!(applied.last().unwrap(), kept);
    assert!(!applied.iter().any(|a| a.starts_with("-var=")));
}

// An apply never falls back on a plan that was made before, or on one of its own.
#[test]
fn a_plan_that_changes_nothing_or_fails_leaves_none_to_apply() {
    let nothing = r#"{"type":"change_summary","changes":{"add":0,"change":0,"remove":0}}"#;
    for (case, answer, status) in [("nothing to change", nothing, 0), ("it failed", "", 1)] {
        let world = world();
        world.keep_a_plan();
        world.reply("last", answer, "", status);
        let tofu = world.tofu();

        let planned = tofu.plan_to_apply(Mode::Apply);
        let refused = tofu.apply(&mut Vec::new()).unwrap_err();

        assert_eq!(planned.is_ok(), status == 0, "{case}");
        assert!(
            refused.message.starts_with("no plan"),
            "{case}: {}",
            refused.message
        );
        assert_eq!(
            world.recorded("count").trim(),
            "1",
            "{case}: tofu ran again"
        );
    }
}

#[test]
fn a_plan_of_no_target_is_not_the_whole_plan_and_leaves_none_to_apply() {
    let world = world();
    world.keep_a_plan();
    world.reply("last", SUMMARY_LINE, "", 0);
    let tofu = world.tofu();

    assert_eq!(tofu.plan_part(&[], true).unwrap(), Summary::default());

    assert!(tofu.apply(&mut Vec::new()).is_err());
}

#[test]
fn a_plan_to_destroy_asks_tofu_for_a_destroy_plan_and_an_apply_plan_does_not() {
    let world = world();
    world.reply("last", SUMMARY_LINE, "", 0);

    world.tofu().plan(Mode::Destroy).unwrap();
    world.tofu().plan(Mode::Apply).unwrap();
    world.tofu().plan_to_apply(Mode::Destroy).unwrap();

    assert!(world.argv(1).contains(&"-destroy".to_owned()));
    assert!(!world.argv(2).contains(&"-destroy".to_owned()));
    let kept = world.argv(3);
    assert!(kept.contains(&"-destroy".to_owned()));
    assert!(kept.iter().any(|a| a.starts_with("-out=")));
}

#[test]
fn the_machines_variables_are_arguments_and_its_credentials_the_environment_alone() {
    let world = world();
    world.reply("last", SUMMARY_LINE, "", 0);

    world.tofu().plan(Mode::Apply).unwrap();

    let argv = world.argv(1);
    let vars: Vec<&str> = argv
        .iter()
        .filter(|a| a.starts_with("-var="))
        .map(String::as_str)
        .collect();
    assert_eq!(
        vars,
        [
            "-var=server_name=orchard",
            "-var=region=sgp",
            "-var=plan=vc2-1c-1gb",
            "-var=os_name=Ubuntu 24.04 LTS x64",
            "-var=network_description=drydock",
            "-var=network_by_region=true",
            "-var=tailscale_tag=tag:server",
        ]
    );
    let env = world.recorded("env.1");
    for line in [
        "TF_VAR_admin_ssh_public_key=ssh-ed25519 AAAAC3public",
        "VULTR_API_KEY=vultr-value",
        "TAILSCALE_OAUTH_CLIENT_ID=client-id-value",
        "TAILSCALE_OAUTH_CLIENT_SECRET=client-secret-value",
    ] {
        assert!(env.lines().any(|l| l == line), "{line}");
    }
    // The private half of the login key is no business of tofu's.
    assert!(!env.contains("private-login-key"));
    assert!(!argv.join("\n").contains("-value"));
}

#[test]
fn an_operator_item_without_a_credential_is_refused_naming_the_field() {
    let item = operator_item("vultr api key", PUBLIC_KEY);
    let name = ServerName::try_from("orchard".to_owned()).unwrap();
    let machine = Machine {
        name: &name,
        region: "sgp",
        size: "s",
        image: "i",
        network: "n",
        network_by_region: true,
        tag: "t",
    };

    let error = inputs(&machine, &item).err().unwrap();

    assert!(error.message.contains("vultr api key"), "{}", error.message);
}

#[test]
fn a_public_key_that_is_not_one_ed25519_line_is_refused_before_tofu_starts() {
    let rows = [
        (
            "a private key",
            "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaA\n-----END OPENSSH PRIVATE KEY-----",
        ),
        ("another key type", "ssh-rsa AAAAB3Nza"),
        ("two lines", "ssh-ed25519 AAAAC3one\nssh-ed25519 AAAAC3two"),
        ("a line then more", "ssh-ed25519 AAAAC3one\n"),
    ];
    let name = ServerName::try_from("orchard".to_owned()).unwrap();
    let machine = Machine {
        name: &name,
        region: "sgp",
        size: "s",
        image: "i",
        network: "n",
        network_by_region: true,
        tag: "t",
    };
    for (case, value) in rows {
        let item = operator_item("", value);

        let error = inputs(&machine, &item).err().unwrap();

        assert!(
            error.message.contains("admin public key"),
            "{case}: {}",
            error.message
        );
        assert!(
            !error.message.contains("AAAA") && !error.message.contains("b3Blbn"),
            "{case}"
        );
    }
}

#[test]
fn import_runs_tofus_import_with_the_address_and_the_id() {
    let world = world();
    world.reply("last", "", "", 0);

    world
        .tofu()
        .import("vultr_instance.server", "abc-123")
        .unwrap();

    let argv = world.argv(1);
    assert_eq!(argv[0], "import");
    assert_eq!(
        &argv[argv.len() - 2..],
        ["vultr_instance.server", "abc-123"]
    );
}

#[test]
fn a_refresh_writes_what_it_found_to_a_copy_beside_the_state_and_gives_what_tofu_said() {
    let world = world();
    let said = r#"{"type":"change_summary","@message":"Apply complete! Resources: 0 added, 0 changed, 0 destroyed.","changes":{"add":0,"change":0,"remove":0,"operation":"apply"}}"#;
    world.reply("last", said, "", 0);
    let mut lines = Vec::new();

    let copy = world.tofu().refresh(&mut lines).unwrap();

    let argv = world.argv(1);
    assert_eq!(
        argv[..6],
        [
            "apply",
            "-refresh-only",
            "-auto-approve",
            "-json",
            "-input=false",
            "-no-color"
        ]
    );
    assert!(argv.contains(&format!("-state={}", world.state.display())));
    assert!(argv.contains(&format!("-state-out={}", copy.display())));
    assert_ne!(copy, world.state);
    assert_eq!(copy.parent(), world.state.parent());
    assert!(argv.iter().any(|a| a.starts_with("-var=")));
    assert_eq!(
        lines,
        ["Apply complete! Resources: 0 added, 0 changed, 0 destroyed."]
    );
}

#[test]
fn a_refresh_that_fails_says_what_tofu_said_and_leaves_no_copy_to_move_over_the_state() {
    let world = world();
    let progress =
        r#"{"type":"apply_errored","@message":"vultr_block_storage.volume: Refresh failed"}"#;
    let error = r#"{"type":"diagnostic","diagnostic":{"severity":"error","summary":"Invalid API key","detail":"The key was refused."}}"#;
    world.reply("last", &format!("{progress}\n{error}"), "", 1);
    fs::write(
        world.state.with_extension("refreshed"),
        "an earlier finding",
    )
    .unwrap();
    let mut lines = Vec::new();

    let failed = world.tofu().refresh(&mut lines).unwrap_err();

    assert_eq!(
        failed.message,
        "tofu refresh failed: Invalid API key: The key was refused."
    );
    assert_eq!(lines, ["vultr_block_storage.volume: Refresh failed"]);
    assert!(!world.state.with_extension("refreshed").exists());
}

#[test]
fn a_failed_command_says_what_a_person_can_act_on_and_never_repeats_a_credential() {
    let diagnostic = |summary: &str, detail: &str, address: &str| {
        format!(
            "{{\"type\":\"diagnostic\",\"diagnostic\":{{\"severity\":\"error\",\"summary\":\"{summary}\",\"detail\":\"{detail}\",\"address\":\"{address}\"}}}}\n"
        )
    };
    let rows = [
        (
            "an object the vendor already has",
            diagnostic(
                "creating instance",
                "label already exists in the account",
                "vultr_instance.server",
            ),
            "",
            "`vultr_instance.server` already exists, and this server's state does not hold it: it is another server's, was left by an earlier run of this server that did not finish, or was made by hand. Find which in the vendor's console or its dashboard: for another server's, choose another name; for one left by a run or made by hand that nothing uses, remove it. Then run again",
        ),
        (
            "an object whose address tofu leaves out",
            diagnostic("Error", "A tag with that name already exists.", ""),
            "",
            "`an object` already exists, and this server's state does not hold it: it is another server's, was left by an earlier run of this server that did not finish, or was made by hand. Find which in the vendor's console or its dashboard: for another server's, choose another name; for one left by a run or made by hand that nothing uses, remove it. Then run again",
        ),
        (
            "the state lock held",
            diagnostic("Error acquiring the state lock", "Lock Info: ID abc", ""),
            "",
            "a previous OpenTofu run may still be running: wait and run again",
        ),
        (
            "any other diagnostic",
            diagnostic(
                "Invalid region",
                "The region zzz is not offered.\\nSee the list.",
                "",
            ),
            "",
            "tofu apply failed: Invalid region: The region zzz is not offered.",
        ),
        (
            "no diagnostic, only text on standard error",
            String::new(),
            "\nError: provider plugin crashed\nmore\n",
            "tofu apply failed: Error: provider plugin crashed",
        ),
        (
            "the state lock held, said on standard error",
            String::new(),
            "Error: Error acquiring the state lock\n",
            "a previous OpenTofu run may still be running: wait and run again",
        ),
        (
            "nothing said",
            String::new(),
            "",
            "tofu apply failed: exited with status 1",
        ),
    ];

    for (case, stdout, stderr, expected) in rows {
        let world = world();
        world.reply("last", &stdout, stderr, 1);

        world.keep_a_plan();
        let error = world.tofu().apply(&mut Vec::new()).unwrap_err();

        assert_eq!(error.message, expected, "{case}");
        assert!(!error.message.contains("-value"), "{case}");
    }
}

#[test]
fn a_lock_file_a_dead_run_left_is_removed_before_a_command_and_one_a_running_tofu_holds_is_kept() {
    let rows = [
        ("no tofu holds it", false, false),
        ("tofu holds it", true, true),
    ];

    for (case, held, kept) in rows {
        let world = world();
        world.reply("last", SUMMARY_LINE, "", 0);
        let lock = world.standins.dir.join(".orchard.tfstate.lock.info");
        fs::write(&lock, "{}").unwrap();
        let running = fs::File::create(world.state.with_extension("tfout")).unwrap();
        if held {
            running.lock().unwrap();
        }

        world.tofu().plan(Mode::Apply).unwrap();

        assert_eq!(lock.exists(), kept, "{case}");
    }
}

#[test]
fn an_apply_leaves_no_file_of_its_output_and_a_failed_one_none_either() {
    let rows = [("it succeeded", 0), ("it failed", 1)];

    for (case, status) in rows {
        let world = world();
        world.reply("last", SUMMARY_LINE, "", status);

        world.keep_a_plan();
        let _ = world.tofu().apply(&mut Vec::new());

        assert!(!world.state.with_extension("tfout").exists(), "{case}");
        assert!(!world.state.with_extension("tferr").exists(), "{case}");
    }
}

#[test]
fn every_tofu_command_runs_under_a_umask_that_keeps_the_files_it_makes_private() {
    let world = world();
    world.reply("last", SUMMARY_LINE, "", 0);
    let tofu = world.tofu();

    tofu.init().unwrap();
    tofu.plan(Mode::Apply).unwrap();
    tofu.plan_to_apply(Mode::Apply).unwrap();
    tofu.apply(&mut Vec::new()).unwrap();
    tofu.import("vultr_instance.server", "id-1").unwrap();
    tofu.refresh(&mut Vec::new()).unwrap();

    for call in 1..=6 {
        assert_eq!(
            world.recorded(&format!("umask.{call}")).trim(),
            "0077",
            "call {call}"
        );
    }
}
