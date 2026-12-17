//! The process helper, through stand-in programs that write down what they were given.

mod common;

use std::collections::BTreeSet;
use std::ffi::OsString;
use std::fs;
use std::io::{Cursor, Write};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use common::{RECORD, SERIAL, Standins, mac_running};
use drydock_core::error::Error;
use drydock_core::paths::STAGE_SCRIPT;
use drydock_core::process::{
    Cmd, INPUT_FILE, Program, RemoteCmd, Runner, Secret, SshTarget, secret_names_cmd, server_path,
    ssh,
};
use drydock_core::types::{
    AdminUser, AppName, CloudflareHash, CommitSha, HostAddress, WorkspaceLabel,
};

const TOKEN: &str = "s3cret-value.123";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn token() -> Secret {
    Secret::token(TOKEN.to_owned()).unwrap()
}

fn commit() -> CommitSha {
    CommitSha::try_from(SHA.to_owned()).unwrap()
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

#[test]
fn a_secret_given_as_a_file_reaches_the_child_at_its_path_byte_for_byte_and_stdin_stays_empty() {
    let standins = Standins::new();
    let op = standins.script(
        "op",
        "#!/bin/sh\nd=${0%/*}\nfor a in \"$@\"; do printf '%s\\n' \"$a\"; done >\"$d/argv\"\ncat >\"$d/stdin\"\ncat \"$1\" >\"$d/file\"\n",
    );
    let state = "{\"serial\": 1}\n\n  no newline at the end";

    let cmd = Cmd::new(Program::Op)
        .arg(INPUT_FILE)
        .input_file(&Secret::text(state.to_owned()).unwrap());
    mac_running("DRYDOCK_OP", op).run(cmd).unwrap();

    assert_eq!(standins.recorded("file").unwrap(), state);
    assert_eq!(standins.recorded("stdin").unwrap(), "");
    assert_eq!(
        standins.recorded("argv").unwrap(),
        format!("{INPUT_FILE}\n")
    );
}

#[test]
fn the_server_runner_refuses_a_command_with_an_input_file() {
    let cmd = Cmd::new(Program::Op).input_file(&token());

    let refused = Runner::server().run(cmd).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "an input file is only given on the Mac"
    );
}

#[test]
fn a_program_that_cannot_be_started_with_an_input_file_is_a_failure_naming_it() {
    let runner = mac_running("DRYDOCK_OP", PathBuf::from("/nonexistent/drydock-test/op"));

    let refused = runner
        .run(Cmd::new(Program::Op).input_file(&token()))
        .unwrap_err();

    assert_eq!(refused, Error::failure("cannot run op"));
}

