//! The `data` phase: on the mounted volume, `/data` root's, a folder per wanted app that its
//! account owns unless the app's own ids already do, and every other folder closed to root,
//! never below its top. Owners and modes are those the stand-in `stat`, `chown` and `chmod`
//! keep in the file `owners`.

mod common;

use std::fs;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};

use common::world::{World, uid, user_step};
use drydock_server::run_with_exe;
use serde_json::json;

const NOT_MOUNTED: &str = "exit 1\n";
const MOUNTED: &str = "echo /dev/vdb\n";

fn folder_step(app: &str, did: &str) -> String {
    format!(r#"{{"step":"data-folder","app":"{app}","did":"{did}"}}"#)
}

/// How a row of a table makes its host differ from the default one.
type SetUp = fn(&World);

const CLOSED: &str = r#"{"step":"data-closed","did":"changed"}"#;

fn closed_note(name: &str) -> String {
    format!(
        "storage: /data/{name} belongs to no app of this server: closed to root, its files kept"
    )
}

/// A server with the volume `pgdata` in its request and mounted on `/data`, for these apps.
fn host(apps: &[&str]) -> World {
    let world = World::new();
    world.standin("findmnt", MOUNTED);
    wanted(&world, apps, true);
    fs::create_dir_all(world.paths.data_dir()).unwrap();
    world
}

fn wanted(world: &World, apps: &[&str], volume: bool) {
    world.desired(apps);
    let mut request = world.request();
    if volume {
        request["storage"] = json!({"volume": "pgdata", "serial": "S1"});
    }
    world.set_request(&request);
}

fn data(world: &World, name: &str) -> PathBuf {
    world.paths.data_dir().join(name)
}

/// Gives `path` an owner, group and mode in the stand-ins' `owners` file.
fn own(world: &World, path: &Path, uid: u32, gid: u32, mode: &str) {
    let file = world.standins.dir.join("owners");
    let mut text = fs::read_to_string(&file).unwrap_or_default();
    text.push_str(&format!("{} {uid} {gid} {mode}\n", path.display()));
    fs::write(file, text).unwrap();
}

/// The owner, group and mode of `path`, as the stand-in `stat` reads them.
fn owner_of(world: &World, path: &Path) -> String {
    let file = world.standins.dir.join("owners");
    let text = fs::read_to_string(file).unwrap_or_default();
    let prefix = format!("{} ", path.display());
    text.lines()
        .rev()
        .find_map(|l| l.strip_prefix(&prefix))
        .unwrap_or("0 0 755")
        .to_owned()
}

fn changing_calls(world: &World) -> Vec<String> {
    world
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("chown ") || c.starts_with("chmod "))
        .collect()
}

