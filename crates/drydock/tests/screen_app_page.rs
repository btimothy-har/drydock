//! What the app page's workers send the screen, over the app rig's stand-ins, and the page in the
//! program itself in a pseudo-terminal: given a long token as a terminal pastes it, and with the
//! app's addresses changed.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::ffi::OsStr;
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::PermissionsExt;
use std::os::unix::process::CommandExt;
use std::path::PathBuf;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use app_rig::switching::{PRIVATE, PUBLIC, web_at, web_is};
use app_rig::{Apps, app};
use common::runner_of;
use drydock::cloudflare;
use drydock::engine::EnvironmentChoice;
use drydock::screen::{
    AppRead, Msg, SERVICE_ACCOUNT_LINK, ServerLogin, choose_environment_action, keep_token_action,
    open_link_action, read_app_action,
};
use drydock_core::error::Error;
use drydock_core::process::Secret;
use drydock_core::types::EnvironmentId;
use engine_rig::destroy::ZONES;
use engine_rig::{operator_item, orchard_name};
use rustix::pty::{OpenptFlags, grantpt, openpt, ptsname, unlockpt};
use rustix::termios::{Winsize, tcsetwinsize};

const ENVIRONMENTS: &str = "envtally drydock orchard tally\nenvshop shop\n";

/// `tally` on `orchard` with the Environment `envtally`, and no token.
fn needs_a_token() -> Apps {
    let apps = Apps::added();
    apps.world.set("environments", ENVIRONMENTS);
    let id = EnvironmentId::try_from("envtally".to_owned()).unwrap();
    apps.engine()
        .choose_environment(
            &orchard_name(),
            &app("tally"),
            &EnvironmentChoice::Existing(id),
        )
        .unwrap();
    apps
}

fn folder(apps: &Apps) -> PathBuf {
    apps.world.work.parent().unwrap().to_owned()
}

/// What a read of tally's page sends, each as text, and the calls it made.
fn read(apps: &Apps, on_server: bool) -> (Vec<String>, Vec<String>) {
    let dir = folder(apps);
    let programs = ["ssh", "ssh-agent", "ssh-add"].map(|name| dir.join(name));
    let runner = runner_of(&[
        ("DRYDOCK_SSH", &programs[0]),
        ("DRYDOCK_SSH_AGENT", &programs[1]),
        ("DRYDOCK_SSH_ADD", &programs[2]),
    ]);
    let read = AppRead {
        read: 7,
        app: app("tally"),
        login: on_server.then(|| ServerLogin {
            read: 7,
            server: orchard_name(),
            host: "orchard.example.test".to_owned(),
            host_key: None,
        }),
    };
    let mark = apps.calls().len();
    let mut sent = Vec::new();
    read_app_action(
        &runner,
        &apps.world.op_client(),
        || Ok(operator_item("vault-a")),
        &read,
        &mut |msg| {
            sent.push(match msg {
                Msg::Environments(7, Ok(all)) => {
                    let names: Vec<_> = all.iter().map(|e| e.name.as_str()).collect();
                    names.join(", ")
                }
                Msg::SecretNames(7, Ok(names)) => names.join(" "),
                _ => "another message".to_owned(),
            });
        },
    );
    (sent, apps.calls_after(mark))
}

#[test]
fn a_read_sends_the_names_of_the_environments_and_with_a_login_the_names_on_the_server() {
    let apps = needs_a_token();
    apps.world.set("secret-names", "API_KEY\nDB_URL\n");
    let environments = "drydock orchard tally, shop".to_owned();

    let (sent, calls) = read(&apps, false);
    assert_eq!(sent, [environments.as_str()]);
    assert_eq!(calls, ["op env-list"]);

    let (sent, calls) = read(&apps, true);
    assert_eq!(sent, [environments, "API_KEY DB_URL".to_owned()]);
    assert_eq!(calls, ["op env-list", "ssh-add", "ssh names"]);
}

#[test]
fn a_choice_answers_with_the_environment_the_record_then_holds() {
    let apps = Apps::added();
    let mut sent = Vec::new();

    choose_environment_action(
        &apps.engine(),
        &orchard_name(),
        &app("tally"),
        &EnvironmentChoice::Own,
        &mut |msg| sent.push(msg),
    );

    let [Msg::EnvironmentChosen(Ok(id))] = &sent[..] else {
        panic!("{} messages", sent.len())
    };
    assert_eq!(apps.entry().unwrap().environment.as_ref(), Some(id));
}

