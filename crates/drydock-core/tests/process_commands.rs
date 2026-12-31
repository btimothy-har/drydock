//! The process helper's commands for a server and its programs, through stand-in programs that write
//! down what they were given: the remote texts, the secrets of an app, the runner's refusals and
//! the environment each program gets.

mod common;

use std::ffi::OsString;
use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use common::{RECORD, Standins, mac_running};
use drydock_core::error::Error;
use drydock_core::paths::STAGE_SCRIPT;
use drydock_core::process::{
    Cmd, Program, RemoteCmd, Runner, Secret, SshTarget, apply_cmd, move_start_cmd, move_status_cmd,
    restart_cmd, secret_names_cmd, server_path, ssh, storage_release_cmd, system_keep_cmd,
    system_packages_cmd, system_start_cmd, system_status_cmd,
};
use drydock_core::request::RequestStorage;
use drydock_core::types::{
    AdminUser, AppName, CloudflareHash, CommitSha, HostAddress, TailscaleVersion, WorkspaceLabel,
};

const TOKEN: &str = "s3cret-value.123";
const SHA: &str = "0123456789abcdef0123456789abcdef01234567";

fn token() -> Secret {
    Secret::token(TOKEN.to_owned()).unwrap()
}

fn commit() -> CommitSha {
    CommitSha::try_from(SHA.to_owned()).unwrap()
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
        (Program::SshAgent, "ssh-agent", "DRYDOCK_SSH_AGENT"),
        (Program::SshAdd, "ssh-add", "DRYDOCK_SSH_ADD"),
        (
            Program::ApparmorParser,
            "apparmor_parser",
            "DRYDOCK_APPARMOR_PARSER",
        ),
        (Program::Blkid, "blkid", "DRYDOCK_BLKID"),
        (Program::Wipefs, "wipefs", "DRYDOCK_WIPEFS"),
        (Program::MkfsExt4, "mkfs.ext4", "DRYDOCK_MKFS_EXT4"),
        (Program::Chattr, "chattr", "DRYDOCK_CHATTR"),
        (Program::Findmnt, "findmnt", "DRYDOCK_FINDMNT"),
        (Program::Lsblk, "lsblk", "DRYDOCK_LSBLK"),
        (Program::Resize2fs, "resize2fs", "DRYDOCK_RESIZE2FS"),
        (Program::Sync, "sync", "DRYDOCK_SYNC"),
        (Program::Stat, "stat", "DRYDOCK_STAT"),
        (Program::Chown, "chown", "DRYDOCK_CHOWN"),
        (Program::Chmod, "chmod", "DRYDOCK_CHMOD"),
        (Program::Git, "git", "DRYDOCK_GIT"),
        (Program::Date, "date", "DRYDOCK_DATE"),
        (Program::DpkgQuery, "dpkg-query", "DRYDOCK_DPKG_QUERY"),
        (Program::SystemdRun, "systemd-run", "DRYDOCK_SYSTEMD_RUN"),
        (Program::Open, "open", "DRYDOCK_OPEN"),
        (Program::Env, "env", "DRYDOCK_ENV"),
        (Program::Dpkg, "dpkg", "DRYDOCK_DPKG"),
        (Program::AptMark, "apt-mark", "DRYDOCK_APT_MARK"),
        (Program::AptGet, "apt-get", "DRYDOCK_APT_GET"),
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
fn the_storage_release_runs_the_server_program_under_the_lock_like_an_apply() {
    let release = storage_release_cmd();

    let apply = apply_cmd()
        .as_str()
        .replace("apply --stage /var/lib/drydock/stage", "storage-release");
    assert_eq!(release.as_str(), apply);
}

// The word is for an update that holds the lock while it waits, so it must not need it.
#[test]
fn what_changes_the_machine_takes_the_servers_lock_and_a_look_or_the_word_does_not() {
    let to = TailscaleVersion::try_from("1.106.4".to_owned()).unwrap();
    let locked = |what: &str| {
        apply_cmd().as_str().replace(
            "/var/lib/drydock/stage/result/bin/drydock-server apply --stage /var/lib/drydock/stage",
            what,
        )
    };
    let program = "/var/lib/drydock/stage/result/bin/drydock-server system";
    let mover = "/var/lib/drydock/stage/result/bin/drydock-server move";
    let volume = |name: &str, serial: &str| RequestStorage {
        volume: name.to_owned().try_into().unwrap(),
        serial: serial.to_owned().try_into().unwrap(),
    };
    let rows = [
        (
            system_start_cmd(&to),
            locked(&format!("{program} start 1.106.4")),
        ),
        (restart_cmd(), locked("systemctl reboot")),
        (system_keep_cmd(&to), format!("sudo {program} keep 1.106.4")),
        (system_status_cmd(), format!("sudo {program} status")),
        (system_packages_cmd(), format!("sudo {program} packages")),
        (
            move_start_cmd(&volume("pgdata", "sgp-1"), &volume("bigger", "sgp-2")),
            locked(&format!("{mover} start pgdata sgp-1 bigger sgp-2")),
        ),
        (move_status_cmd(), format!("sudo {mover} status")),
    ];
    for (cmd, text) in rows {
        assert_eq!(cmd.as_str(), text);
    }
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
fn the_server_runner_refuses_private_files_and_starts_nothing() {
    let standins = Standins::new();
    standins.script("op", RECORD);

    let error = standins
        .server()
        .run(Cmd::new(Program::Op).private_files())
        .unwrap_err();

    assert_eq!(
        error,
        Error::failure("private files are only asked on the Mac")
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
const GIT_AMBIENT: [&str; 4] = [
    "GIT_DIR",
    "GIT_CONFIG_GLOBAL",
    "GIT_CONFIG_COUNT",
    "GIT_CONFIG_PARAMETERS",
];
const OP_AMBIENT: [&str; 3] = [
    "OP_SERVICE_ACCOUNT_TOKEN",
    "OP_CONNECT_HOST",
    "OP_CONNECT_TOKEN",
];

#[test]
fn a_tofu_git_or_op_child_inherits_no_variable_of_the_shell_that_steers_it_but_those_of_the_others()
{
    if std::env::var_os("DRYDOCK_TEST_AMBIENT_ENV_CHECK").is_some() {
        let standins = Standins::new();
        let pattern = [TOFU_AMBIENT.as_slice(), &GIT_AMBIENT, &OP_AMBIENT]
            .concat()
            .join("|");
        let script = format!("#!/bin/sh\nenv | grep -E '^({pattern})=' | cut -d= -f1\n");
        let inherited = |program, var, name| {
            let child = standins.script(name, &script);
            let out = mac_running(var, child).run(Cmd::new(program)).unwrap();
            let mut names: Vec<String> = String::from_utf8(out.stdout)
                .unwrap()
                .lines()
                .map(str::to_owned)
                .collect();
            names.sort();
            names
        };
        let sorted = |names: &[&str]| {
            let mut names: Vec<String> = names.iter().map(|n| n.to_string()).collect();
            names.sort();
            names
        };

        assert_eq!(
            inherited(Program::Tofu, "DRYDOCK_TOFU", "tofu"),
            sorted(&[GIT_AMBIENT.as_slice(), &OP_AMBIENT].concat())
        );
        assert_eq!(
            inherited(Program::Git, "DRYDOCK_GIT", "git"),
            sorted(&[TOFU_AMBIENT.as_slice(), &OP_AMBIENT].concat())
        );
        assert_eq!(
            inherited(Program::Op, "DRYDOCK_OP", "op"),
            sorted(&[TOFU_AMBIENT.as_slice(), &GIT_AMBIENT].concat())
        );
        return;
    }

    let _standins = Standins::new();
    let mut copy = std::process::Command::new(std::env::current_exe().unwrap());
    copy.args([
        "--exact",
        "a_tofu_git_or_op_child_inherits_no_variable_of_the_shell_that_steers_it_but_those_of_the_others",
        "--test-threads=1",
    ])
    .env("DRYDOCK_TEST_AMBIENT_ENV_CHECK", "1");
    for name in TOFU_AMBIENT.iter().chain(&GIT_AMBIENT).chain(&OP_AMBIENT) {
        copy.env(name, "ambient");
    }
    let copy = copy.output().unwrap();
    let stdout = String::from_utf8_lossy(&copy.stdout);
    assert!(copy.status.success(), "{stdout}");
    assert!(stdout.contains("1 passed"), "{stdout}");
}
