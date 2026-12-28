//! The read of a server for its page: one `ssh` call for its toolchain and one for what it says of
//! itself as a machine, over the admin login, to a stand-in that answers as a server would, and the
//! time it gives said in this Mac's time by a stand-in `date`.

mod common;
mod screen_rig;
mod support;

use std::fs;

use drydock::engine::Installed;
use drydock::model::ServerLists;
use drydock::remote::HeldLists;
use drydock::screen::{Msg, ServerAnswer, ServerLogin, check_server_action, read_server_action};
use drydock_core::error::Result;
use drydock_core::process::{system_status_cmd, toolchain_read_cmd};
use drydock_core::types::{DeployKey, Package, Profile, ServerName};

use common::{FakeOp, runner_of};
use screen_rig::{op_calls, operator_item_of, operator_op};

// Each call's arguments are lines of `ssh-argv`, after a line `call`; it prints `ssh-out` and
// exits with `ssh-status`. The status of the machine is `ssh-system`, after its exit status and a
// newline; without it, the server's program does not know the question.
const SSH: &str = r#"#!/bin/sh
d=${0%/*}
echo call >>"$d/ssh-argv"
printf '%s\n' "$@" >>"$d/ssh-argv"
case "$*" in *"system status"*)
    [ -e "$d/ssh-system" ] || exit 2
    sed 1d "$d/ssh-system"
    exit "$(sed -n 1p "$d/ssh-system")" ;;
esac
cat "$d/ssh-out" 2>/dev/null
exit "$(cat "$d/ssh-status" 2>/dev/null || echo 0)"
"#;

const SSH_AGENT: &str = "#!/bin/sh\nexec ssh-agent \"$@\"\n";
const SSH_ADD: &str = "#!/bin/sh\ncat >/dev/null\nexit 0\n";

// Says every time as 23 Dec 15:27, unless `date-fails` is there.
const DATE: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$@" >"$d/date-argv"
[ -e "$d/date-fails" ] && exit 1
echo "23 12 15:27"
"#;

const LOCK: &str = r#"{"nodes":{"nixpkgs":{"locked":{"lastModified":1795932000}}}}"#;
// 29 Nov 2026.
const PINNED: u64 = 1795932000;
const WRITTEN: &str = "1797000000";

struct Server {
    fake: FakeOp,
}

impl Server {
    fn new() -> Server {
        Server {
            fake: operator_op(&[]),
        }
    }

    fn answers(&self, out: &str, status: i32) {
        fs::write(self.fake.path().with_file_name("ssh-out"), out).unwrap();
        fs::write(
            self.fake.path().with_file_name("ssh-status"),
            status.to_string(),
        )
        .unwrap();
    }

    // What `system status` prints, and its exit status.
    fn says_of_itself(&self, status: i32, out: &str) {
        let file = self.fake.path().with_file_name("ssh-system");
        fs::write(file, format!("{status}\n{out}")).unwrap();
    }

    fn date_fails(&self) {
        fs::write(self.fake.path().with_file_name("date-fails"), "").unwrap();
    }

    // What the read answered, and the op calls made during it.
    fn read(&self) -> (Result<Option<Installed>>, usize) {
        let (read, calls) = self.read_whole();
        (read.map(|answer| answer.toolchain.installed), calls)
    }

    // The same, with the whole answer.
    fn read_whole(&self) -> (Result<ServerAnswer>, usize) {
        let item = operator_item_of(&self.fake);
        let ssh = self.fake.script("ssh", SSH);
        let agent = self.fake.script("ssh-agent", SSH_AGENT);
        let add = self.fake.script("ssh-add", SSH_ADD);
        let date = self.fake.script("date", DATE);
        let runner = runner_of(&[
            ("DRYDOCK_SSH", ssh.as_path()),
            ("DRYDOCK_SSH_AGENT", agent.as_path()),
            ("DRYDOCK_SSH_ADD", add.as_path()),
            ("DRYDOCK_DATE", date.as_path()),
        ]);
        let before = op_calls(&self.fake);
        let Msg::ServerRead(asked, read) = read_server_action(&runner, &item, &login()) else {
            panic!("the read answers with anything but its read");
        };
        assert_eq!(asked, 7);
        (read, op_calls(&self.fake) - before)
    }

    fn recorded(&self, file: &str) -> Vec<String> {
        let text = self.fake.recorded(file).unwrap_or_default();
        text.lines().map(str::to_owned).collect()
    }
}

impl Server {
    // What the check said, and the op calls made during it.
    fn check(&self) -> (bool, usize) {
        let item = operator_item_of(&self.fake);
        let ssh = self.fake.script("ssh", SSH);
        let agent = self.fake.script("ssh-agent", SSH_AGENT);
        let add = self.fake.script("ssh-add", SSH_ADD);
        let date = self.fake.script("date", DATE);
        let runner = runner_of(&[
            ("DRYDOCK_SSH", ssh.as_path()),
            ("DRYDOCK_SSH_AGENT", agent.as_path()),
            ("DRYDOCK_SSH_ADD", add.as_path()),
            ("DRYDOCK_DATE", date.as_path()),
        ]);
        let before = op_calls(&self.fake);
        let Msg::ServerChecked(asked, server, read) = check_server_action(&runner, &item, &login())
        else {
            panic!("the check answers with anything but its check");
        };
        assert_eq!((asked, server.as_str()), (7, "orchard"));
        (read.is_ok(), op_calls(&self.fake) - before)
    }
}

fn login() -> ServerLogin {
    ServerLogin {
        read: 7,
        server: ServerName::try_from("orchard".to_owned()).unwrap(),
        host: "orchard.example-tailnet.ts.net".to_owned(),
        host_key: Some(
            DeployKey::try_from(
                "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee"
                    .to_owned(),
            )
            .unwrap(),
        ),
    }
}

// What a server with no lists prints before anything else.
const NO_LISTS: &str = "none 0\n";

// What a server prints: no lists, then when its marker was written and the lock beside it.
fn marker(written: &str, lock: &str) -> String {
    format!("{NO_LISTS}{written}\n{lock}")
}

#[test]
fn a_server_with_a_toolchain_answers_when_in_this_macs_time_and_from_which_day_over_two_ssh_calls()
{
    let server = Server::new();
    server.answers(&marker(WRITTEN, LOCK), 0);

    let (read, op_calls) = server.read();

    assert_eq!(
        read.unwrap(),
        Some(Installed {
            at: Some("23 Dec 15:27".to_owned()),
            nixpkgs_date: Some(PINNED),
        })
    );
    let argv = server.recorded("ssh-argv");
    assert_eq!(argv.iter().filter(|a| *a == "call").count(), 2);
    assert!(argv.contains(&toolchain_read_cmd().as_str().to_owned()));
    assert_eq!(argv.last().unwrap(), system_status_cmd().as_str());
    assert!(argv.contains(&"admin@orchard.example-tailnet.ts.net".to_owned()));
    // The host key the record holds is the one ssh trusts.
    assert!(argv.contains(&"-oStrictHostKeyChecking=yes".to_owned()));
    assert_eq!(
        server.recorded("date-argv"),
        ["-r", WRITTEN, "+%d %m %H:%M"]
    );
    assert_eq!(op_calls, 0);
}

#[test]
fn each_answer_of_the_server_becomes_not_installed_unknown_versions_or_a_failed_read() {
    let unknown_versions = Some(Installed {
        at: Some("23 Dec 15:27".to_owned()),
        nixpkgs_date: None,
    });
    // (case, what ssh prints, its exit status, what the read answers: None when it failed)
    let table = [
        ("no marker", NO_LISTS.to_owned(), 0, Some(None)),
        (
            "no lock",
            marker(WRITTEN, ""),
            0,
            Some(unknown_versions.clone()),
        ),
        (
            "a lock with no date",
            marker(WRITTEN, "{}"),
            0,
            Some(unknown_versions),
        ),
        ("unreachable", String::new(), 255, None),
        ("a marker that cannot be read", String::new(), 1, None),
        ("no time", marker("soon", LOCK), 0, None),
    ];

    for (case, out, status, wanted) in table {
        let server = Server::new();
        server.answers(&out, status);

        let (read, _) = server.read();

        assert_eq!(read.ok(), wanted, "{case}");
    }
}

#[test]
fn a_time_date_cannot_say_leaves_installed_without_it() {
    let server = Server::new();
    server.answers(&marker(WRITTEN, LOCK), 0);
    server.date_fails();

    let (read, _) = server.read();

    assert_eq!(
        read.unwrap(),
        Some(Installed {
            at: None,
            nixpkgs_date: Some(PINNED),
        })
    );
}

#[test]
fn a_check_is_the_read_in_one_ssh_call_with_the_recorded_host_key_and_no_op_call_online_or_not() {
    // Online when the login and the read worked: a server with no toolchain yet is up.
    for (case, out, status, online) in [
        ("with a toolchain", marker(WRITTEN, LOCK), 0, true),
        ("with none yet", NO_LISTS.to_owned(), 0, true),
        ("not reached", String::new(), 255, false),
    ] {
        let server = Server::new();
        server.answers(&out, status);

        let (answered, op_calls) = server.check();

        assert_eq!(answered, online, "{case}");
        let argv = server.recorded("ssh-argv");
        assert_eq!(argv.iter().filter(|a| *a == "call").count(), 1, "{case}");
        assert_eq!(argv.last().unwrap(), toolchain_read_cmd().as_str());
        assert!(argv.contains(&"admin@orchard.example-tailnet.ts.net".to_owned()));
        assert!(argv.contains(&"-oStrictHostKeyChecking=yes".to_owned()));
        assert_eq!(op_calls, 0, "{case}");
    }
}

#[test]
fn the_lists_the_server_holds_come_through_the_read() {
    let server = Server::new();
    let file = r#"{"profiles":["desk"],"packages":["git"]}"#;
    let out = format!("file {}\n{file}{WRITTEN}\n{LOCK}", file.len());
    server.answers(&out, 0);

    let (read, _) = server.read_whole();

    let lists = ServerLists {
        profiles: vec![Profile::Desk],
        packages: vec![Package::try_from("git".to_owned()).unwrap()],
    };
    assert!(matches!(read.unwrap().toolchain.lists, HeldLists::Recorded(held) if held == lists));
}

#[test]
fn what_the_machine_says_of_itself_comes_through_the_read_and_a_lost_connection_fails_it() {
    const SAYS: &str = r#"{"version":1,"restart":{"due":true,"packages":["libc6"]},"unmet":["owner-tool"],"tailscale_version":"1.106.4"}"#;
    // (case, the exit status and output of the question, the Tailscale that came through: the outer
    // None when the read failed, the inner when the server cannot say)
    let table = [
        ("a server that says", 0, SAYS, Some(Some("1.106.4"))),
        ("a program too old to say", 2, "", Some(None)),
        ("a connection that is lost", 255, "", None),
    ];
    for (case, status, out, wanted) in table {
        let server = Server::new();
        server.answers(&marker(WRITTEN, LOCK), 0);
        server.says_of_itself(status, out);

        let (read, _) = server.read_whole();

        let found = read.ok().map(|answer| answer.system);
        let version = (found.as_ref())
            .map(|system| system.as_ref().and_then(|s| s.tailscale_version.as_deref()));
        assert_eq!(version, wanted, "{case}");
        if let Some(Some(system)) = found {
            assert!(system.restart.due, "{case}");
            assert_eq!(system.unmet, ["owner-tool"], "{case}");
        }
    }
}
