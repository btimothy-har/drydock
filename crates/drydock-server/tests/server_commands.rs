//! The commands of `drydock-server` that are not `plan` or `apply`, as the program dispatches
//! them from its command line.

mod common;

use std::fs;
use std::io::Cursor;
use std::os::unix::fs::MetadataExt;

use common::world::World;
use drydock_core::error::Result;
use drydock_server::run_with_exe;
use serde_json::json;

const HASH: &str = "sha256:ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12ab12";

fn dispatch(world: &World, args: &[&str], stdin: &str) -> (Result<i32>, String) {
    let args: Vec<String> = args.iter().map(|a| (*a).to_owned()).collect();
    let mut out = Vec::new();
    let result = run_with_exe(
        &world.exe,
        &args,
        &world.paths,
        &world.runner(),
        &mut Cursor::new(stdin.as_bytes()),
        &mut out,
    );
    (result, String::from_utf8(out).unwrap())
}

// A server that has had `alpha` and `hearth`, of which `hearth` is retired.
fn retired_hearth() -> World {
    let world = World::new();
    world.desired(&["alpha", "hearth"]);
    world.apply("users").unwrap();
    world.desired(&["alpha"]);
    world.apply("users").unwrap();
    world.clear_calls();
    world
}

#[test]
fn purge_removes_the_account_of_a_retired_app_and_says_so() {
    let world = retired_hearth();

    let (result, out) = dispatch(&world, &["purge", "hearth"], "");

    assert_eq!(result, Ok(0));
    assert_eq!(out, "purge hearth\n");
    assert!(!world.has_account("app-hearth"));
}

#[test]
fn set_hash_records_the_hash_in_the_state_and_says_so() {
    let world = retired_hearth();

    let (result, out) = dispatch(&world, &["set-hash", HASH], "");

    assert_eq!(result, Ok(0));
    assert_eq!(out, format!("hash {HASH}\n"));
    assert_eq!(world.state_json()["cloudflare_hash"], HASH);
}

#[test]
fn put_private_writes_one_line_of_standard_input_as_a_private_file() {
    let world = World::new();
    let path = world.root.join("private/dir/token");

    let (result, out) = dispatch(
        &world,
        &["put-private", path.to_str().unwrap()],
        "the-token\n",
    );

    assert_eq!(result, Ok(0));
    assert_eq!(out, "");
    assert_eq!(fs::read_to_string(&path).unwrap(), "the-token");
    assert_eq!(fs::metadata(&path).unwrap().mode() & 0o777, 0o600);
    assert_eq!(
        fs::metadata(path.parent().unwrap()).unwrap().mode() & 0o777,
        0o700
    );
}

#[test]
fn a_command_with_the_wrong_arguments_is_a_usage_error_and_changes_nothing() {
    let world = retired_hearth();
    let before = world.snapshot();
    let rows: [&[&str]; 14] = [
        &["purge"],
        &["purge", "Hearth"],
        &["purge", "hearth", "not/a/serial"],
        &["purge", "hearth", "S1", "alpha"],
        &["set-hash"],
        &["set-hash", HASH, HASH],
        &["set-hash", "sha256:nothex"],
        &["put-private"],
        &["stop-tunnel", "now"],
        &["storage-release", "now"],
        &["move"],
        &["move", "start", "old", "S1", "new"],
        &["move", "start", "old", "S1", "new", "not/a/serial"],
        &["nonsense"],
    ];

    for args in rows {
        let (result, out) = dispatch(&world, args, "x\n");

        assert_eq!(result.unwrap_err().code, 2, "{args:?}");
        assert_eq!(out, "");
    }

    assert_eq!(world.snapshot(), before);
}

#[test]
fn an_ordinary_user_is_refused_by_every_command_that_changes_the_machine_and_nothing_changes() {
    let world = retired_hearth();
    world.desired(&["alpha", "hearth", "new"]);
    world.run_as(995);
    // A compaction would rewrite this to its last line.
    let journal = world.paths.journal();
    fs::write(&journal, "starting a\ndone a\nstarting b\n").unwrap();
    let before = world.snapshot();
    world.clear_calls();
    let stage = world.stage.to_str().unwrap();
    let request = world.request_text();
    let rows: [(&[&str], &str); 11] = [
        (&["purge", "hearth"], "purge must run as root"),
        (&["stop-tunnel"], "stop-tunnel must run as root"),
        (&["set-hash", HASH], "set-hash must run as root"),
        (&["storage-release"], "storage-release must run as root"),
        (
            &["system", "start", "1.2.3"],
            "system start must run as root",
        ),
        (&["system", "keep", "1.2.3"], "system keep must run as root"),
        (&["system", "run"], "system run must run as root"),
        (&["system", "check"], "system check must run as root"),
        (
            &["move", "start", "old", "S1", "new", "S2"],
            "move start must run as root",
        ),
        (&["move", "run"], "move run must run as root"),
        (&["move", "status"], "move status must run as root"),
    ];

    for (args, message) in rows {
        let (result, out) = dispatch(&world, args, "");

        let error = result.unwrap_err();
        assert_eq!(
            (error.code, error.message.as_str(), out.as_str()),
            (1, message, "")
        );
    }
    let (result, out) = dispatch(&world, &["apply", "--stage", stage], &request);
    assert_eq!(result, Ok(0));
    assert_eq!(
        out,
        "{\"version\":1,\"steps\":[],\"notes\":[],\"failed\":{\"step\":\"platform\",\"message\":\"apply must run as root\"}}\n"
    );

    assert_eq!(world.snapshot(), before);
    assert!(world.calls().iter().all(|c| c.starts_with("id ")));
}

