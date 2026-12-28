//! Ubuntu's packages against a stand-in apt and dpkg: what `system packages` lists, and how the
//! update of them ends.

mod common;

use std::fs;
use std::path::Path;
use std::time::Duration;

use common::world::World;
use drydock_core::system::{Stage, UbuntuStage, UbuntuStep};
use drydock_core::types::TailscaleVersion;
use drydock_server::update::{self, Waits};
use drydock_server::{tailscale, ubuntu};

const TAILSCALE: &str = "1.10.3";
const BEHIND: &str = "libc6 installed 1\ntar installed 1\n";
const CURRENT: &str = "libc6 installed 2\ntar installed 2\n";

// The packages are the file `packages`, those that were cut off in the unpack the file `half`. A
// file `locked` makes the next command that needs a lock find it taken.
const DPKG_QUERY: &str = r#"
case "$*" in
*Eflag*) [ ! -e "$d/half" ] || cat "$d/half" ;;
*" tailscale") echo "installed 1.10.3" ;;
*) cat "$d/packages" ;;
esac
"#;
const APT_GET: &str = r#"
simulate=; for a; do [ "$a" != -s ] || simulate=yes; last=$a; done
if [ -n "$simulate" ]; then
  cat "$d/simulated"
  [ ! -e "$d/broken" ] || { echo "E: Unmet dependencies." >&2; exit 100; }
  exit 0
fi
if [ -e "$d/locked" ]; then rm "$d/locked"; echo "E: Could not get lock /var/lib/apt/lists/lock" >&2; exit 100; fi
case "$*" in
*" update") [ ! -e "$d/no-network" ] || { echo "E: Could not resolve 'archive.ubuntu.com'" >&2; exit 100; } ;;
*" download "*) : >"$last.deb" ;;
*" upgrade")
  [ ! -e "$d/broken" ] || { echo "E: Sub-process /usr/bin/dpkg returned an error code (1)" >&2; exit 100; }
  [ ! -e "$d/half" ] || { echo "E: Unmet dependencies." >&2; exit 100; }
  [ -e "$d/held" ] || echo "tailscale moved" >"$d/moved"
  printf 'libc6 installed 2\ntar installed 2\n' >"$d/packages" ;;
esac
"#;
const DPKG: &str = r#"
for last; do :; done
case "$*" in
--audit) [ ! -e "$d/audit" ] || cat "$d/audit" ;;
--no-act*) [ ! -e "$d/replaced" ] || cat "$d/replaced" >&2 ;;
*--unpack*) [ ! -e "$last/libc6.deb" ] || rm "$d/half" ;;
esac
"#;
// The server is on the tailnet unless the file `lost` is there, until tailscaled restarts.
const STATUS: &str = r#"
online=true; [ ! -e "$d/lost" ] || online=false
echo "{\"Version\":\"1.10.3\",\"BackendState\":\"Running\",\"Self\":{\"Online\":$online}}"
"#;
const SYSTEMCTL: &str = r#"[ "$*" != "restart tailscaled" ] || rm -f "$d/lost""#;

fn server() -> World {
    let world = World::new();
    world.standin("dpkg-query", DPKG_QUERY);
    world.standin("dpkg", DPKG);
    world.standin("apt-get", APT_GET);
    world.standin("apt-mark", ": >\"$d/held\"\n");
    world.standin("tailscale", STATUS);
    world.standin("systemctl", SYSTEMCTL);
    world.standin("systemd-run", "");
    fs::create_dir_all(world.root.join("nix/var/nix/gcroots")).unwrap();
    fs::create_dir_all(world.paths.temp_dir()).unwrap();
    fs::create_dir_all(world.paths.package_lists()).unwrap();
    put(&world, "packages", BEHIND);
    put(&world, "simulated", "");
    world
}

fn put(world: &World, name: &str, text: &str) {
    fs::write(world.standins.dir.join(name), text).unwrap();
}

fn there(world: &World, name: &str) -> bool {
    world.standins.dir.join(name).exists()
}

/// `system start` and what the unit then runs. Tailscale is at the wanted version.
fn update(world: &World) {
    let exe = (world.paths.nix_store()).join("a-drydock-server/bin/drydock-server");
    let to = TailscaleVersion::try_from(TAILSCALE.to_owned()).unwrap();
    update::start(&exe, &world.paths, &world.runner(), &to, &mut Vec::new()).unwrap();
    run(world);
}

