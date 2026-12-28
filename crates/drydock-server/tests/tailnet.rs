//! `system check`: tailscaled is restarted when the server is off the tailnet, and only then.

mod common;

use std::fs;
use std::time::Duration;

use common::world::World;
use drydock_server::tailnet;
use drydock_server::update::Waits;

// The server is on the tailnet while the file `online` is there. The file `started-<unit>` has the
// time a unit was started.
const TAILSCALE: &str = r#"
online=false; [ ! -e "$d/online" ] || online=true
echo "{\"Version\":\"1.10.3\",\"BackendState\":\"Running\",\"Self\":{\"Online\":$online}}"
"#;
const SYSTEMCTL: &str = r#"
for last; do :; done
case "$1" in
show) cat "$d/started-$last" ;;
restart)
  echo 900 >"$d/started-tailscaled.service"
  [ -e "$d/restart-does-not-help" ] || : >"$d/online" ;;
esac
"#;

fn server() -> World {
    let world = World::new();
    world.standin("tailscale", TAILSCALE);
    world.standin("systemctl", SYSTEMCTL);
    put(&world, "started-nftables.service", "100");
    put(&world, "started-tailscaled.service", "200");
    put(&world, "online", "");
    world
}

fn put(world: &World, name: &str, text: &str) {
    fs::write(world.standins.dir.join(name), text).unwrap();
}

fn check(world: &World) -> Result<(), String> {
    let waits = Waits {
        check: Duration::from_millis(50),
        word: Duration::ZERO,
        pause: Duration::from_millis(5),
    };
    tailnet::check(&world.paths, &world.runner(), &waits).map_err(|e| e.message)
}

fn restarts(world: &World) -> usize {
    let calls = world.calls();
    (calls.iter())
        .filter(|call| *call == "systemctl [restart] [tailscaled]")
        .count()
}

type Before = fn(&World);

#[test]
fn tailscaled_is_restarted_when_the_server_is_off_the_tailnet_or_its_firewall_is_new() {
    let offline: Before = |w| fs::remove_file(w.standins.dir.join("online")).unwrap();
    let rows: [(&str, Before, usize, Result<(), String>); 4] = [
        ("on the tailnet", |_| {}, 0, Ok(())),
        ("off the tailnet", offline, 1, Ok(())),
        (
            "a firewall started after tailscaled",
            |w| put(w, "started-nftables.service", "300"),
            1,
            Ok(()),
        ),
        (
            "a restart that does not help",
            |w| {
                fs::remove_file(w.standins.dir.join("online")).unwrap();
                put(w, "restart-does-not-help", "");
            },
            1,
            Err("the server is not on the tailnet: tailscaled says it is offline".to_owned()),
        ),
    ];
    for (case, before, restarted, result) in rows {
        let world = server();
        before(&world);

        let checked = check(&world);

        assert_eq!((checked, restarts(&world)), (result, restarted), "{case}");
    }
}

#[test]
fn a_server_on_the_tailnet_is_checked_while_another_run_has_the_lock() {
    let world = server();
    let path = world.paths.lock_file();
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    let held = fs::File::create(path).unwrap();
    held.lock().unwrap();

    assert_eq!(check(&world), Ok(()));
    assert!((world.calls().iter()).any(|call| call == "tailscale [status] [--json]"));
}
