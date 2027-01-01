//! Signing in when `op` says that nobody is signed in: once, then the refused call once more.

mod common;
mod screen_rig;
mod support;
mod terminal;

use std::fs;
use std::os::unix::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::Duration;

use common::{FakeOp, NO_WAIT, wait};
use drydock::op::sign_in::attended;
use drydock::op::{Field, OpClient};
use drydock::screen::{Door, HeldItem, Screen, SignInRequest, Step, unlock_action};
use drydock_core::error::Error;
use ratatui::Terminal;
use ratatui::backend::TestBackend;
use screen_rig::memory_store;
use support::mac_with;
use terminal::Terminal as Window;

// Signed in while `session` is there. `how` says what `signin` does: `ok` signs in, `refused`
// fails, `nothing` ends with 0 and signs nobody in, `hang` never ends, and `unseen` is `op` 2.43.0
// when it does not see the app's integration: on a terminal it stops with a sentence, else it
// prints a token. Any other call fails with
// the words in `words` while signed out, and is answered by `answer` once signed in. With
// `together`, a refused call waits for a second one before it answers.
const OP: &str = r#"#!/bin/sh
d=${0%/*}
printf '%s\n' "$1 $2" >>"$d/log"
if [ "$1" = signin ]; then
  if [ "$(cat "$d/how")" = unseen ]; then
    [ -t 1 ] || { echo 'export OP_SESSION_x="the-token"'; exit 0; }
    echo "[ERROR] Output of 'op signin' is meant to be executed by your terminal." >&2
    exit 1
  fi
  cat >"$d/signin-stdin"
  case $(cat "$d/how") in
    ok) : >"$d/session"; echo 'export OP_SESSION_x="the-token"'; echo 'Which account?' >&2 ;;
    refused) echo '[ERROR] authorization prompt dismissed, please try again' >&2; exit 1 ;;
    hang) exec sleep 30 ;;
  esac
  exit 0
fi
if [ ! -e "$d/session" ]; then
  if [ -e "$d/together" ]; then
    : >"$d/refused.$$"
    while [ "$(ls "$d" | grep -c '^refused\.')" -lt 2 ]; do sleep 0.02; done
  fi
  cat "$d/words" >&2
  exit 1
fi
cat "$d/answer"
"#;

const NOT_CURRENTLY: &str =
    "[ERROR] You are not currently signed in. Please run `op signin --help` for instructions\n";
const NOT_SIGNED_IN: &str = "[ERROR] account is not signed in\n";

struct Op(FakeOp);

impl Op {
    fn new(how: &str, words: &str) -> Op {
        let fake = FakeOp::new(&[("", "", 0)]);
        fake.script("op", OP);
        let op = Op(fake);
        op.set("how", how);
        op.set("words", words);
        op.set("answer", "[]");
        op
    }

    fn set(&self, file: &str, text: &str) {
        fs::write(self.0.path().with_file_name(file), text).unwrap();
    }

    fn end_the_approval(&self) {
        fs::remove_file(self.0.path().with_file_name("session")).unwrap();
    }

    fn calls(&self) -> Vec<String> {
        let log = self.0.recorded("log").unwrap_or_default();
        log.lines().map(str::to_owned).collect()
    }

    fn signins(&self) -> usize {
        self.calls()
            .iter()
            .filter(|c| c.starts_with("signin"))
            .count()
    }
}

#[test]
fn a_call_refused_for_want_of_a_sign_in_is_made_again_after_one() {
    for words in [NOT_CURRENTLY, NOT_SIGNED_IN] {
        let op = Op::new("ok", words);
        let client = op.0.child();

        assert!(client.items("drydock").unwrap().is_empty(), "{words}");

        assert_eq!(op.calls(), ["item list", "signin ", "item list"], "{words}");
    }
}

#[test]
fn an_approval_that_ends_while_drydock_is_open_is_signed_in_for_again() {
    let op = Op::new("ok", NOT_CURRENTLY);
    let client = op.0.child();
    client.items("drydock").unwrap();
    op.end_the_approval();

    client.items("drydock").unwrap();

    assert_eq!(op.signins(), 2);
}

#[test]
fn a_sign_in_that_does_not_do_it_says_which_failure_it_was_and_what_op_said_after_one_attempt() {
    let refused = "op signin failed ([ERROR] authorization prompt dismissed, please try again).";
    let nothing = "op signin ended well, but op still refuses ([ERROR] You are not currently \
                   signed in. Please run `op signin --help` for instructions).";
    // (how signin behaves, how often the call is made, what the error says of it)
    for (how, calls, said) in [("refused", 1, refused), ("nothing", 2, nothing)] {
        let op = Op::new(how, NOT_CURRENTLY);

        let error = op.0.child().items("drydock").unwrap_err();

        for part in [
            said,
            "Integrate with 1Password CLI",
            "restart the app",
            "Data shared by 1Password",
            "run op signin in a new terminal window",
        ] {
            assert!(error.message.contains(part), "{how}: {}", error.message);
        }
        assert_eq!(op.signins(), 1, "{how}");
        assert_eq!(op.calls().len() - 1, calls, "{how}");
    }
}

#[test]
fn a_refusal_drydock_does_not_know_signs_nobody_in() {
    let op = Op::new("ok", "[ERROR] something new\n");

    let error = op.0.child().items("drydock").unwrap_err();

    assert_eq!(error.message, "op item list failed: [ERROR] something new");
    assert_eq!(op.calls(), ["item list"]);
}

#[test]
fn a_call_that_changes_something_is_made_again_only_after_a_signed_out_refusal() {
    let fields = [Field {
        label: "a",
        value: None,
    }];
    for (words, calls) in [(NOT_CURRENTLY, 3), ("[ERROR] something new\n", 1)] {
        let op = Op::new("ok", words);

        let _ = op.0.child().create_item("drydock", "one", &fields);

        assert_eq!(op.calls().len(), calls, "{words}");
    }
}

#[test]
fn an_unattended_sign_in_gets_no_input_and_is_ended_when_its_time_is_up() {
    let op = Op::new("hang", NOT_CURRENTLY);
    let client = op.0.client(wait(200, 0), &[]);

    let error = client.items("drydock").unwrap_err();

    assert!(
        error.message.contains("did not finish in time"),
        "{}",
        error.message
    );
    assert_eq!(op.0.recorded("signin-stdin").as_deref(), Some(""));
}

// `attended` gives `op` this process's standard input and error, so it runs in a child of this
// test binary, whose output the test reads. Only that child does anything here.
#[test]
fn the_child_that_signs_in() {
    let Ok(program) = std::env::var("DRYDOCK_SIGN_IN_CHILD") else {
        return;
    };
    let runner = mac_with(vec![("DRYDOCK_OP", program.into())]);

    if let Err(error) = attended(&runner) {
        println!("failed: {}", error.message);
    }
}

fn sign_in_child(op: &Op) -> std::process::Output {
    Command::new(std::env::current_exe().unwrap())
        .args(["--exact", "the_child_that_signs_in", "--nocapture"])
        .env("DRYDOCK_SIGN_IN_CHILD", op.0.path())
        .process_group(0)
        .stdin(Stdio::null())
        .output()
        .unwrap()
}

#[test]
fn a_sign_in_refused_on_the_terminal_ends_in_the_sentence() {
    let op = Op::new("refused", NOT_CURRENTLY);

    let out = sign_in_child(&op);

    let said = String::from_utf8_lossy(&out.stdout);
    assert!(said.contains("op signin failed."), "{said}");
}

#[test]
fn on_a_terminal_op_is_heard_on_standard_error_and_a_token_it_prints_goes_nowhere() {
    let op = Op::new("ok", NOT_CURRENTLY);
    let out = sign_in_child(&op);

    assert!(out.status.success());
    assert!(String::from_utf8_lossy(&out.stderr).contains("Which account?"));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("the-token"));
    assert!(!String::from_utf8_lossy(&out.stderr).contains("the-token"));
    assert!(!String::from_utf8_lossy(&out.stdout).contains("failed:"));
}

// Answers each request as the screen's loop does, with `signed_in` standing for what the
// terminal gave, and counts them until every worker is done.
fn serve(
    requests: &Receiver<SignInRequest>,
    workers: &[thread::ScopedJoinHandle<'_, ()>],
    mut signed_in: impl FnMut() -> drydock_core::error::Result<()>,
) -> usize {
    let mut asked = 0;
    while !workers.iter().all(|worker| worker.is_finished()) {
        if let Ok(request) = requests.recv_timeout(Duration::from_millis(20)) {
            asked += 1;
            request.answer(signed_in());
        }
    }
    asked
}

fn client_through(door: &Door, program: std::path::PathBuf) -> OpClient {
    let runner = mac_with(vec![("DRYDOCK_OP", program)]);
    OpClient::new(runner, NO_WAIT, |_| None).with_sign_in(door.sign_in())
}

#[test]
fn calls_refused_at_the_same_time_share_one_sign_in_whether_or_not_it_works() {
    for works in [true, false] {
        let op = Op::new("ok", NOT_CURRENTLY);
        op.set("together", "");
        let (door, requests) = Door::new();
        let session = op.0.path().with_file_name("session");

        let (asked, worked) = thread::scope(|scope| {
            let (results, done) = std::sync::mpsc::channel();
            let workers: Vec<_> = (0..2)
                .map(|_| {
                    let (door, program, results) = (door.clone(), op.0.path(), results.clone());
                    scope.spawn(move || {
                        let listed = client_through(&door, program).items("drydock");
                        results.send(listed.is_ok()).unwrap();
                    })
                })
                .collect();
            let asked = serve(&requests, &workers, || {
                if works {
                    fs::write(&session, "").unwrap();
                    Ok(())
                } else {
                    Err(Error::failure("refused"))
                }
            });
            (asked, done.try_iter().collect::<Vec<_>>())
        });

        assert_eq!(asked, 1, "{works}");
        assert_eq!(worked, [works, works]);
    }
}

#[test]
fn a_worker_that_waits_for_a_sign_in_is_released_when_the_screen_closes() {
    let op = Op::new("ok", NOT_CURRENTLY);
    let (door, requests) = Door::new();
    let program = op.0.path();
    let worker = thread::spawn(move || client_through(&door, program).items("drydock").is_err());
    let waiting = requests.recv().unwrap();

    drop(requests);
    drop(waiting);

    assert!(worker.join().unwrap());
}

// The page as it is drawn, its rows joined by spaces so that a wrapped sentence reads as one.
fn drawn(screen: &Screen) -> String {
    let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
    terminal.draw(|frame| screen.draw(frame)).unwrap();
    let cells = terminal.backend().buffer().content();
    let rows: Vec<String> = cells
        .chunks(80)
        .map(|row| row.iter().map(|cell| cell.symbol()).collect::<String>())
        .map(|row| row.trim().to_owned())
        .collect();
    rows.join(" ")
}

#[test]
fn the_unlock_page_ends_in_home_after_a_sign_in_and_in_the_sentence_with_r_after_a_failed_one() {
    // A sign-in that works, and one that ends well and signs nobody in.
    for works in [true, false] {
        let op = Op::new("ok", NOT_CURRENTLY);
        op.set(
            "answer",
            r#"{"fields": [{"label": "private key", "value": "k"}, {"label": "public key", "value": "k"}]}"#,
        );
        let (door, requests) = Door::new();
        let session = op.0.path().with_file_name("session");
        let mut screen = Screen::new(Default::default());
        let mut sent = Vec::new();

        thread::scope(|scope| {
            let (door, program, sent) = (door.clone(), op.0.path(), &mut sent);
            let worker = scope.spawn(move || {
                let client = client_through(&door, program);
                let store = memory_store(&[]);
                unlock_action(&client, &store, &HeldItem::default(), None, &mut |msg| {
                    sent.push(msg)
                });
            });
            serve(&requests, &[worker], || {
                if works {
                    fs::write(&session, "").unwrap();
                }
                Ok(())
            });
        });
        sent.into_iter().for_each(|msg| screen.on(msg));

        let page = drawn(&screen);
        assert_eq!(page.contains("Unlocking"), !works, "{page}");
        assert!(page.contains("[Cloud]"), "{page}");
        assert!(page.contains("q quit"), "{page}");
        for part in [
            "op signin ended well, but op still refuses",
            "run op signin in a new terminal window",
            "r try again",
        ] {
            assert_eq!(page.contains(part), !works, "{part}: {page}");
        }
        let retried = screen.key(crossterm::event::KeyCode::Char('r').into());
        assert_eq!(matches!(retried, Step::Retry), !works);
    }
}

// The program itself: `op` stops there only because its standard output is the terminal.
#[test]
fn what_op_said_stays_on_the_terminal_until_enter_or_ctrl_c_and_then_the_page_says_it_failed() {
    for key in ["\r", "\u{3}"] {
        let op = Op::new("unseen", NOT_CURRENTLY);
        let program = op.0.path();
        let home = program.parent().unwrap();
        let mut window = Window::start(home, &[("DRYDOCK_OP", program.clone())]);

        window.wait_for_plain("press Enter to go back");
        let said = String::from_utf8_lossy(&window.said).into_owned();
        assert!(said.contains("is meant to be executed by your terminal"));
        assert!(!said.contains("op signin failed."), "{said}");

        window.type_in(key);
        window.wait_for("op signin failed.");
        window.wait_for("r try again");
        window.type_in("q");
        assert!(window.child.wait().unwrap().success());
        assert_eq!(op.signins(), 1);
    }
}