fn run(world: &World) {
    let waits = Waits {
        check: Duration::from_millis(50),
        word: Duration::from_millis(50),
        pause: Duration::from_millis(5),
    };
    update::run(&world.paths, &world.runner(), &waits).unwrap();
}

fn end(world: &World) -> (UbuntuStage, Option<String>) {
    let step = ubuntu::load_step(&world.paths).unwrap().unwrap();
    (step.stage, step.why)
}

fn list(world: &World) -> Result<serde_json::Value, String> {
    let mut out = Vec::new();
    ubuntu::list(&world.paths, &world.runner(), &mut out).map_err(|e| e.message)?;
    Ok(serde_json::from_slice(&out).unwrap())
}

#[test]
fn an_update_says_how_it_ended_and_tailscale_has_its_turn_whatever_that_is() {
    // (case, files that are there, the packages before, the end, why, the packages after)
    type Row = (
        &'static str,
        &'static [&'static str],
        &'static str,
        UbuntuStage,
        Option<&'static str>,
        &'static str,
    );
    let rows: [Row; 5] = [
        (
            "packages behind",
            &[],
            BEHIND,
            UbuntuStage::Updated,
            None,
            CURRENT,
        ),
        (
            "packages current",
            &[],
            CURRENT,
            UbuntuStage::Unchanged,
            None,
            CURRENT,
        ),
        (
            "a taken lock",
            &["locked"],
            BEHIND,
            UbuntuStage::Updated,
            None,
            CURRENT,
        ),
        (
            "no repository in reach: what the old lists name is installed",
            &["no-network"],
            BEHIND,
            UbuntuStage::Failed,
            Some(
                "the package lists could not be refreshed: E: Could not resolve 'archive.ubuntu.com'",
            ),
            CURRENT,
        ),
        (
            "an upgrade that fails",
            &["broken"],
            BEHIND,
            UbuntuStage::Failed,
            Some(
                "apt could not update the packages: E: Sub-process /usr/bin/dpkg returned an error code (1)",
            ),
            BEHIND,
        ),
    ];
    for (case, files, before, stage, why, after) in rows {
        let world = server();
        put(&world, "packages", before);
        for file in files {
            put(&world, file, "");
        }

        update(&world);

        assert_eq!(end(&world), (stage, why.map(str::to_owned)), "{case}");
        let left = fs::read_to_string(world.standins.dir.join("packages")).unwrap();
        assert_eq!(left, after, "{case}");
        let tailscale = tailscale::load(&world.paths).unwrap().unwrap();
        assert_eq!(tailscale.stage, Stage::Unchanged, "{case}");
    }
}

#[test]
fn a_package_apt_would_remove_stops_the_update_and_is_named() {
    let world = server();
    put(
        &world,
        "simulated",
        "Remv owner-tool [1]\nInst tar [1] (2 Ubuntu:26.04 [arm64])\n",
    );

    let listed = list(&world).unwrap();
    update(&world);

    assert_eq!(
        (&listed["blocked_by"], &listed["packages"]),
        (&serde_json::json!(["owner-tool"]), &serde_json::json!([]))
    );
    let why =
        "no package was updated, for apt would have to remove owner-tool, for good or for a moment";
    assert_eq!(end(&world), (UbuntuStage::Failed, Some(why.to_owned())));
    let left = fs::read_to_string(world.standins.dir.join("packages")).unwrap();
    assert_eq!(left, BEHIND);
}

#[test]
fn a_package_apt_would_take_out_for_a_moment_stops_the_update_too() {
    let world = server();
    put(
        &world,
        "simulated",
        "Remv tar [1]\nInst libc6 [1] (2 Ubuntu:26.04 [arm64])\nInst tar [1] (2 Ubuntu:26.04 [arm64])\n",
    );

    let listed = list(&world).unwrap();
    update(&world);

    assert_eq!(
        (&listed["blocked_by"], &listed["packages"]),
        (&serde_json::json!(["tar"]), &serde_json::json!([]))
    );
    let why = "no package was updated, for apt would have to remove tar, for good or for a moment";
    assert_eq!(end(&world), (UbuntuStage::Failed, Some(why.to_owned())));
    let left = fs::read_to_string(world.standins.dir.join("packages")).unwrap();
    assert_eq!(left, BEHIND);
}

