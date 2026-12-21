//! A login's agent, over the real `ssh-agent` and `ssh-add` and a stand-in `ssh` that looks at
//! the agent it was pointed at. No server is reached.

mod common;
mod support;

use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::thread;
use std::time::Duration;

use common::wait_until;
use drydock::ssh::Login;
use drydock_core::process::{Cancel, RemoteCmd, Runner, Secret};
use drydock_core::types::DeployKey;
use support::{Scratch, kill, mac_with};

// Writes down what the agent it is told to use holds and the mode of the folder it is in, and
// keeps a second name for the agent's socket: it stays when the agent removes its own, so a
// later `ssh-add -l` tells a stopped agent (status 2) from a running one.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
for a in "$@"; do case $a in -oIdentityAgent=*) sock=${a#-oIdentityAgent=} ;; esac; done
echo "$sock" >"$d/socket"
ln "$sock" "$d/alias"
SSH_AUTH_SOCK=$sock ssh-add -L >"$d/held"
ls -ld "${sock%/*}" >"$d/mode"
[ -e "$d/hang" ] && exec sleep 30
"#;

const HOST: &str = "orchard.example.ts.net";
const WINDOW: Duration = Duration::from_secs(1);

// A scratch folder holding a freshly made admin key, and that key.
fn admin_key() -> (Scratch, Secret, String) {
    let scratch = Scratch::new();
    let key = scratch.path("key");
    let made = Command::new("ssh-keygen")
        .args(["-q", "-t", "ed25519", "-N", "", "-f"])
        .arg(&key)
        .status()
        .unwrap();
    assert!(made.success());
    let private = Secret::text(fs::read_to_string(&key).unwrap()).unwrap();
    let public = fs::read_to_string(scratch.path("key.pub")).unwrap();
    (
        scratch,
        private,
        public.split_whitespace().nth(1).unwrap().to_owned(),
    )
}

// `ssh-add -l` against the agent's second socket name: 2 is no agent there.
fn agent_status(scratch: &Scratch) -> Option<i32> {
    Command::new("ssh-add")
        .arg("-l")
        .env("SSH_AUTH_SOCK", scratch.path("alias"))
        .status()
        .unwrap()
        .code()
}

fn stopped(scratch: &Scratch) {
    wait_until("the agent to stop", || agent_status(scratch) == Some(2));
}

fn socket_of(scratch: &Scratch) -> String {
    fs::read_to_string(scratch.path("socket"))
        .unwrap()
        .trim()
        .to_owned()
}

#[test]
fn a_login_holds_the_admin_key_in_a_private_agent_that_ends_with_it() {
    let (scratch, private, body) = admin_key();
    let runner = mac_with(vec![("DRYDOCK_SSH", scratch.script("ssh", SSH))]);

    let login = Login::start(&runner, &private, HOST, None, WINDOW).unwrap();
    login.run(&RemoteCmd::literal("true")).unwrap();
    let socket = socket_of(&scratch);
    assert!(
        Path::new(&socket).exists(),
        "the agent is there while the login is"
    );
    assert_ne!(agent_status(&scratch), Some(2));
    drop(login);

    let held = fs::read_to_string(scratch.path("held")).unwrap();
    assert!(held.contains(&body), "the agent held the admin key: {held}");
    let mode = fs::read_to_string(scratch.path("mode")).unwrap();
    assert!(mode.starts_with("drwx------"), "{mode}");
    stopped(&scratch);
    assert!(
        !Path::new(&socket).parent().unwrap().exists(),
        "its folder is gone"
    );
}

#[test]
fn a_cancel_in_the_middle_of_a_login_still_stops_the_agent_and_removes_its_folder() {
    let (scratch, private, _) = admin_key();
    fs::write(scratch.path("hang"), "").unwrap();
    let cancel = Cancel::new();
    let runner: Runner =
        mac_with(vec![("DRYDOCK_SSH", scratch.script("ssh", SSH))]).with_cancel(&cancel);
    let login = Login::start(&runner, &private, HOST, None, WINDOW).unwrap();

    let result = thread::scope(|scope| {
        scope.spawn(|| {
            wait_until("the login to be running", || scratch.path("held").exists());
            cancel.cancel();
        });
        login.run(&RemoteCmd::literal("true"))
    });
    drop(login);

    assert_eq!(result.unwrap_err().message, "cancelled");
    stopped(&scratch);
    assert!(!Path::new(&socket_of(&scratch)).parent().unwrap().exists());
}

#[test]
fn a_recorded_host_key_of_another_kind_is_refused_before_any_agent_starts() {
    let (scratch, private, body) = admin_key();
    let ecdsa = DeployKey::try_from(format!("ecdsa-sha2-nistp256 {body}")).unwrap();
    // No agent can start: the program is not there.
    let runner = mac_with(vec![("DRYDOCK_SSH_AGENT", scratch.path("nowhere"))]);

    let refused = Login::start(&runner, &private, HOST, Some(&ecdsa), WINDOW)
        .err()
        .unwrap();

    assert!(
        refused
            .message
            .contains("is ecdsa-sha2-nistp256, and drydock trusts"),
        "{}",
        refused.message
    );
    // The message names where the pinned key lives: a field of the server's item.
    assert!(
        refused
            .message
            .contains("the field \"host key\" of the server's item in 1Password"),
        "{}",
        refused.message
    );
}

// The login lives in a child of this test binary, in a process group of its own, so that the
// test can signal the group as a terminal does on Ctrl-c. Only that child, started by
// `a_signal_to_a_logins_process_group_ends_the_agent_with_it`, does anything here.
#[test]
fn the_login_child_of_the_group_test() {
    let Ok(dir) = std::env::var("DRYDOCK_LOGIN_CHILD_DIR") else {
        return;
    };
    let dir = PathBuf::from(dir);
    let runner = mac_with(vec![("DRYDOCK_SSH", dir.join("ssh"))]);
    let private = Secret::text(fs::read_to_string(dir.join("key")).unwrap()).unwrap();
    let login = Login::start(&runner, &private, HOST, None, WINDOW).unwrap();
    login.run(&RemoteCmd::literal("true")).unwrap();
    fs::write(dir.join("ready"), "").unwrap();
    thread::sleep(Duration::from_secs(60));
}

#[test]
fn a_signal_to_a_logins_process_group_ends_the_agent_with_it() {
    for signal in ["INT", "KILL"] {
        let (scratch, _, _) = admin_key();
        scratch.script("ssh", SSH);
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "the_login_child_of_the_group_test"])
            .env("DRYDOCK_LOGIN_CHILD_DIR", &scratch.0)
            .process_group(0)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        wait_until("the login to be up", || scratch.path("ready").exists());

        let sent = kill(&["-s", signal, "--", &format!("-{}", child.id())]);
        child.wait().unwrap();

        assert!(sent, "{signal}");
        stopped(&scratch);
        let _ = fs::remove_dir_all(Path::new(&socket_of(&scratch)).parent().unwrap());
    }
}