/// Its name, the owner and mode of the folder before (none: absent), the step, and the owner,
/// group and mode after.
type Row = (
    &'static str,
    Option<(u32, &'static str)>,
    &'static str,
    String,
);

#[test]
fn each_wanted_folder_is_made_handed_over_or_left_as_its_owner_says() {
    let alpha = uid("alpha");
    let first_sub_id = 2_737_357_312;
    let last_sub_id = first_sub_id + 65_535;
    // (row, owner and mode before or none, step, owner and mode after)
    let rows: [Row; 7] = [
        ("absent", None, "created", format!("{alpha} {alpha} 700")),
        (
            "its own uid, 0755",
            Some((alpha, "755")),
            "unchanged",
            format!("{alpha} {alpha} 755"),
        ),
        (
            "the first sub-id of its range",
            Some((first_sub_id, "750")),
            "unchanged",
            format!("{first_sub_id} {first_sub_id} 750"),
        ),
        (
            "one before its range",
            Some((first_sub_id - 1, "700")),
            "changed",
            format!("{alpha} {alpha} 700"),
        ),
        (
            "the last sub-id",
            Some((last_sub_id, "700")),
            "unchanged",
            format!("{last_sub_id} {last_sub_id} 700"),
        ),
        (
            "a foreign owner",
            Some((1000, "777")),
            "changed",
            format!("{alpha} {alpha} 700"),
        ),
        (
            "one past its range",
            Some((last_sub_id + 1, "755")),
            "changed",
            format!("{alpha} {alpha} 700"),
        ),
    ];
    for (row, before, did, after) in rows {
        let world = host(&["alpha"]);
        let folder = data(&world, "alpha");
        if let Some((id, mode)) = before {
            fs::create_dir(&folder).unwrap();
            fs::write(folder.join("PG_VERSION"), "16\n").unwrap();
            own(&world, &folder, id, id, mode);
        }

        let steps = world.apply("data").unwrap();

        assert_eq!(steps, [folder_step("alpha", did)], "{row}");
        assert_eq!(owner_of(&world, &folder), after, "{row}");
        assert!(
            changing_calls(&world)
                .iter()
                .all(|c| !c.contains("PG_VERSION")),
            "{row}: below the top"
        );
    }
}

#[test]
fn a_folder_of_no_wanted_app_is_closed_to_root_and_kept_with_its_files() {
    let world = host(&["alpha", "hearth"]);
    world.apply("data").unwrap();
    fs::write(data(&world, "hearth").join("db"), "rows\n").unwrap();
    fs::create_dir(data(&world, "lost+found")).unwrap();
    own(&world, &data(&world, "lost+found"), 0, 0, "700");
    fs::write(data(&world, "notes.txt"), "kept\n").unwrap();
    wanted(&world, &["alpha"], true);

    let steps = world.apply("data").unwrap();

    assert_eq!(
        steps,
        [
            folder_step("alpha", "unchanged"),
            CLOSED.to_owned(),
            closed_note("hearth")
        ]
    );
    assert_eq!(owner_of(&world, &data(&world, "hearth")), "0 0 700");
    assert_eq!(
        fs::read_to_string(data(&world, "hearth").join("db")).unwrap(),
        "rows\n"
    );
    assert_eq!(owner_of(&world, &data(&world, "notes.txt")), "0 0 755");
}

#[test]
fn data_itself_is_brought_to_root_0755_without_a_step() {
    let world = host(&[]);
    own(&world, &world.paths.data_dir(), 0, 1000, "755");

    let steps = world.apply("data").unwrap();

    assert!(steps.is_empty());
    assert_eq!(owner_of(&world, &world.paths.data_dir()), "0 0 755");
}

#[test]
fn a_wanted_path_that_is_not_a_directory_is_refused_before_any_change() {
    let rows: [(&str, SetUp); 2] = [
        ("a file", |w| fs::write(data(w, "alpha"), "x\n").unwrap()),
        ("a link to a folder", |w| {
            fs::create_dir(data(w, "elsewhere")).unwrap();
            symlink(data(w, "elsewhere"), data(w, "alpha")).unwrap();
        }),
    ];
    for (row, set_up) in rows {
        let world = host(&["alpha"]);
        own(&world, &world.paths.data_dir(), 1000, 1000, "777");
        set_up(&world);

        let error = world.apply("data").unwrap_err();

        let path = data(&world, "alpha");
        assert_eq!(
            error.message,
            format!("storage: {} is not a directory", path.display()),
            "{row}"
        );
        assert!(changing_calls(&world).is_empty(), "{row}");
    }
}

#[test]
fn a_plan_changes_nothing_and_a_second_apply_reports_only_unchanged() {
    let world = host(&["alpha", "hearth"]);
    // Set-group-id bits, which GNU chmod keeps on a directory for a mode of four digits.
    own(&world, &world.paths.data_dir(), 0, 0, "2755");
    fs::create_dir(data(&world, "alpha")).unwrap();
    own(&world, &data(&world, "alpha"), 1000, 1000, "777");
    fs::create_dir(data(&world, "old")).unwrap();
    own(&world, &data(&world, "old"), 1000, 1000, "2775");
    let before = world.snapshot();
    world.clear_calls();

    let planned = world.plan("data").unwrap();
    let planned_calls = changing_calls(&world);
    let after_plan = world.snapshot();
    let applied = world.apply("data").unwrap();
    world.clear_calls();
    let again = world.apply("data").unwrap();

    let first = [
        folder_step("alpha", "changed"),
        folder_step("hearth", "created"),
        CLOSED.to_owned(),
        closed_note("old"),
    ];
    assert_eq!(planned, first);
    assert!(planned_calls.is_empty());
    assert_eq!(after_plan, before);
    assert_eq!(applied, first);
    assert_eq!(
        again,
        [
            folder_step("alpha", "unchanged"),
            folder_step("hearth", "unchanged")
        ]
    );
    assert!(changing_calls(&world).is_empty());
    assert_eq!(owner_of(&world, &world.paths.data_dir()), "0 0 755");
    assert_eq!(owner_of(&world, &data(&world, "old")), "0 0 700");
}

#[test]
fn a_hand_over_cut_short_is_finished_by_the_next_apply() {
    let world = host(&["alpha"]);
    let folder = data(&world, "alpha");
    fs::create_dir(&folder).unwrap();
    own(&world, &folder, 1000, 1000, "777");
    world.fail("chmod");
    world.apply("data").unwrap_err();
    fs::remove_file(world.standins.dir.join("fail-chmod")).unwrap();
    world.clear_calls();

    let steps = world.apply("data").unwrap();

    let alpha = uid("alpha");
    let path = folder.display();
    assert_eq!(steps, [folder_step("alpha", "changed")]);
    assert_eq!(
        changing_calls(&world),
        [
            format!("chmod [00700] [--] [{path}]"),
            format!("chown [-h] [{alpha}:{alpha}] [--] [{path}]"),
        ]
    );
    assert_eq!(owner_of(&world, &folder), format!("{alpha} {alpha} 700"));
}

#[test]
fn in_one_run_an_account_is_made_before_its_folder_and_a_refused_linger_is_noted_once() {
    let world = host(&["alpha"]);
    world.fail("loginctl-enable-linger");

    let shown = world.apply_in_one_run(&["users", "data"]).unwrap();

    let at = |line: &str| shown.iter().position(|s| s == line).unwrap();
    assert!(at(&user_step("alpha", "created")) < at(&folder_step("alpha", "created")));
    let note = "could not enable linger for app-alpha";
    assert_eq!(shown.iter().filter(|s| *s == note).count(), 1);
}

#[test]
fn each_wanted_account_lingers_when_the_volume_is_mounted_and_a_refusal_is_a_note() {
    let world = host(&["alpha", "hearth"]);
    world.fail("loginctl-enable-linger");

    let steps = world.apply("data").unwrap();

    let linger: Vec<String> = world
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("loginctl "))
        .collect();
    assert_eq!(
        linger,
        [
            "loginctl [enable-linger] [app-alpha]",
            "loginctl [enable-linger] [app-hearth]"
        ]
    );
    assert_eq!(
        steps[2..],
        [
            "could not enable linger for app-alpha",
            "could not enable linger for app-hearth"
        ]
    );
}