#[test]
fn a_kept_token_is_followed_by_the_plan_that_loads_the_secrets_and_a_refused_one_by_nothing() {
    // (case, whether tally has an Environment, what is sent)
    let table = [
        (
            "kept",
            true,
            vec![
                "kept",
                "Load the secrets of tally on orchard from 1Password",
            ],
        ),
        ("refused", false, vec!["not kept"]),
    ];
    for (case, has_one, wanted) in table {
        let apps = if has_one {
            needs_a_token()
        } else {
            Apps::added()
        };
        let mut sent = Vec::new();

        keep_token_action(
            &apps.engine(),
            &orchard_name(),
            &app("tally"),
            Secret::token("ops_made-up".to_owned()).unwrap(),
            &mut |msg| {
                sent.push(match msg {
                    Msg::TokenKept(Ok(())) => "kept".to_owned(),
                    Msg::TokenKept(Err(_)) => "not kept".to_owned(),
                    Msg::Planned(Ok(plan)) => plan.title,
                    _ => "another message".to_owned(),
                });
            },
        );

        assert_eq!(sent, wanted, "{case}");
    }
}

#[test]
fn the_link_is_opened_whole_by_open_and_a_failure_is_told() {
    let apps = Apps::added();
    let open = folder(&apps).join("open");
    for (status, wanted) in [
        (0, Ok(())),
        (1, Err(Error::failure("open refused the address"))),
    ] {
        let body =
            format!("#!/bin/sh\nprintf '%s\\n' \"$@\" >\"${{0%/*}}/opened\"\nexit {status}\n");
        script(&open, &body);

        let Msg::LinkOpened(answer) = open_link_action(&runner_of(&[("DRYDOCK_OPEN", &open)]))
        else {
            panic!("another message")
        };

        assert_eq!(answer, wanted);
        assert_eq!(apps.world.recorded("opened").trim(), SERVICE_ACCOUNT_LINK);
    }
}

fn script(path: &PathBuf, body: &str) {
    fs::write(path, body).unwrap();
    fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
}

const OPERATOR: &str = r#"{"id":"x","vault":{"id":"vault-a","name":"drydock"},"fields":[{"label":"vultr api key","value":"vultr-value"},{"label":"tailscale client id","value":"client-id-value"},{"label":"tailscale client secret","value":"client-secret-value"}]}"#;

const ADMIN_KEY: &str = r#"{"id":"s","fields":[{"label":"private key","value":"private-login-key"},{"label":"public key","value":"ssh-ed25519 AAAAC3public"}]}"#;