#[test]
fn a_server_that_an_update_took_off_the_tailnet_has_tailscaled_restarted() {
    let world = server();
    put(&world, "lost", "");

    update(&world);

    assert_eq!(end(&world), (UbuntuStage::Updated, None));
    assert!(!there(&world, "lost"));
}

#[test]
fn an_update_that_was_cut_off_is_gone_on_with_and_says_updated() {
    let world = server();
    put(&world, "packages", CURRENT);
    let step = UbuntuStep {
        stage: UbuntuStage::Updating,
        why: None,
    };
    let path = world.paths.ubuntu_step();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, serde_json::to_string(&step).unwrap()).unwrap();

    run(&world);

    assert_eq!(end(&world), (UbuntuStage::Updated, None));
}

#[test]
fn a_package_cut_off_in_its_unpack_is_unpacked_again_before_the_upgrade() {
    let world = server();
    put(&world, "half", "half-installed reinstreq libc6\n");

    update(&world);

    assert_eq!(end(&world), (UbuntuStage::Updated, None));
    assert!(!world.paths.half_unpacked().exists());
}

#[test]
fn a_repair_that_would_remove_another_package_is_not_made_and_names_it() {
    let world = server();
    put(&world, "half", "half-installed reinstreq libc6\n");
    put(
        &world,
        "replaced",
        "dpkg: considering removing owner-tool in favour of libc6 ...\n\
         dpkg: yes, will remove owner-tool in favour of libc6\n",
    );

    update(&world);

    let why = "no package was updated, for the repair of libc6, which was cut off in its unpack, would remove owner-tool";
    assert_eq!(end(&world), (UbuntuStage::Failed, Some(why.to_owned())));
    assert!(there(&world, "half"));
}

#[test]
fn an_upgrade_never_moves_tailscale_also_when_somebody_took_its_hold_away() {
    let world = server();
    assert!(!there(&world, "held"));

    update(&world);

    assert_eq!(end(&world), (UbuntuStage::Updated, None));
    assert!(!there(&world, "moved"));
}

#[test]
fn the_list_names_each_change_but_tailscale_and_leaves_nothing_behind() {
    let world = server();
    put(
        &world,
        "simulated",
        "NOTE: This is only a simulation!\n\
         Inst libc6 [2.43-2ubuntu2.7] (2.43-2ubuntu2.9 Ubuntu:26.04/resolute-updates [arm64]) [libc-bin:arm64 ]\n\
         Conf libc6 (2.43-2ubuntu2.9 Ubuntu:26.04/resolute-updates [arm64])\n\
         Inst linux-image-7.0.0-10-generic (7.0.0-10.10 Ubuntu:26.04/resolute-security [arm64])\n\
         Inst tailscale [1.10.3] (1.10.12 Tailscale [arm64])\n",
    );

    let listed = list(&world).unwrap();

    assert_eq!(
        listed,
        serde_json::json!({
            "version": 1,
            "packages": [
                {"name": "libc6", "from": "2.43-2ubuntu2.7", "to": "2.43-2ubuntu2.9"},
                {"name": "linux-image-7.0.0-10-generic", "from": null, "to": "7.0.0-10.10"},
            ],
            "unfinished": false,
            "blocked_by": [],
            "stale": null,
        })
    );
    assert!(is_empty(&world.paths.temp_dir()));
}

fn is_empty(folder: &Path) -> bool {
    fs::read_dir(folder).unwrap().next().is_none()
}

#[test]
fn the_list_says_what_it_cannot_know() {
    let world = server();
    put(&world, "no-network", "");
    put(
        &world,
        "audit",
        "The following packages are half configured\n",
    );
    put(&world, "broken", "");

    let listed = list(&world).unwrap();

    assert_eq!(
        (&listed["unfinished"], &listed["stale"]),
        (
            &serde_json::json!(true),
            &serde_json::json!("E: Could not resolve 'archive.ubuntu.com'")
        )
    );
}

#[test]
fn a_list_apt_cannot_make_is_an_error_when_nothing_was_cut_off() {
    let world = server();
    put(&world, "broken", "");

    assert_eq!(
        list(&world).unwrap_err(),
        "apt cannot say what it would update: E: Unmet dependencies."
    );
    assert!(is_empty(&world.paths.temp_dir()));
}