#[test]
fn without_a_volume_or_a_mount_the_phase_does_nothing() {
    let rows = [
        ("no volume", false, MOUNTED),
        ("not mounted", true, NOT_MOUNTED),
    ];
    for (row, volume, findmnt) in rows {
        let world = host(&["alpha"]);
        world.standin("findmnt", findmnt);
        wanted(&world, &["alpha"], volume);
        own(&world, &world.paths.data_dir(), 1000, 1000, "777");
        world.clear_calls();

        let planned = world.plan("data").unwrap();
        let applied = world.apply("data").unwrap();

        assert!(planned.is_empty() && applied.is_empty(), "{row}");
        assert!(!data(&world, "alpha").exists(), "{row}");
        assert!(
            world.calls().iter().all(|c| c.starts_with("findmnt ")),
            "{row}: {:?}",
            world.calls()
        );
    }
}

/// `findmnt` for a purge: `/data` mounted from the source the file `source` names (none:
/// nothing), and `/`, `/data` and the lines of the file `below` as every mount target.
const PURGE_FINDMNT: &str = r#"case "$*" in
  *--mountpoint*) [ -e "$d/source" ] || exit 1; cat "$d/source" ;;
  *) echo /; echo "$root/data"; cat "$d/below" 2>/dev/null || true ;;