// The rig's `op`, which also answers the operator item and the SSH Key item from files.
const FRONT_OP: &str = r#"#!/bin/sh
d=${0%/*}
[ "$1 $2" = "item get" ] && [ -f "$d/item.$3" ] && exec cat "$d/item.$3"
exec "$d/op" "$@"
"#;

const AGENT_FILE: &str = ".config/1Password/ssh/agent.toml";

/// The program in a pseudo-terminal of 80 by 24: what is typed goes in as a terminal sends it,
/// and what it draws is kept as the 24 rows a person sees.
struct Terminal {
    child: Child,
    side: File,
    output: Receiver<Vec<u8>>,
    said: Vec<u8>,
}

impl Terminal {
    fn start(apps: &Apps) -> Terminal {
        let dir = folder(apps);
        fs::write(dir.join("item.operator"), OPERATOR).unwrap();
        fs::write(dir.join("item.admin key"), ADMIN_KEY).unwrap();
        script(&dir.join("front-op"), FRONT_OP);
        // The vault is offered to SSH already, so no page asks about it.
        fs::create_dir_all(dir.join(AGENT_FILE).parent().unwrap()).unwrap();
        fs::write(dir.join(AGENT_FILE), "[[ssh-keys]]\nvault = \"drydock\"\n").unwrap();

        let side = openpt(OpenptFlags::RDWR | OpenptFlags::NOCTTY).unwrap();
        grantpt(&side).unwrap();
        unlockpt(&side).unwrap();
        let size = Winsize {
            ws_row: 24,
            ws_col: 80,
            ws_xpixel: 0,
            ws_ypixel: 0,
        };
        let name = ptsname(&side, Vec::new()).unwrap();
        let name = OsStr::from_bytes(name.as_bytes());
        let open = || File::options().read(true).write(true).open(name).unwrap();
        let tty = open();
        tcsetwinsize(&tty, size).unwrap();

        let mut command = Command::new(env!("CARGO_BIN_EXE_drydock"));
        command
            .env_remove("DRYDOCK_VAULT")
            .env("HOME", &dir)
            .env("XDG_STATE_HOME", dir.join("state"))
            .env("TERM", "xterm-256color");
        for (var, file) in [
            ("DRYDOCK_OP", "front-op"),
            ("DRYDOCK_TOFU", "tofu"),
            ("DRYDOCK_SSH", "ssh"),
            ("DRYDOCK_SSH_AGENT", "ssh-agent"),
            ("DRYDOCK_SSH_ADD", "ssh-add"),
            ("DRYDOCK_CURL", "curl"),
        ] {
            command.env(var, dir.join(file));
        }
        command
            .stdin(Stdio::from(tty))
            .stdout(open())
            .stderr(open());
        // A session of its own: the terminal the tests run in is not the program's.
        // SAFETY: `setsid` is one system call and allocates nothing, as `pre_exec` asks.
        unsafe {
            command.pre_exec(|| rustix::process::setsid().map(drop).map_err(Into::into));
        }
        let child = command.spawn().unwrap();
        let side = File::from(side);
        let (tx, output) = mpsc::channel();
        let mut from = side.try_clone().unwrap();
        thread::spawn(move || {
            let mut bytes = [0; 4096];
            // The end is an error on Linux and an empty read on a Mac.
            while let Ok(n @ 1..) = from.read(&mut bytes) {
                if tx.send(bytes[..n].to_vec()).is_err() {
                    break;
                }
            }
        });
        Terminal {
            child,
            side,
            output,
            said: Vec::new(),
        }
    }

    fn type_in(&mut self, text: &str) {
        self.side.write_all(text.as_bytes()).unwrap();
    }

    fn wait_for(&mut self, text: &str) {
        let end = Instant::now() + Duration::from_secs(30);
        while !self.rows().iter().any(|row| row.contains(text)) {
            let left = end.saturating_duration_since(Instant::now());
            match self.output.recv_timeout(left) {
                Ok(bytes) => self.said.extend(bytes),
                Err(_) => panic!("no {text:?} on the screen: {:#?}", self.rows()),
            }
        }
    }

    // Waits for what the program draws next.
    fn hear(&mut self) {
        let bytes = self.output.recv_timeout(Duration::from_secs(30));
        self.said.extend(bytes.expect("the program draws on"));
    }

    // The rows drawn: a cursor moved by `ESC [ row ; column H`, and text. Colours and modes
    // change no text.
    fn rows(&self) -> Vec<String> {
        let mut cells = vec![vec![' '; 80]; 24];
        let (mut y, mut x) = (0, 0);
        let text = String::from_utf8_lossy(&self.said);
        let mut chars = text.chars();
        while let Some(c) = chars.next() {
            if c != '\u{1b}' {
                if let Some(cell) = cells.get_mut(y).and_then(|row| row.get_mut(x)) {
                    *cell = c;
                }
                x += 1;
                continue;
            }
            if chars.next() != Some('[') {
                continue;
            }
            let mut asked = String::new();
            let last = chars.by_ref().find(|c| {
                asked.push(*c);
                c.is_ascii_alphabetic()
            });
            let at: Vec<usize> = (asked.trim_end_matches(char::is_alphabetic).split(';'))
                .filter_map(|n| n.parse().ok())
                .collect();
            match (last, &at[..]) {
                (Some('H'), [row, column]) => (y, x) = (row - 1, column - 1),
                (Some('J'), _) => cells = vec![vec![' '; 80]; 24],
                _ => {}
            }
        }
        cells.iter().map(|row| row.iter().collect()).collect()
    }
}

impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

/// Both longer than the 1,024 bytes the terminal is read in at a time, the second many times.
const LENGTHS: [usize; 2] = [1536, 5000];

/// `ops_`, then `{"k":"xx…"}` in base64, `length` characters in all.
fn token_of(length: usize) -> String {
    let token = format!("ops_eyJrIjoi{}In0=", "eHh4".repeat((length - 16) / 4));
    assert_eq!(token.len(), length);
    token
}

/// The program at its Cloud page, the mark on the row that holds `row` after `downs` Downs.
fn at_the_row(apps: &Apps, downs: usize, row: &str) -> Terminal {
    let mut terminal = Terminal::start(apps);
    terminal.wait_for("tally");
    terminal.type_in(&"\u{1b}[B".repeat(downs));
    terminal.wait_for(row);
    terminal
}

fn revealed(apps: &Apps, token: &Secret) -> String {
    let path = folder(apps).join("revealed");
    token.write_private(&path).unwrap();
    fs::read_to_string(path).unwrap()
}

#[test]
fn a_long_token_pasted_with_a_line_break_at_its_end_is_kept_whole_and_never_drawn() {
    for length in LENGTHS {
        let token = token_of(length);
        let apps = needs_a_token();
        let mut terminal = at_the_row(&apps, 1, ">  └ tally");
        terminal.type_in("\r");
        terminal.wait_for("needs a token");
        terminal.type_in("t");
        terminal.wait_for("Paste the token");

        terminal.type_in(&format!("{token}\r"));

        terminal.wait_for("Load the secrets of tally on orchard from 1Password");
        let tokens = apps.world.op_client().kept_tokens(&orchard_name()).unwrap();
        let kept = revealed(&apps, &tokens[&app("tally")].token);
        assert!(kept == token, "{} of {length} characters", kept.len());
        let piece = &token[..20];
        assert!(!String::from_utf8_lossy(&terminal.said).contains(piece));
        assert!(!apps.every_argument().contains(piece));
        terminal.type_in("\u{1b}");
        terminal.wait_for("kept in 1Password");
        terminal.type_in("q");
        assert!(terminal.child.wait().unwrap().success());
    }
}

#[test]
fn a_long_paste_on_the_cloudflare_page_is_kept_whole() {
    for length in LENGTHS {
        let token = token_of(length);
        let apps = needs_a_token();
        apps.world.set("curl-out.zones-1", ZONES);
        let mut terminal = at_the_row(&apps, 3, "> CLOUDFLARE");
        terminal.type_in("\r");
        terminal.wait_for("Enter continue");

        terminal.type_in(&format!("{token}\r"));

        terminal.wait_for("Kept in 1Password");
        let held = cloudflare::read(&apps.world.op_client()).unwrap().unwrap();
        let kept = revealed(&apps, &held);
        assert!(kept == token, "{} of {length} characters", kept.len());
    }
}

// The program itself: `web` goes public with the keys of its page, and private again.
#[test]
fn an_app_is_switched_to_public_and_back_on_its_page() {
    let apps = web_is(PRIVATE, false);
    let mut terminal = Terminal::start(&apps);
    terminal.wait_for("web");
    terminal.type_in("\u{1b}[B");
    terminal.wait_for(">  └ web");
    terminal.type_in("\r");
    terminal.wait_for("a addresses");
    for (to, said) in [
        (PUBLIC, "Anyone on the Internet can reach web at"),
        (PRIVATE, "web.example.test stops working."),
    ] {
        terminal.type_in("a");
        terminal.wait_for("The addresses of web on orchard:");
        terminal.type_in(" \t");
        terminal.wait_for("> Public");
        if to == PUBLIC {
            terminal.wait_for("[ ]  off");
            while terminal
                .rows()
                .iter()
                .any(|row| row.contains("asking Cloudflare"))
            {
                terminal.hear();
            }
        }
        terminal.type_in(" ");
        terminal.wait_for(if to == PUBLIC {
            "[x]  web.example.test"
        } else {
            "[x]  web.example-tailnet"
        });
        terminal.type_in("\r");
        terminal.wait_for(said);
        terminal.type_in("y");
        terminal.wait_for("Done");
        terminal.wait_for("Enter or q back");
        terminal.type_in("\r");
        terminal.wait_for("private address");
        assert_eq!(apps.web(), web_at(to));
        apps.is_settled(to, "on the page");
    }
}
