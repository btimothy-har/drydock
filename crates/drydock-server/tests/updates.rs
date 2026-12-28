//! The `updates` phase: Ubuntu's daily security updates are on after an apply, whatever the
//! server was like before it.

mod common;

use std::fs;

use common::world::World;

const STEP: &str = r#"{"step":"security-updates","did":"changed"}"#;

// Timers and the package are files beside the scripts: `on-<timer>` for one that is enabled and
// active, `masked-<timer>`, and `installed`.
const SYSTEMCTL: &str = r#"
for timer; do :; done
case "$1" in
is-enabled|is-active) [ -e "$d/on-$timer" ] ;;
unmask) rm -f "$d/masked-$timer" ;;
enable) [ ! -e "$d/masked-$timer" ] && : >"$d/on-$timer" ;;
esac
"#;
const DPKG_QUERY: &str = r#"[ -e "$d/installed" ] && printf installed"#;
const SYSTEMD_RUN: &str = r#": >"$d/installed""#;

fn mark(world: &World, name: &str) {
    fs::write(world.standins.dir.join(name), "").unwrap();
}

fn unmark(world: &World, name: &str) {
    fs::remove_file(world.standins.dir.join(name)).unwrap();
}

/// A server whose daily security updates are on.
fn host() -> World {
    let world = World::new();
    world.standin("systemctl", SYSTEMCTL);
    world.standin("dpkg-query", DPKG_QUERY);
    world.standin("systemd-run", SYSTEMD_RUN);
    for name in [
        "installed",
        "on-apt-daily.timer",
        "on-apt-daily-upgrade.timer",
        "on-drydock-tailnet.service",
    ] {
        mark(&world, name);
    }
    world
}

type Off = fn(&World);

const OFF: [(&str, Off); 7] = [
    ("no settings", |w| {
        fs::remove_file(w.paths.apt_settings()).unwrap()
    }),
    ("settings changed by hand", |w| {
        fs::write(
            w.paths.apt_settings(),
            "APT::Periodic::Unattended-Upgrade \"0\";\n",
        )
        .unwrap()
    }),
    ("one timer off", |w| unmark(w, "on-apt-daily-upgrade.timer")),
    ("one timer masked", |w| {
        unmark(w, "on-apt-daily.timer");
        mark(w, "masked-apt-daily.timer");
    }),
    ("the package is missing", |w| unmark(w, "installed")),
    ("no unit looks at the tailnet afterwards", |w| {
        fs::remove_file(w.paths.tailnet_unit()).unwrap()
    }),
    ("the unit that looks is off", |w| {
        unmark(w, "on-drydock-tailnet.service")
    }),
];

#[test]
fn updates_that_are_off_in_any_way_are_planned_and_turned_on_once() {
    for (case, turn_off) in OFF {
        let world = host();
        turn_off(&world);

        let planned = world.plan("updates").unwrap();
        let applied = world.apply("updates").unwrap();
        let again = world.apply("updates").unwrap();

        assert_eq!(planned, [STEP], "{case}");
        assert_eq!(applied, [STEP], "{case}");
        assert!(again.is_empty(), "{case}: {again:?}");
    }
}

#[test]
fn a_look_at_the_tailnet_that_cannot_be_turned_on_is_a_note_and_stays_due() {
    let world = host();
    unmark(&world, "on-drydock-tailnet.service");
    mark(&world, "masked-drydock-tailnet.service");

    let applied = world.apply("updates").unwrap();

    assert_eq!(
        applied,
        [
            "drydock-tailnet.service could not be turned on: nothing looks whether the server is still on the tailnet after Ubuntu's daily updates"
        ]
    );
    assert_eq!(world.plan("updates").unwrap(), [STEP]);
}

#[test]
fn a_package_that_cannot_be_installed_is_a_note_and_stays_due() {
    let world = host();
    unmark(&world, "installed");
    world.fail("systemd-run");

    let applied = world.apply("updates").unwrap();

    assert_eq!(
        applied,
        [
            "Ubuntu's daily security updates are not on: unattended-upgrades could not be installed (journalctl -u drydock-security-updates on the server says why)"
        ]
    );
    assert_eq!(world.plan("updates").unwrap(), [STEP]);
}