#[test]
fn a_held_program_is_refused_an_input_file_it_could_not_read() {
    let standins = Standins::new();
    let op = standins.script("op", RECORD);

    let refused = mac_running("DRYDOCK_OP", op)
        .hold(Cmd::new(Program::Op).input_file(&token()))
        .err()
        .unwrap();

    assert_eq!(refused.to_string(), "a held program takes no input file");
    assert_eq!(standins.recorded("argv"), None);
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
    let missing = PathBuf::from("/nonexistent/drydock-test/op");

    let error = mac_running("DRYDOCK_OP", missing)
        .run(Cmd::new(Program::Op).stdin_secret(token()))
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

#[test]
fn ssh_runs_the_remote_text_as_one_argument_after_the_fixed_options() {
    let standins = Standins::new();
    let script = standins.script("ssh", RECORD);
    let target = SshTarget {
        admin: AdminUser::try_from("admin".to_owned()).unwrap(),
        host: HostAddress::try_from("srv-one.example.test".to_owned()).unwrap(),
    };

    let cmd = ssh(&target, &RemoteCmd::literal("deploy").arg(&commit()));
    mac_running("DRYDOCK_SSH", script).run(cmd).unwrap();

    let expected = format!(
        "-T\n-o\nBatchMode=yes\n-o\nConnectTimeout=15\n--\nadmin@srv-one.example.test\ndeploy {SHA}\n"
    );
    assert_eq!(standins.recorded("argv").unwrap(), expected);
}

#[test]
fn the_stage_script_has_no_single_quote_so_the_remote_shell_cannot_cut_it() {
    assert!(!STAGE_SCRIPT.contains('\''));
}

#[test]
fn the_account_service_and_key_programs_run_under_their_own_name_and_variable() {
    let rows = [
        (Program::Useradd, "useradd", "DRYDOCK_USERADD"),
        (Program::Usermod, "usermod", "DRYDOCK_USERMOD"),
        (Program::Userdel, "userdel", "DRYDOCK_USERDEL"),
        (Program::Loginctl, "loginctl", "DRYDOCK_LOGINCTL"),
        (
            Program::SystemdTmpfiles,
            "systemd-tmpfiles",
            "DRYDOCK_SYSTEMD_TMPFILES",
        ),
        (Program::Id, "id", "DRYDOCK_ID"),
        (Program::SshKeygen, "ssh-keygen", "DRYDOCK_SSH_KEYGEN"),
        (Program::SshAgent, "ssh-agent", "DRYDOCK_SSH_AGENT"),
        (Program::SshAdd, "ssh-add", "DRYDOCK_SSH_ADD"),
        (
            Program::ApparmorParser,
            "apparmor_parser",
            "DRYDOCK_APPARMOR_PARSER",
        ),
    ];
    for (program, name, var) in rows {
        assert_eq!((program.name(), program.env_var()), (name, var));
    }
}

#[test]
fn an_app_name_and_a_cloudflare_hash_are_appended_to_a_remote_command_as_they_are() {
    let app = AppName::try_from("alpha-1".to_owned()).unwrap();
    let hash = CloudflareHash::try_from(format!("sha256:{}", "ab".repeat(32))).unwrap();

    let cmd = RemoteCmd::literal("purge").arg(&app).arg(&hash);

    assert_eq!(
        cmd.as_str(),
        format!("purge alpha-1 sha256:{}", "ab".repeat(32))
    );
}

#[test]
fn the_secret_names_of_an_app_are_cut_on_the_server_and_no_value_is_printed() {
    let app = AppName::try_from("tally".to_owned()).unwrap();

    let text = secret_names_cmd(&app).as_str().to_owned();

    assert_eq!(
        text,
        r#"sudo sh -c 'f=/run/drydock/secrets/app-$1/secrets.env; if test -e "$f"; then sed -n "s/=.*//p" "$f"; fi' sh tally"#
    );
    // The same text over a file of values in a folder of the test's own.
    let standins = Standins::new();
    fs::write(
        standins.dir.join("secrets.env"),
        "API_KEY=VALUE-123\nDATABASE_URL=postgres://a=b\n",
    )
    .unwrap();
    let script = text.strip_prefix("sudo ").unwrap().replace(
        "/run/drydock/secrets/app-$1",
        &standins.dir.display().to_string(),
    );
    let out = std::process::Command::new("sh")
        .arg("-c")
        .arg(script)
        .output()
        .unwrap();
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "API_KEY\nDATABASE_URL\n"
    );
}

#[test]
fn a_secret_is_written_to_a_private_file_in_a_private_folder_leaving_nothing_else() {
    let standins = Standins::new();
    let path = standins.dir.join("config/drydock/tunnel-token");

    token().write_private(&path).unwrap();

    let mode = |p: &std::path::Path| fs::metadata(p).unwrap().permissions().mode() & 0o777;
    assert_eq!(fs::read_to_string(&path).unwrap(), TOKEN);
    assert_eq!((mode(&path), mode(path.parent().unwrap())), (0o600, 0o700));
    let names: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .map(|e| e.unwrap().file_name())
        .collect();
    assert_eq!(names, ["tunnel-token"]);
}