esac
"#;

/// alpha and hearth with their folders on the volume of the disk `S1`, mounted on /data, each
/// holding a file, and hearth retired; a link in hearth's folder points at `victim`, a folder
/// with a file outside the volume.
fn hearth_retired() -> World {
    let world = host(&["alpha", "hearth"]);
    let dev = world.root.join("dev");
    fs::create_dir_all(dev.join("disk/by-id")).unwrap();
    for disk in ["vdb", "vdc"] {
        fs::write(dev.join(disk), "").unwrap();
    }
    symlink(dev.join("vdb"), dev.join("disk/by-id/virtio-S1")).unwrap();
    mount_from(&world, "vdb");
    world.standin("findmnt", PURGE_FINDMNT);
    world.apply("users").unwrap();
    world.apply("data").unwrap();
    for app in ["alpha", "hearth"] {
        fs::write(data(&world, app).join("db"), app).unwrap();
    }
    fs::create_dir(world.root.join("victim")).unwrap();
    fs::write(world.root.join("victim/f"), "victim").unwrap();
    symlink(
        world.root.join("victim"),
        data(&world, "hearth").join("leak"),
    )
    .unwrap();
    wanted(&world, &["alpha"], true);
    world.apply("users").unwrap();
    world
}

fn mount_from(world: &World, disk: &str) {
    let source = world.root.join("dev").join(disk);
    fs::write(world.standins.dir.join("source"), source.to_str().unwrap()).unwrap();
}

/// `drydock-server purge` with `args`: what it printed, or why it failed.
fn run_purge(world: &World, args: &[&str]) -> Result<String, String> {
    let args: Vec<String> = ["purge"]
        .iter()
        .chain(args)
        .map(|a| (*a).to_owned())
        .collect();
    let mut out = Vec::new();
    let mut input = std::io::Cursor::new(Vec::new());
    let paths = &world.paths;
    run_with_exe(
        &world.exe,
        &args,
        paths,
        &world.runner(),
        &mut input,
        &mut out,
    )
    .map(|_| String::from_utf8(out).unwrap())
    .map_err(|e| e.message)
}

#[test]
fn a_refused_purge_leaves_every_folder_on_the_volume() {
    let foreign_uid: SetUp = |w| {
        let text = fs::read_to_string(w.paths.passwd()).unwrap();
        let text = text.replace("app-hearth:x:51391:51391", "app-hearth:x:1234:1234");
        fs::write(w.paths.passwd(), text).unwrap();
    };
    // (row, set-up, the app purged, what it prints or why it fails)
    let rows: [(&str, SetUp, &str, Result<&str, &str>); 4] = [
        (
            "not retired",
            |_| {},
            "alpha",
            Err("purge: alpha is not a retired app"),
        ),
        (
            "another uid",
            foreign_uid,
            "hearth",
            Err("purge: app-hearth has uid 1234, the state recorded 51391: it is not deleted"),
        ),
        (
            "userdel fails",
            |w| w.fail("userdel"),
            "hearth",
            Err("userdel app-hearth failed"),
        ),
        ("never recorded", |_| {}, "ghost", Ok("")),
    ];
    for (row, set_up, name, expected) in rows {
        let world = hearth_retired();
        fs::create_dir(data(&world, "ghost")).unwrap();
        fs::write(data(&world, "ghost").join("db"), "ghost").unwrap();
        set_up(&world);

        let result = run_purge(&world, &[name, "S1"]);

        let expected = expected.map(str::to_owned).map_err(str::to_owned);
        assert_eq!(result, expected, "{row}");
        for app in ["alpha", "hearth", "ghost"] {
            let db = fs::read_to_string(data(&world, app).join("db")).unwrap();
            assert_eq!(db, app, "{row}");
        }
    }
}