// `ssh -G` prints what a login would use, and connects nowhere. The person's own configuration
// names other keys, agents and known-hosts files and forwards the agent.
const RESOLVING_SSH: &str = r#"#!/bin/sh
d=${0%/*}
HOME=$d/home ssh -G "$@" >"$d/resolved"
"#;

#[test]
fn ssh_resolves_drydocks_options_over_a_persons_own_configuration() {
    let (_, _, body) = admin_key();
    let pin = DeployKey::try_from(format!("ssh-ed25519 {body}")).unwrap();
    let rows = [(None, "accept-new"), (Some(pin), "true")];
    for (pinned, strict) in rows {
        let (scratch, private, _) = admin_key();
        fs::create_dir_all(scratch.path("home/.ssh")).unwrap();
        fs::write(
            scratch.path("home/.ssh/config"),
            "Host *\n  IdentityFile ~/.ssh/theirs\n  IdentityAgent /tmp/theirs-agent\n  \
             UserKnownHostsFile ~/.ssh/theirs_known\n  ForwardAgent yes\n",
        )
        .unwrap();
        let runner = mac_with(vec![("DRYDOCK_SSH", scratch.script("ssh", RESOLVING_SSH))]);
        let login = Login::start(&runner, &private, HOST, pinned.as_ref(), WINDOW).unwrap();

        login.run(&RemoteCmd::literal("true")).unwrap();

        let resolved = scratch.read("resolved");
        let value = |key: &str| {
            let line = resolved.lines().find(|l| l.starts_with(&format!("{key} ")));
            line.unwrap_or_else(|| panic!("{key}: {resolved}"))
                .split_once(' ')
                .unwrap()
                .1
        };
        assert_eq!(value("identityfile"), "none", "{strict}");
        assert!(value("identityagent").ends_with("/a"), "{strict}");
        assert!(
            value("userknownhostsfile").ends_with("/known_hosts"),
            "{strict}"
        );
        assert_eq!(value("globalknownhostsfile"), "/dev/null", "{strict}");
        assert_eq!(value("hostkeyalgorithms"), "ssh-ed25519", "{strict}");
        assert_eq!(value("forwardagent"), "no", "{strict}");
        assert_eq!(value("serveraliveinterval"), "15", "{strict}");
        assert_eq!(value("serveralivecountmax"), "4", "{strict}");
        assert_eq!(value("stricthostkeychecking"), strict);
        assert!(!resolved.contains("theirs"), "{strict}: {resolved}");
    }
}