#[test]
fn writing_a_secret_over_a_file_or_a_link_replaces_the_path_and_leaves_what_the_link_pointed_at() {
    for case in ["a file", "a link to a file elsewhere"] {
        let standins = Standins::new();
        let elsewhere = standins.dir.join("elsewhere");
        let path = standins.dir.join("token");
        fs::write(&elsewhere, "old").unwrap();
        if case == "a file" {
            fs::write(&path, "old").unwrap();
        } else {
            std::os::unix::fs::symlink(&elsewhere, &path).unwrap();
        }

        token().write_private(&path).unwrap();

        assert_eq!(fs::read_to_string(&path).unwrap(), TOKEN, "{case}");
        assert!(!fs::symlink_metadata(&path).unwrap().is_symlink(), "{case}");
        assert_eq!(fs::read_to_string(&elsewhere).unwrap(), "old", "{case}");
    }
}

#[test]
fn a_secret_that_cannot_be_written_fails_naming_the_path_and_not_the_value() {
    let standins = Standins::new();
    let blocker = standins.dir.join("file");
    fs::write(&blocker, "").unwrap();
    let path = blocker.join("token");

    let error = token().write_private(&path).unwrap_err();

    assert!(error.message.contains(path.to_str().unwrap()), "{error}");
    assert!(!error.message.contains(TOKEN));
}

#[test]
fn the_authorization_header_of_a_token_reaches_a_child_on_stdin_as_one_line() {
    let standins = Standins::new();
    let curl = standins.script("curl", "#!/bin/sh\ncat >\"${0%/*}/stdin\"\n");

    let cmd = Cmd::new(Program::Curl).stdin_secret(token().header());
    mac_running("DRYDOCK_CURL", curl).run(cmd).unwrap();

    assert_eq!(
        standins.recorded("stdin").unwrap(),
        format!("Authorization: Bearer {TOKEN}\n")
    );
}

// A stand-in curl that answers with `body` and exits with `status`.
fn answering(standins: &Standins, body: &str, status: i32) -> Runner {
    let script = format!("#!/bin/sh\nprintf '%s' '{body}'\nexit {status}\n");
    mac_running("DRYDOCK_CURL", standins.script("curl", &script))
}