#[test]
fn a_purge_deletes_the_apps_folder_only_on_its_volume_and_nothing_else() {
    let link_in_its_place: SetUp = |w| {
        fs::remove_dir_all(data(w, "hearth")).unwrap();
        symlink(w.root.join("victim"), data(w, "hearth")).unwrap();
    };
    let account_gone_first: SetUp = |w| {
        fs::remove_file(w.standins.dir.join("source")).unwrap();
        run_purge(w, &["hearth", "S1"]).unwrap_err();
        mount_from(w, "vdb");
    };
    let a_mount_in_it: SetUp = |w| {
        let below = format!("{}\n", data(w, "hearth").join("import").display());
        fs::write(w.standins.dir.join("below"), below).unwrap();
    };
    let not_mounted = "purge: /data is not mounted from the disk S1: @ was not deleted; fix that and run the purge again";
    let mount_in_it =
        "purge: @/import is mounted in it: @ was not deleted; fix that and run the purge again";
    // (row, set-up, the serial given, what the purge prints or why it fails, @ for the folder's
    // path; the folder kept)
    type Row = (
        &'static str,
        SetUp,
        Option<&'static str>,
        Result<&'static str, &'static str>,
        bool,
    );
    let rows: [Row; 8] = [
        (
            "its volume",
            |_| {},
            Some("S1"),
            Ok("purge hearth\ndeleted @ and all data in it\n"),
            false,
        ),
        ("no serial", |_| {}, None, Ok("purge hearth\n"), true),
        (
            "not mounted",
            |w| fs::remove_file(w.standins.dir.join("source")).unwrap(),
            Some("S1"),
            Err(not_mounted),
            true,
        ),
        (
            "another disk",
            |w| mount_from(w, "vdc"),
            Some("S1"),
            Err(not_mounted),
            true,
        ),
        (
            "a mount in it",
            a_mount_in_it,
            Some("S1"),
            Err(mount_in_it),
            true,
        ),
        (
            "a link",
            link_in_its_place,
            Some("S1"),
            Ok("purge hearth\nleft alone: @ is not a directory\n"),
            true,
        ),
        (
            "a rerun",
            account_gone_first,
            Some("S1"),
            Ok("deleted @ and all data in it\n"),
            false,
        ),
        (
            "already gone",
            |w| fs::remove_dir_all(data(w, "hearth")).unwrap(),
            Some("S1"),
            Ok("purge hearth\n"),
            false,
        ),
    ];
    for (row, set_up, serial, expected, kept) in rows {
        let world = hearth_retired();
        set_up(&world);
        let hearth = data(&world, "hearth");
        let args: Vec<&str> = ["hearth"].into_iter().chain(serial).collect();

        let result = run_purge(&world, &args);

        let at = |text: &str| text.replace('@', &hearth.display().to_string());
        assert_eq!(result, expected.map(at).map_err(at), "{row}");
        assert_eq!(fs::symlink_metadata(&hearth).is_ok(), kept, "{row}");
        assert_eq!(
            fs::read_to_string(data(&world, "alpha").join("db")).unwrap(),
            "alpha",
            "{row}"
        );
        assert_eq!(
            fs::read_to_string(world.root.join("victim/f")).unwrap(),
            "victim",
            "{row}"
        );
    }
}