#[test]
fn an_unknown_command_is_answered_with_the_commands_there_are() {
    let world = World::new();

    let (result, _) = dispatch(&world, &["nonsense"], "");

    let message = result.unwrap_err().message;
    for command in [
        "plan",
        "apply",
        "purge",
        "set-hash",
        "put-private",
        "stop-tunnel",
        "storage-release",
        "secrets",
        "move",
    ] {
        assert!(message.contains(command), "{command}: {message}");
    }
}

#[test]
fn system_status_says_whether_a_restart_is_due_and_what_asks_for_it() {
    // (case, Ubuntu's mark and its packages, the running kernel, the installed ones, the answer)
    type Row = (
        &'static str,
        Option<&'static str>,
        &'static str,
        &'static [&'static str],
        &'static str,
    );
    let rows: [Row; 6] = [
        (
            "nothing asks",
            None,
            "7.0.0-9-generic",
            &["7.0.0-9-generic"],
            r#"{"due":false,"packages":[]}"#,
        ),
        (
            "Ubuntu's mark, a package named twice",
            Some("libc6\ndbus\nlibc6\n"),
            "7.0.0-9-generic",
            &["7.0.0-9-generic"],
            r#"{"due":true,"packages":["dbus","libc6"]}"#,
        ),
        (
            "Ubuntu's mark without packages",
            Some(""),
            "7.0.0-9-generic",
            &["7.0.0-9-generic"],
            r#"{"due":true,"packages":[]}"#,
        ),
        (
            "a newer kernel and no mark",
            None,
            "7.0.0-9-generic",
            &["7.0.0-9-generic", "7.0.0-10-generic"],
            r#"{"due":true,"packages":["linux-image-7.0.0-10-generic"]}"#,
        ),
        (
            "only an older kernel beside the running one",
            None,
            "7.0.0-10-generic",
            &["7.0.0-9-generic", "7.0.0-10-generic"],
            r#"{"due":false,"packages":[]}"#,
        ),
        (
            "no kernel installed",
            None,
            "7.0.0-9-generic",
            &[],
            r#"{"due":false,"packages":[]}"#,
        ),
    ];
    for (case, mark, running, installed, restart) in rows {
        let world = World::new();
        let put = |path: std::path::PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        put(world.paths.kernel_release(), &format!("{running}\n"));
        for release in installed {
            put(
                world.paths.boot_dir().join(format!("vmlinuz-{release}")),
                "",
            );
        }
        if let Some(packages) = mark {
            put(
                world.paths.restart_required(),
                "*** System restart required ***\n",
            );
            put(world.paths.restart_packages(), packages);
        }

        let status = system_status(&world);

        assert_eq!(status["restart"].to_string(), restart, "{case}");
    }
}

// What `system status` answers, with a stand-in dpkg and apt that has nothing to say unless the
// world has its own.
fn system_status(world: &World) -> serde_json::Value {
    for program in ["dpkg-query", "apt-get"] {
        if !world.standins.dir.join(program).exists() {
            world.standin(program, "");
        }
    }
    let (result, out) = dispatch(world, &["system", "status"], "");
    assert_eq!(result, Ok(0));
    serde_json::from_str(&out).unwrap()
}

const TAILSCALE_THERE: &str = "echo 'installed 1.10.3'\n";
// What the real apt-get prints for two such packages, one of which lacks two others.
const UNMET: &str = r#"
echo "Reading package lists..."
echo "The following packages have unmet dependencies:"
echo " owner-tool : Depends: nowhere but it is not installable"
echo "              Depends: elsewhere (>= 2) but 1 is to be installed"
echo " other-tool : Depends: nowhere but it is not installable"
echo "E: Unmet dependencies. Try 'apt --fix-broken install' with no packages (or specify a solution)." >&2
exit 100
"#;

#[test]
fn system_status_names_the_tailscale_there_is_and_each_package_with_unmet_dependencies() {
    // (case, what dpkg says of Tailscale, what apt's check says, the version, the packages)
    let rows = [
        (
            "all is well",
            TAILSCALE_THERE,
            "",
            json!("1.10.3"),
            json!([]),
        ),
        (
            "Tailscale half installed",
            "echo 'half-configured 1.10.4'\n",
            "",
            json!(null),
            json!([]),
        ),
        (
            "two packages lack something",
            TAILSCALE_THERE,
            UNMET,
            json!("1.10.3"),
            json!(["owner-tool", "other-tool"]),
        ),
    ];
    for (case, dpkg, apt, version, unmet) in rows {
        let world = World::new();
        world.standin("dpkg-query", dpkg);
        world.standin("apt-get", apt);

        let status = system_status(&world);

        assert_eq!(
            (&status["tailscale_version"], &status["unmet"]),
            (&version, &unmet),
            "{case}"
        );
    }
}

#[test]
fn system_status_looks_for_no_unmet_dependencies_while_an_update_is_under_way() {
    let world = World::new();
    world.standin("apt-get", UNMET);
    let step = world.paths.tailscale_step();
    fs::create_dir_all(step.parent().unwrap()).unwrap();
    fs::write(
        step,
        r#"{"to":"1.10.4","from":null,"stage":"installing","why":null}"#,
    )
    .unwrap();

    assert_eq!(system_status(&world)["unmet"], json!([]));
}