#[test]
fn a_string_field_of_a_json_answer_is_returned_as_a_secret() {
    let standins = Standins::new();
    let runner = answering(&standins, r#"{"success":true,"result":"tok.en=="}"#, 0);
    let recorder = standins.script("ssh", RECORD);

    let secret = runner
        .run_secret_field(Cmd::new(Program::Curl), "result")
        .unwrap();
    mac_running("DRYDOCK_SSH", recorder)
        .run(Cmd::new(Program::Ssh).stdin_secret(secret))
        .unwrap();

    assert_eq!(standins.recorded("stdin").unwrap(), "tok.en==");
}

#[test]
fn an_answer_without_a_usable_field_is_an_error_that_never_repeats_the_answer() {
    let rows = [
        ("a failing program", r#"{"result":"leak"}"#, 4),
        ("not json", "leak", 0),
        ("no such field", r#"{"other":"leak"}"#, 0),
        ("a field that is not a string", r#"{"result":["leak"]}"#, 0),
        ("an empty string", r#"{"result":"","x":"leak"}"#, 0),
        ("a string that is not a token", r#"{"result":"le ak"}"#, 0),
    ];
    for (case, body, status) in rows {
        let standins = Standins::new();

        let error = answering(&standins, body, status)
            .run_secret_field(Cmd::new(Program::Curl), "result")
            .unwrap_err();

        assert_eq!(error.code, 1, "{case}");
        assert!(!error.message.contains("leak"), "{case}: {error}");
        assert!(error.message.contains("curl"), "{case}: {error}");
    }
}

#[test]
fn tofu_is_a_program_of_the_closed_list_with_its_own_variable() {
    assert_eq!(Program::Tofu.name(), "tofu");
    assert_eq!(Program::Tofu.env_var(), "DRYDOCK_TOFU");
}

#[test]
fn the_mac_runner_names_a_program_by_its_variable_and_otherwise_by_its_name() {
    let rows = [
        ("a variable", Some("/x/tofu"), "/x/tofu"),
        ("an empty variable", Some(""), "tofu"),
        ("no variable", None, "tofu"),
    ];
    for (case, value, want) in rows {
        let runner = Runner::mac_with(move |name| {
            (name == "DRYDOCK_TOFU")
                .then(|| value.map(OsString::from))
                .flatten()
        });

        assert_eq!(
            runner.program(Program::Tofu),
            OsString::from(want),
            "{case}"
        );
    }
    assert_eq!(
        Runner::server().program(Program::Tofu),
        OsString::from("tofu")
    );
}

fn label(text: &str) -> WorkspaceLabel {
    WorkspaceLabel::try_from(text.to_owned()).unwrap()
}

#[test]
fn a_command_with_a_workspace_gives_it_to_the_mac_child_and_only_that_child() {
    let standins = Standins::new();
    let op = standins.script("op", RECORD);
    let runner = mac_running("DRYDOCK_OP", op);

    // A label no shell holds, so a `TF_WORKSPACE` of the developer's own cannot hide a leak.
    runner
        .run(Cmd::new(Program::Op).workspace(&label("drydock-test-label")))
        .unwrap();
    let with = standins.recorded("environment").unwrap();
    runner.run(Cmd::new(Program::Op)).unwrap();
    let without = standins.recorded("environment").unwrap();

    assert!(with.lines().any(|l| l == "TF_WORKSPACE=drydock-test-label"));
    assert!(
        !without
            .lines()
            .any(|l| l == "TF_WORKSPACE=drydock-test-label")
    );
}

#[test]
fn the_server_runner_refuses_a_workspace_and_starts_nothing() {
    let standins = Standins::new();
    standins.script("op", RECORD);

    let error = standins
        .server()
        .run(Cmd::new(Program::Op).workspace(&label("s1")))
        .unwrap_err();

    assert_eq!(
        error,
        Error::failure("the workspace is only given to tofu on the Mac")
    );
    assert!(standins.recorded("argv").is_none());
}

#[test]
fn the_server_finds_nix_after_the_programs_of_the_system_whatever_path_sudo_leaves() {
    let rows = [
        (
            Some("/usr/bin:/bin"),
            "/usr/bin:/bin:/nix/var/nix/profiles/default/bin",
        ),
        (Some(""), "/nix/var/nix/profiles/default/bin"),
        (None, "/nix/var/nix/profiles/default/bin"),
    ];

    for (path, want) in rows {
        assert_eq!(server_path(path.map(OsString::from)), OsString::from(want));
    }
}

#[test]
fn a_server_child_gets_the_path_given_with_nix_after_it() {
    let standins = Standins::new();
    standins.script("systemctl", "#!/bin/sh\nprintf 'PATH=%s\\n' \"$PATH\"\n");
    let runner = standins.server();

    let out = runner.run(Cmd::new(Program::Systemctl)).unwrap();

    let want = format!(
        "PATH={}:/nix/var/nix/profiles/default/bin\n",
        standins.dir.display()
    );
    assert_eq!(String::from_utf8(out.stdout).unwrap(), want);
}

#[test]
fn one_secret_can_be_given_on_standard_input_again_and_again() {
    let standins = Standins::new();
    let tofu = standins.script("tofu", RECORD);
    let runner = mac_running("DRYDOCK_TOFU", tofu);
    let secret = Secret::token("TOKEN-1ABC".to_owned()).unwrap();

    for _ in 0..2 {
        runner
            .run(Cmd::new(Program::Tofu).stdin_secret_ref(&secret))
            .unwrap();
        assert_eq!(standins.recorded("stdin").unwrap(), "TOKEN-1ABC");
    }
}

#[test]
fn an_attached_program_returns_its_exit_status() {
    let standins = Standins::new();
    let sh = standins.script("sh", "#!/bin/sh\ntouch \"${0%/*}/ran\"\nexit 3\n");

    let status = mac_running("DRYDOCK_SH", sh)
        .run_attached(Cmd::new(Program::Sh))
        .unwrap();

    assert_eq!(status, 3);
    assert!(standins.recorded("ran").is_some());
}

#[test]
fn an_attached_program_that_cannot_start_or_is_given_input_or_a_token_is_refused() {
    let standins = Standins::new();
    let sh = standins.script("sh", "#!/bin/sh\ntouch \"${0%/*}/ran\"\n");
    standins.script("op", RECORD);

    let missing = mac_running("DRYDOCK_SH", standins.dir.join("no-such-sh"))
        .run_attached(Cmd::new(Program::Sh))
        .unwrap_err();
    let with_input = mac_running("DRYDOCK_SH", sh)
        .run_attached(Cmd::new(Program::Sh).stdin_bytes(vec![1]))
        .unwrap_err();
    let with_token = standins
        .server()
        .run_attached(Cmd::new(Program::Op).op_token(&token()).unwrap())
        .unwrap_err();

    assert_eq!(missing.message, "cannot run sh");
    assert_eq!(
        with_input.message,
        "an attached program takes no standard input"
    );
    assert_eq!(with_token.message, with_input.message);
    assert!(standins.recorded("ran").is_none());
    assert!(standins.recorded("argv").is_none());
}

#[test]
fn a_child_runs_in_the_folder_it_was_given_on_either_side() {
    let standins = Standins::new();
    let tofu = standins.script("tofu", "#!/bin/sh\npwd -P\n");
    let work = standins.dir.join("work");
    fs::create_dir(&work).unwrap();
    let want = fs::canonicalize(&work).unwrap();

    for (side, runner) in [
        ("Mac", mac_running("DRYDOCK_TOFU", tofu)),
        ("server", standins.server()),
    ] {
        let out = runner
            .run(Cmd::new(Program::Tofu).current_dir(&work))
            .unwrap();

        assert_eq!(
            String::from_utf8(out.stdout).unwrap().trim(),
            want.to_str().unwrap(),
            "{side}"
        );
    }
}

#[test]
fn a_tofu_child_gets_its_environment_secrets_and_no_argument_or_input_holds_them() {
    let standins = Standins::new();
    let tofu = standins.script("tofu", RECORD);
    let cmd = Cmd::new(Program::Tofu)
        .arg("plan")
        .env_secret("TF_VAR_drydock_test_secret", &token())
        .unwrap()
        .env_secret("VULTR_DRYDOCK_TEST_KEY", &token())
        .unwrap()
        .env_secret("CLOUDFLARE_DRYDOCK_TEST_KEY", &token())
        .unwrap();

    mac_running("DRYDOCK_TOFU", tofu).run(cmd).unwrap();

    let env = standins.recorded("environment").unwrap();
    assert!(
        env.lines()
            .any(|l| l == format!("TF_VAR_drydock_test_secret={TOKEN}"))
    );
    assert!(
        env.lines()
            .any(|l| l == format!("VULTR_DRYDOCK_TEST_KEY={TOKEN}"))
    );
    assert!(
        env.lines()
            .any(|l| l == format!("CLOUDFLARE_DRYDOCK_TEST_KEY={TOKEN}"))
    );
    assert_eq!(standins.recorded("argv").unwrap(), "plan\n");
    assert_eq!(standins.recorded("stdin").unwrap(), "");
}

#[test]
fn an_agent_child_gets_its_socket_and_no_other_program_takes_it() {
    let standins = Standins::new();
    let add = standins.script("ssh-add", RECORD);
    let cmd = Cmd::new(Program::SshAdd)
        .agent(Path::new("/tmp/drydock-agent/a"))
        .unwrap();

    mac_running("DRYDOCK_SSH_ADD", add).run(cmd).unwrap();

    let env = standins.recorded("environment").unwrap();
    assert!(
        env.lines()
            .any(|l| l == "SSH_AUTH_SOCK=/tmp/drydock-agent/a")
    );
    for program in [Program::Ssh, Program::SshAgent] {
        let refused = Cmd::new(program)
            .agent(Path::new("/tmp/drydock-agent/a"))
            .unwrap_err();
        assert!(refused.message.ends_with("does not take an agent"));
    }
}

#[test]
fn an_environment_secret_is_refused_for_another_name_or_program_and_the_error_never_holds_the_value()
 {
    let rows = [
        ("a name outside the given prefixes", Program::Tofu, "PATH"),
        ("a name that steers tofu", Program::Tofu, "TF_CLI_ARGS"),
        (
            "a name that would end the assignment",
            Program::Tofu,
            "VULTR_A=B",
        ),
        ("another program", Program::Op, "TF_VAR_x"),
    ];

    for (case, program, name) in rows {
        let error = Cmd::new(program).env_secret(name, &token()).unwrap_err();

        assert_eq!(error.code, 1, "{case}");
        assert!(error.message.contains(name), "{case}: {}", error.message);
        assert!(!error.message.contains(TOKEN), "{case}");
    }
}

#[test]
fn the_server_runner_refuses_an_environment_secret_and_starts_nothing() {
    let standins = Standins::new();
    standins.script("tofu", RECORD);

    let cmd = Cmd::new(Program::Tofu)
        .env_secret("TF_VAR_x", &token())
        .unwrap();
    let error = standins.server().run(cmd).unwrap_err();

    assert_eq!(error.code, 1);
    assert!(!error.message.contains(TOKEN));
    assert!(standins.recorded("argv").is_none());
}

// The environment is the test process's own, so the check runs in a copy of this test started
// with the names set.
const TOFU_AMBIENT: [&str; 5] = [
    "TF_CLI_ARGS",
    "TF_DATA_DIR",
    "VULTR_API_KEY",
    "TAILSCALE_OAUTH_CLIENT_ID",
    "CLOUDFLARE_API_TOKEN",
];

#[test]
fn a_tofu_child_inherits_no_tf_or_vendor_variable_of_the_shell_but_an_op_child_does() {
    if std::env::var_os("DRYDOCK_TEST_TOFU_ENV_CHECK").is_some() {
        let standins = Standins::new();
        let pattern = TOFU_AMBIENT.join("|");
        let script = format!("#!/bin/sh\nenv | grep -E '^({pattern})=' | cut -d= -f1\n");
        let tofu = standins.script("tofu", &script);
        let op = standins.script("op", &script);

        let from_tofu = mac_running("DRYDOCK_TOFU", tofu)
            .run(Cmd::new(Program::Tofu))
            .unwrap();
        let from_op = mac_running("DRYDOCK_OP", op)
            .run(Cmd::new(Program::Op))
            .unwrap();

        assert_eq!(String::from_utf8(from_tofu.stdout).unwrap(), "");
        assert_eq!(
            String::from_utf8(from_op.stdout).unwrap().lines().count(),
            5
        );
        return;
    }

    let mut copy = std::process::Command::new(std::env::current_exe().unwrap());
    copy.args([
        "--exact",
        "a_tofu_child_inherits_no_tf_or_vendor_variable_of_the_shell_but_an_op_child_does",
        "--test-threads=1",
    ])
    .env("DRYDOCK_TEST_TOFU_ENV_CHECK", "1");
    for name in TOFU_AMBIENT {
        copy.env(name, "ambient");
    }
    let copy = copy.output().unwrap();
    let stdout = String::from_utf8_lossy(&copy.stdout);
    assert!(copy.status.success(), "{stdout}");
    assert!(stdout.contains("1 passed"), "{stdout}");
}
