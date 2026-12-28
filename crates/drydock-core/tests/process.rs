//! The process helper, through stand-in programs that write down what they were given.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{RECORD, SERIAL, Standins, mac_running};
use drydock_core::error::Error;
use drydock_core::process::{Cmd, Program, Secret};

const TOKEN: &str = "s3cret-value.123";

fn token() -> Secret {
    Secret::token(TOKEN.to_owned()).unwrap()
}

fn env_names(env: &str) -> Vec<&str> {
    // The stand-in's own shell adds these; they are not what the helper passed.
    let shell_added = ["PWD", "OLDPWD", "SHLVL", "_"];
    let mut names: Vec<&str> = env
        .lines()
        .filter_map(|line| line.split_once('=').map(|(name, _)| name))
        .filter(|name| !shell_added.contains(name))
        .collect();
    names.sort_unstable();
    names
}

#[test]
fn a_secret_given_as_stdin_reaches_the_child_as_one_line_on_stdin_and_nowhere_else() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\nd=${0%/*}\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/argv\"\nenv >\"$d/environment\"\ncat >\"$d/stdin\"\n",
    );

    let cmd = Cmd::new(Program::Op).arg("x").stdin_secret(token());
    mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    assert_eq!(standins.recorded("stdin").unwrap(), format!("{TOKEN}\n"));
    assert_eq!(standins.recorded("argv").unwrap(), "x\n");
    assert!(!standins.recorded("environment").unwrap().contains(TOKEN));
}

// The child reads whatever standard input the test process has, so the check runs in a copy of
// this test started with a pipe full of data on its standard input.
#[test]
fn a_child_with_no_stdin_set_reads_nothing() {
    if std::env::var_os("DRYDOCK_TEST_STDIN_CHECK").is_some() {
        let standins = Standins::new();
        let op = standins.script("op", RECORD);
        let output = mac_running("DRYDOCK_OP", op)
            .run(Cmd::new(Program::Op))
            .unwrap();
        assert_eq!(output.status, 0);
        assert_eq!(standins.recorded("stdin").unwrap(), "");
        return;
    }

    let serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut copy = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "a_child_with_no_stdin_set_reads_nothing",
            "--test-threads=1",
        ])
        .env("DRYDOCK_TEST_STDIN_CHECK", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    drop(serial);
    copy.stdin
        .take()
        .unwrap()
        .write_all(b"data that must stay unread\n")
        .unwrap();
    let output = copy.wait_with_output().unwrap();
    let stdout = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{stdout}");
    assert!(stdout.contains("1 passed"), "{stdout}");
}

#[test]
fn the_debug_output_of_a_secret_and_of_a_command_holding_it_hides_the_value() {
    let cmd = Cmd::new(Program::Op).stdin_secret(token());
    let env = Cmd::new(Program::Tofu)
        .env_secret("TF_VAR_example_x", &token())
        .unwrap();

    assert_eq!(format!("{:?}", token()), "Secret(..)");
    assert!(!format!("{cmd:?}").contains(TOKEN));
    assert!(!format!("{env:?}").contains(TOKEN));
}

#[test]
fn a_token_is_accepted_only_when_it_is_one_or_more_characters_of_the_set() {
    let rows = [
        ("every kind of character", "Az09._=+/-", true),
        ("empty", "", false),
        ("a space", "a b", false),
        ("a newline", "a\n", false),
        ("a semicolon", "a;b", false),
        ("a single quote", "a'b", false),
        ("a non-ascii letter", "caf\u{e9}", false),
    ];
    for (case, value, accepted) in rows {
        assert_eq!(Secret::token(value.to_owned()).is_ok(), accepted, "{case}");
    }
}

#[test]
fn a_service_account_token_is_whole_only_when_the_object_in_it_ends() {
    // `{"a":"?>"}` and `{"a":"ÿÿ"}` in base64; four `+` are bytes that are no text.
    let rows = [
        ("whole", "ops_eyJhIjoiPz4ifQ==", true),
        ("without its padding", "ops_eyJhIjoiPz4ifQ", true),
        ("bytes that are no text", "ops_eyJhIjoi++++In0=", false),
        ("the URL alphabet", "ops_eyJhIjoiw7_DvyJ9", true),
        ("the standard alphabet", "ops_eyJhIjoiw7/DvyJ9", true),
        ("cut short", "ops_eyJhIjoiPz4i", false),
        ("only the prefix", "ops_", false),
        ("no prefix", "eyJhIjoiPz4ifQ==", false),
        ("a character outside base64", "ops_eyJhIjoi.z4ifQ==", false),
        ("no object", "ops_MTIz", false),
    ];
    for (case, value, whole) in rows {
        let token = Secret::token(value.to_owned()).unwrap();
        assert_eq!(token.is_whole_service_account_token(), whole, "{case}");
    }
}

#[test]
fn a_private_key_is_not_a_deploy_key_and_the_error_repeats_none_of_it() {
    let private = "-----BEGIN OPENSSH PRIVATE KEY-----\nb3BlbnNzaC1rZXktdjEAAAAABG5vbmU\nQyNTUxOQAAACD\n-----END OPENSSH PRIVATE KEY-----\n";

    let error = Secret::text(private.to_owned())
        .unwrap()
        .deploy_key()
        .unwrap_err();

    for line in private.lines() {
        assert!(!error.message.contains(line), "{line}: {}", error.message);
    }
}

#[test]
fn a_line_read_is_a_token_or_none_for_an_empty_line_and_for_the_end_of_input() {
    let rows = [
        ("a token", "abc.123\n", Some(true)),
        ("a token at the end of input", "abc.123", Some(true)),
        ("an empty line", "\n", None),
        ("the end of input", "", None),
    ];
    for (case, input, expected) in rows {
        let got = Secret::read_line(&mut Cursor::new(input)).unwrap();
        assert_eq!(got.map(|_| true), expected, "{case}");
    }
    assert!(Secret::read_line(&mut Cursor::new("a b\n")).is_err());
}

#[test]
fn a_token_for_any_program_but_op_is_refused() {
    let others = [
        Program::Ssh,
        Program::Nix,
        Program::Curl,
        Program::Cloudflared,
        Program::Tailscale,
        Program::Runuser,
        Program::Systemctl,
        Program::Useradd,
        Program::Usermod,
        Program::Userdel,
        Program::Loginctl,
        Program::SystemdTmpfiles,
        Program::ApparmorParser,
        Program::Id,
        Program::Tofu,
        Program::SshKeygen,
        Program::SshAgent,
        Program::SshAdd,
        Program::Sh,
        Program::Blkid,
        Program::Wipefs,
        Program::MkfsExt4,
        Program::Chattr,
        Program::Findmnt,
        Program::Lsblk,
        Program::Resize2fs,
        Program::Sync,
        Program::Stat,
        Program::Chown,
        Program::Chmod,
        Program::Git,
    ];
    for program in others {
        assert!(Cmd::new(program).op_token(&token()).is_err(), "{program:?}");
    }
    assert!(Cmd::new(Program::Op).op_token(&token()).is_ok());
}

#[test]
fn the_mac_runner_refuses_a_command_with_an_op_token_and_starts_nothing() {
    let standins = Standins::new();
    let op = standins.script("op", RECORD);

    let cmd = Cmd::new(Program::Op).op_token(&token()).unwrap();
    let error = mac_running("DRYDOCK_OP", op).run(cmd).unwrap_err();

    assert_eq!(error.code, 1);
    assert!(!error.message.contains(TOKEN));
    assert!(standins.recorded("argv").is_none());
}

#[test]
fn the_server_runner_gives_the_op_token_to_the_child_environment_only() {
    let standins = Standins::new();
    standins.script("op", RECORD);

    let cmd = Cmd::new(Program::Op)
        .arg("whoami")
        .op_token(&token())
        .unwrap();
    standins.server().run(cmd).unwrap();

    let env = standins.recorded("environment").unwrap();
    assert!(
        env.lines()
            .any(|l| l == format!("OP_SERVICE_ACCOUNT_TOKEN={TOKEN}"))
    );
    assert_eq!(standins.recorded("argv").unwrap(), "whoami\n");
    assert_eq!(standins.recorded("stdin").unwrap(), "");
}

#[test]
fn a_server_child_gets_only_path_home_runtime_dir_and_lang() {
    let standins = Standins::new();
    standins.script("op", RECORD);

    standins.server().run(Cmd::new(Program::Op)).unwrap();

    // The test process itself has CARGO_* variables; none may reach the child.
    let env = standins.recorded("environment").unwrap();
    assert_eq!(env_names(&env), ["HOME", "LANG", "PATH", "XDG_RUNTIME_DIR"]);
    assert!(env.lines().any(|l| l == "HOME=v-HOME"));
}

#[test]
fn a_mac_child_inherits_the_environment() {
    let standins = Standins::new();
    let op = standins.script("op", RECORD);

    mac_running("DRYDOCK_OP", op)
        .run(Cmd::new(Program::Op))
        .unwrap();

    let names: BTreeSet<String> = standins
        .recorded("environment")
        .unwrap()
        .lines()
        .filter_map(|l| l.split_once('=').map(|(name, _)| name.to_owned()))
        .collect();
    assert!(names.contains("CARGO_MANIFEST_DIR"));
}

#[test]
fn a_program_that_cannot_be_started_is_a_failure_naming_it() {
    let _standins = Standins::new();
    let missing = PathBuf::from("/nonexistent/drydock-test/op");

    let error = mac_running("DRYDOCK_OP", missing)
        .run(Cmd::new(Program::Op).stdin_secret(token()))
        .unwrap_err();

    assert_eq!(error, Error::failure("cannot run op"));
}

#[test]
fn a_child_started_with_private_files_runs_under_umask_077_and_gets_all_else_as_it_was() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\nd=${0%/*}\numask >\"$d/umask\"\n: >\"$d/made\"\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/argv\"\nenv >\"$d/environment\"\ncat >\"$d/stdin\"\n",
    );

    let cmd = Cmd::new(Program::Op)
        .arg("x")
        .arg("a b")
        .stdin_secret(token())
        .private_files();
    let output = mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    assert_eq!(output.status, 0);
    assert_eq!(standins.recorded("umask").unwrap(), "0077\n");
    let mode = fs::metadata(standins.dir.join("made"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o600);
    assert_eq!(standins.recorded("argv").unwrap(), "x\na b\n");
    assert_eq!(standins.recorded("stdin").unwrap(), format!("{TOKEN}\n"));
    let environment = standins.recorded("environment").unwrap();
    assert!(environment.contains("CARGO_MANIFEST_DIR"));
    assert!(!environment.contains(TOKEN));
}

#[test]
fn a_program_that_cannot_be_started_under_private_files_is_still_a_failure_naming_it() {
    let _standins = Standins::new();
    let missing = PathBuf::from("/nonexistent/drydock-test/op");

    let error = mac_running("DRYDOCK_OP", missing)
        .run(Cmd::new(Program::Op).private_files())
        .unwrap_err();

    assert_eq!(error, Error::failure("cannot run op"));
}

#[test]
fn run_returns_the_exit_status_and_both_output_streams() {
    let standins = Standins::new();
    let op = standins.script("op", "#!/bin/sh\nprintf out\nprintf err >&2\nexit 3\n");

    let output = mac_running("DRYDOCK_OP", op)
        .run(Cmd::new(Program::Op))
        .unwrap();

    assert_eq!(output.status, 3);
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
}

#[test]
fn a_detached_child_gives_both_streams_from_its_files_and_leaves_none() {
    let standins = Standins::new();
    let tofu = standins.script("tofu", "#!/bin/sh\nprintf out\nprintf err >&2\nexit 3\n");
    let (out, err) = (standins.dir.join("out"), standins.dir.join("err"));

    let output = mac_running("DRYDOCK_TOFU", tofu)
        .run(Cmd::new(Program::Tofu).detached(out.clone(), err.clone()))
        .unwrap();

    assert_eq!(output.status, 3);
    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
    assert!(!out.exists() && !err.exists());
}

#[test]
fn a_detached_child_leads_a_process_group_of_its_own_whether_or_not_the_runner_is_shielded() {
    let standins = Standins::new();
    // `kill -0` of the group `-$$` succeeds only when the child's pid is a group's. No `--`: dash's
    // `kill` takes `-0` as the signal and then reads `--` as a pid.
    let script = "#!/bin/sh\nkill -0 \"-$$\" 2>&1 && echo leads\n";
    let tofu = standins.script("tofu", script);
    let (out, err) = (standins.dir.join("out"), standins.dir.join("err"));

    let output = mac_running("DRYDOCK_TOFU", tofu)
        .run(Cmd::new(Program::Tofu).detached(out, err))
        .unwrap();

    assert_eq!(output.stdout, b"leads\n");
}

#[test]
fn a_detached_child_gets_files_that_hold_nothing_of_an_earlier_run() {
    let standins = Standins::new();
    let tofu = standins.script("tofu", "#!/bin/sh\nprintf out\nprintf err >&2\n");
    let (out, err) = (standins.dir.join("out"), standins.dir.join("err"));
    fs::write(&out, "output of an earlier run that is longer").unwrap();
    fs::write(&err, "errors of an earlier run that are longer").unwrap();

    let output = mac_running("DRYDOCK_TOFU", tofu)
        .run(Cmd::new(Program::Tofu).detached(out, err))
        .unwrap();

    assert_eq!(output.stdout, b"out");
    assert_eq!(output.stderr, b"err");
}

#[test]
fn a_detached_child_that_cannot_be_started_leaves_no_file() {
    let standins = Standins::new();
    let (out, err) = (standins.dir.join("out"), standins.dir.join("err"));

    let error = mac_running(
        "DRYDOCK_TOFU",
        PathBuf::from("/nonexistent/drydock-test/tofu"),
    )
    .run(Cmd::new(Program::Tofu).detached(out.clone(), err.clone()))
    .unwrap_err();

    assert_eq!(error, Error::failure("cannot run tofu"));
    assert!(!out.exists() && !err.exists());
}

// A detached child that says `first`, waits and says `second`, run on a thread; it returns once
// the first word is in its output file.
fn running_detached_child(
    standins: &Standins,
) -> (
    PathBuf,
    PathBuf,
    PathBuf,
    std::thread::JoinHandle<drydock_core::error::Result<drydock_core::process::Output>>,
) {
    let tofu = standins.script("tofu", "#!/bin/sh\nprintf first\nsleep 2\nprintf second\n");
    let (out, err) = (standins.dir.join("out"), standins.dir.join("err"));
    let running = {
        let (tofu, out, err) = (tofu.clone(), out.clone(), err.clone());
        std::thread::spawn(move || {
            mac_running("DRYDOCK_TOFU", tofu).run(Cmd::new(Program::Tofu).detached(out, err))
        })
    };
    while !fs::read(&out).is_ok_and(|said| said == b"first") {
        std::thread::sleep(std::time::Duration::from_millis(20));
    }
    (tofu, out, err, running)
}

#[test]
fn the_files_of_a_detached_child_are_private_to_the_person() {
    let standins = Standins::new();

    let (_, out, err, running) = running_detached_child(&standins);

    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!((mode(&out), mode(&err)), (0o600, 0o600));
    running.join().unwrap().unwrap();
}

#[test]
fn a_detached_child_still_running_keeps_its_files_from_another_run() {
    let standins = Standins::new();
    let (tofu, out, err, running) = running_detached_child(&standins);

    let refused = mac_running("DRYDOCK_TOFU", tofu)
        .run(Cmd::new(Program::Tofu).detached(out.clone(), err))
        .unwrap_err();

    assert_eq!(
        refused,
        Error::failure(format!(
            "a program of an earlier run still holds {}",
            out.display()
        ))
    );
    assert_eq!(running.join().unwrap().unwrap().stdout, b"firstsecond");
}

#[test]
fn a_child_killed_by_a_signal_has_status_minus_one() {
    let standins = Standins::new();
    let op = standins.script("op", "#!/bin/sh\nkill -9 $$\n");

    let output = mac_running("DRYDOCK_OP", op)
        .run(Cmd::new(Program::Op))
        .unwrap();

    assert_eq!(output.status, -1);
}

#[test]
fn a_child_printing_more_than_a_pipe_holds_without_reading_its_stdin_does_not_hang() {
    let standins = Standins::new();
    let body = "#!/bin/sh\ni=0\nwhile [ $i -lt 20000 ]; do\n\
        printf '%s\\n' 0123456789012345678901234567890123456789012345678901234567890123456789\n\
        i=$((i+1))\ndone\n";
    let op = standins.script("op", body);

    let cmd = Cmd::new(Program::Op).stdin_bytes(vec![b'x'; 1 << 20]);
    let output = mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    assert_eq!(output.stdout.len(), 20000 * 71);
}

#[test]
fn run_secret_returns_stdout_without_one_trailing_newline_as_a_secret() {
    let standins = Standins::new();
    let op = standins.script("op", "#!/bin/sh\nprintf 'tok-123\\n\\n'\n");
    let recorder = standins.script("ssh", RECORD);

    let secret = mac_running("DRYDOCK_OP", op)
        .run_secret(Cmd::new(Program::Op))
        .unwrap();
    // The value is readable only by handing it to a child.
    let cmd = Cmd::new(Program::Ssh).stdin_secret(secret);
    mac_running("DRYDOCK_SSH", recorder).run(cmd).unwrap();

    assert_eq!(standins.recorded("stdin").unwrap(), "tok-123");
}

#[test]
fn run_secret_of_a_failing_program_names_it_and_its_status_but_not_its_stdout() {
    let standins = Standins::new();
    let op = standins.script("op", "#!/bin/sh\nprintf leaked-value\nexit 4\n");

    let error = mac_running("DRYDOCK_OP", op)
        .run_secret(Cmd::new(Program::Op))
        .unwrap_err();

    assert_eq!(error, Error::failure("op exited with status 4"));
}

#[test]
fn run_secret_of_empty_output_is_an_error() {
    let standins = Standins::new();
    for (case, body) in [
        ("nothing", "#!/bin/sh\n"),
        ("one newline", "#!/bin/sh\necho\n"),
    ] {
        let op = standins.script("op", body);

        let result = mac_running("DRYDOCK_OP", op).run_secret(Cmd::new(Program::Op));

        assert!(result.is_err(), "{case}");
    }
}
