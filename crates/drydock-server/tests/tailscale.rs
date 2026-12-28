//! The step that moves Tailscale to another version, against a stand-in dpkg, apt and tailscaled:
//! it ends with one whole, held version, the new one only on drydock's word, wherever it is cut.

mod common;

use std::fs;
use std::time::{Duration, Instant};

use common::world::World;
use drydock_core::process::Runner;
use drydock_core::system::{Stage, TailscaleStep};
use drydock_core::types::TailscaleVersion;
use drydock_server::tailscale;
use drydock_server::update::{self, Waits};

const OLD: &str = "1.10.3";
const NEW: &str = "1.10.12";

// The state of the package is the file `package` (dpkg's status and the version), its hold the
// file `held`, the version of the tailscaled that runs the file `daemon`. A `.deb` holds its own
// version. A file `locked` makes the next command that needs dpkg's or apt's lock find it taken.
const LOCKED: &str = r#"
locked() { if [ -e "$d/locked" ]; then rm "$d/locked"; echo "$1" >&2; exit "$2"; fi; }
"#;
const DPKG: &str = r#"
case "$*" in
--compare-versions*) [ "${2##*.}" -gt "${4##*.}" ]; exit ;;
esac
locked "dpkg: error: dpkg frontend lock was locked by another process with pid 7" 2
read -r status version <"$d/package"
case "$*" in
*"--configure -a")
  [ ! -e "$d/fail-configure" ] || { echo "dpkg: error processing package other" >&2; exit 1; }
  [ "$status" != half-configured ] || echo "installed $version" >"$d/package" ;;
*--install*)
  version=$(cat "$3")
  rm -f "$d/held"
  [ ! -e "$d/broken-$version" ] || { echo "half-configured $version" >"$d/package"; echo "dpkg: error processing archive" >&2; exit 1; }
  echo "installed $version" >"$d/package"
  [ -e "$d/no-restart" ] || echo "$version" >"$d/daemon" ;;
esac
"#;
const APT_GET: &str = r#"
locked "E: Could not get lock /var/lib/apt/lists/lock. It is held by process 7 (apt-get)" 100
[ "$2" = download ] || exit 0
version=${3#*=}
[ ! -e "$d/missing-$version" ] || { echo "E: Version '$version' for 'tailscale' was not found" >&2; exit 100; }
echo "$version" >"tailscale_${version}_all.deb"
"#;
const TAILSCALE: &str = r#"
version=$(cat "$d/daemon")
online=false; [ ! -e "$d/online-$version" ] || online=true
echo "{\"Version\":\"$version-t0123\",\"BackendState\":\"Running\",\"Self\":{\"Online\":$online}}"
"#;
// A restarted tailscaled is the installed one, and finds its way back when it is the old one.
const SYSTEMCTL: &str = r#"
[ "$*" = "restart tailscaled" ] || exit 0
read -r _ version <"$d/package"
echo "$version" >"$d/daemon"
[ "$version" != 1.10.3 ] || [ -e "$d/restart-does-not-help" ] || : >"$d/online-$version"
"#;

struct Server {
    world: World,
}

impl Server {
    /// A server that runs, holds and is online with `version`, and would be with any other.
    fn with(version: &str) -> Server {
        let world = World::new();
        world.standin(
            "dpkg-query",
            "[ -e \"$d/package\" ] && cat \"$d/package\"\n",
        );
        world.standin("dpkg", &format!("{LOCKED}{DPKG}"));
        world.standin("apt-get", &format!("{LOCKED}{APT_GET}"));
        world.standin("apt-mark", ": >\"$d/held\"\n");
        world.standin("tailscale", TAILSCALE);
        world.standin("systemctl", SYSTEMCTL);
        world.standin("systemd-run", "");
        let server = Server { world };
        server.reset(version);
        server
    }

    /// The server of `with` again, with the same stand-in programs, whose first start is slow.
    fn reset(&self, version: &str) {
        self.world.reset();
        for name in [
            "locked",
            "no-restart",
            "restart-does-not-help",
            "broken-1.10.12",
            "missing-1.10.3",
            "missing-1.10.12",
            "calls",
        ] {
            let _ = fs::remove_file(self.world.standins.dir.join(name));
        }
        self.package("installed", version);
        for name in ["held", "online-1.10.3", "online-1.10.12"] {
            self.put(name, "");
        }
    }

    fn put(&self, name: &str, text: &str) {
        fs::write(self.world.standins.dir.join(name), text).unwrap();
    }

    fn remove(&self, name: &str) {
        fs::remove_file(self.world.standins.dir.join(name)).unwrap();
    }

    fn package(&self, status: &str, version: &str) {
        self.put("package", &format!("{status} {version}\n"));
        self.put("daemon", version);
    }

    fn start(&self, to: &str) -> String {
        // The program is in the store, as on a server.
        let exe = self
            .world
            .paths
            .nix_store()
            .join("a-drydock-server/bin/drydock-server");
        fs::create_dir_all(self.world.root.join("nix/var/nix/gcroots")).unwrap();
        let mut out = Vec::new();
        update::start(
            &exe,
            &self.world.paths,
            &self.world.runner(),
            &version(to),
            &mut out,
        )
        .unwrap();
        String::from_utf8(out).unwrap()
    }

    /// What the unit runs, with no word from drydock.
    fn run(&self) {
        let waits = Waits {
            check: Duration::from_millis(100),
            word: Duration::from_millis(100),
            pause: Duration::from_millis(5),
        };
        update::run(&self.world.paths, &self.world.runner(), &waits).unwrap();
    }

    /// `run`, with drydock's word as soon as the server waits for it.
    fn run_with_the_word(&self) {
        let waits = Waits {
            check: Duration::from_secs(20),
            word: Duration::from_secs(20),
            pause: Duration::from_millis(5),
        };
        let paths = self.world.paths.clone();
        let programs = self.world.standins.dir.clone().into_os_string();
        let drydock = std::thread::spawn(move || {
            let runner =
                Runner::server_with(move |name| (name == "PATH").then(|| programs.clone()));
            let end = Instant::now() + Duration::from_secs(20);
            loop {
                let step = tailscale::load(&paths).unwrap().unwrap();
                if step.stage == Stage::Waiting {
                    return tailscale::keep(&paths, &runner, &version(NEW), &mut Vec::new());
                }
                if step.stage.ended() || Instant::now() > end {
                    panic!("the server never waited for the word: {step:?}");
                }
                std::thread::sleep(Duration::from_millis(5));
            }
        });
        update::run(&self.world.paths, &self.world.runner(), &waits).unwrap();
        drydock.join().unwrap().unwrap();
    }

    fn step(&self) -> TailscaleStep {
        tailscale::load(&self.world.paths).unwrap().unwrap()
    }

    /// Puts the server where a step cut off at `stage` left it, both packages on its disk.
    fn cut_at(&self, stage: Stage) {
        let step = TailscaleStep {
            to: version(NEW),
            from: Some(OLD.to_owned()),
            stage,
            why: (stage == Stage::Restoring).then(|| "the reason from before the cut".to_owned()),
        };
        let folder = self.world.paths.tailscale_packages();
        fs::create_dir_all(&folder).unwrap();
        fs::write(folder.join("old.deb"), OLD).unwrap();
        fs::write(folder.join("new.deb"), NEW).unwrap();
        fs::write(
            self.world.paths.tailscale_step(),
            serde_json::to_string(&step).unwrap(),
        )
        .unwrap();
    }

    /// How the step ended, the package as dpkg has it, whether it is held, and why.
    fn end(&self) -> (Stage, String, bool, Option<String>) {
        let dir = &self.world.standins.dir;
        let step = self.step();
        assert!(step.stage.ended(), "{step:?}");
        assert!(
            !self.world.paths.tailscale_packages().exists(),
            "the packages are gone"
        );
        (
            step.stage,
            fs::read_to_string(dir.join("package"))
                .unwrap()
                .trim()
                .to_owned(),
            dir.join("held").exists(),
            step.why,
        )
    }
}

fn version(text: &str) -> TailscaleVersion {
    TailscaleVersion::try_from(text.to_owned()).unwrap()
}

fn ended(stage: Stage, version: &str, why: Option<&str>) -> (Stage, String, bool, Option<String>) {
    (
        stage,
        format!("installed {version}"),
        true,
        why.map(str::to_owned),
    )
}

const NO_WORD: &str = "drydock did not log in again within 0 seconds";

#[test]
fn the_new_version_stays_and_is_held_once_drydock_says_that_it_logged_in() {
    let server = Server::with(OLD);
    server.start(NEW);

    server.run_with_the_word();

    assert_eq!(server.end(), ended(Stage::Updated, NEW, None));
    assert_eq!(server.step().from.as_deref(), Some(OLD));
}

#[test]
fn a_package_that_does_not_restart_tailscaled_has_it_restarted_by_the_step() {
    let server = Server::with(OLD);
    server.put("no-restart", "");
    server.start(NEW);

    server.run_with_the_word();

    assert_eq!(server.end(), ended(Stage::Updated, NEW, None));
    let daemon = fs::read_to_string(server.world.standins.dir.join("daemon")).unwrap();
    assert_eq!(daemon.trim(), NEW);
}

type Before = fn(&Server);

#[test]
fn whatever_goes_wrong_with_the_new_version_ends_with_the_old_one_back_and_held() {
    let rows: [(&str, Before, &str); 3] = [
        ("nobody says a word", |_| {}, NO_WORD),
        (
            "the server stays off the tailnet",
            |s| s.remove("online-1.10.12"),
            "the server was not back on the tailnet with 1.10.12 within 0 seconds: tailscaled says it is offline",
        ),
        (
            "the install fails",
            |s| s.put("broken-1.10.12", ""),
            "the install failed: dpkg: error processing archive",
        ),
    ];
    let server = Server::with(OLD);
    for (case, before, why) in rows {
        server.reset(OLD);
        before(&server);
        server.start(NEW);

        server.run();

        assert_eq!(
            server.end(),
            ended(Stage::Restored, OLD, Some(why)),
            "{case}"
        );
    }
}

#[test]
fn a_step_cut_off_anywhere_is_gone_on_with_and_never_keeps_a_version_nobody_vouched_for() {
    let stopped = "the server stopped during the install";
    let before = "the reason from before the cut";
    // (stage, dpkg's status and version, held, the end)
    let rows = [
        (
            Stage::Preparing,
            "installed",
            OLD,
            true,
            Stage::Restored,
            OLD,
            Some(NO_WORD),
        ),
        (
            Stage::Installing,
            "installed",
            OLD,
            true,
            Stage::Restored,
            OLD,
            Some(stopped),
        ),
        (
            Stage::Installing,
            "half-installed",
            NEW,
            false,
            Stage::Restored,
            OLD,
            Some(stopped),
        ),
        (
            Stage::Installing,
            "half-configured",
            NEW,
            false,
            Stage::Restored,
            OLD,
            Some(stopped),
        ),
        (
            Stage::Installing,
            "installed",
            NEW,
            false,
            Stage::Restored,
            OLD,
            Some(NO_WORD),
        ),
        (
            Stage::Checking,
            "installed",
            NEW,
            false,
            Stage::Restored,
            OLD,
            Some(NO_WORD),
        ),
        (
            Stage::Waiting,
            "installed",
            NEW,
            true,
            Stage::Restored,
            OLD,
            Some(NO_WORD),
        ),
        (
            Stage::Kept,
            "installed",
            NEW,
            false,
            Stage::Updated,
            NEW,
            None,
        ),
        (
            Stage::Restoring,
            "installed",
            NEW,
            true,
            Stage::Restored,
            OLD,
            Some(before),
        ),
        (
            Stage::Restoring,
            "half-installed",
            OLD,
            false,
            Stage::Restored,
            OLD,
            Some(before),
        ),
        (
            Stage::Restoring,
            "installed",
            OLD,
            false,
            Stage::Restored,
            OLD,
            Some(before),
        ),
    ];
    let server = Server::with(OLD);
    for (stage, status, on_disk, held, end, left, why) in rows {
        server.reset(OLD);
        server.package(status, on_disk);
        if !held {
            server.remove("held");
        }
        server.cut_at(stage);

        server.run();

        assert_eq!(
            server.end(),
            ended(end, left, why),
            "cut at {stage:?} with {status} {on_disk}"
        );
    }
}

#[test]
fn an_old_version_that_stays_off_the_tailnet_ends_the_step_and_is_looked_at_later() {
    let server = Server::with(NEW);
    server.remove("online-1.10.3");
    server.put("restart-does-not-help", "");
    server.cut_at(Stage::Restoring);

    server.run();

    let (stage, package, held, _) = server.end();
    assert_eq!(
        (stage, package.as_str(), held),
        (Stage::Restored, "installed 1.10.3", true)
    );
    let calls = server.world.calls();
    let called = |start: &str, end: &str| {
        (calls.iter()).any(|call| call.starts_with(start) && call.ends_with(end))
    };
    assert!(called("systemctl", "[restart] [tailscaled]"), "{calls:?}");
    assert!(
        called("systemd-run [--no-block]", "[system] [check]"),
        "{calls:?}"
    );
}

#[test]
fn after_a_cut_in_the_wait_the_word_still_counts() {
    let server = Server::with(NEW);
    server.cut_at(Stage::Waiting);

    server.run_with_the_word();

    assert_eq!(server.end(), ended(Stage::Updated, NEW, None));
}

#[test]
fn a_taken_lock_is_waited_for_before_the_update_and_when_the_old_version_is_put_back() {
    let server = Server::with(OLD);
    for stage in [Stage::Preparing, Stage::Restoring] {
        server.reset(OLD);
        if stage == Stage::Restoring {
            server.package("installed", NEW);
        }
        server.cut_at(stage);
        server.put("locked", "");

        server.run();

        let (end, package, held, _) = server.end();
        assert_eq!(
            (end, package.as_str(), held),
            (Stage::Restored, "installed 1.10.3", true),
            "{stage:?}"
        );
        assert!(
            !server.world.standins.dir.join("locked").exists(),
            "{stage:?}: the lock was met"
        );
    }
}

#[test]
fn a_dpkg_cut_off_before_the_step_is_repaired_first() {
    let server = Server::with(OLD);
    server.package("half-configured", OLD);
    server.start(NEW);

    server.run_with_the_word();

    assert_eq!(server.end(), ended(Stage::Updated, NEW, None));
}

#[test]
fn nothing_installed_is_touched_when_the_step_cannot_or_need_not_change_it() {
    let rows: [(&str, &str, Before, Stage, Option<&str>); 5] = [
        (
            "the old package cannot be fetched",
            OLD,
            |s| s.put("missing-1.10.3", ""),
            Stage::Failed,
            Some(
                "Tailscale 1.10.3 could not be downloaded: E: Version '1.10.3' for 'tailscale' was not found",
            ),
        ),
        (
            "the new package cannot be fetched",
            OLD,
            |s| s.put("missing-1.10.12", ""),
            Stage::Failed,
            Some(
                "Tailscale 1.10.12 could not be downloaded: E: Version '1.10.12' for 'tailscale' was not found",
            ),
        ),
        (
            "dpkg cannot be repaired",
            OLD,
            |s| s.put("fail-configure", ""),
            Stage::Failed,
            Some(
                "dpkg was cut off before and could not be repaired: dpkg: error processing package other",
            ),
        ),
        ("this very version", NEW, |_| {}, Stage::Unchanged, None),
        ("a newer version", "1.10.13", |_| {}, Stage::Newer, None),
    ];
    let server = Server::with(OLD);
    for (case, now, before, stage, why) in rows {
        server.reset(now);
        before(&server);
        server.start(NEW);

        server.run();

        assert_eq!(server.end(), ended(stage, now, why), "{case}");
        assert!(
            !(server.world.calls().iter()).any(|call| call.contains("[--install]")),
            "{case}"
        );
    }
}

#[test]
fn the_word_counts_only_while_the_server_waits_for_it_and_for_the_version_it_installed() {
    let rows = [
        (
            Stage::Preparing,
            NEW,
            Some("the server does not wait for the word yet"),
        ),
        (
            Stage::Installing,
            NEW,
            Some("the server does not wait for the word yet"),
        ),
        (
            Stage::Checking,
            NEW,
            Some("the server does not wait for the word yet"),
        ),
        (Stage::Waiting, NEW, None),
        (
            Stage::Waiting,
            "1.10.13",
            Some("the server updates it to 1.10.12"),
        ),
        (Stage::Updated, NEW, None),
        (
            Stage::Restoring,
            NEW,
            Some("the version before it is put back"),
        ),
        (
            Stage::Restored,
            NEW,
            Some("the version before it is put back"),
        ),
        (Stage::Failed, NEW, Some("the update changed nothing")),
    ];
    let server = Server::with(OLD);
    for (stage, running, refused) in rows {
        server.reset(NEW);
        server.cut_at(stage);

        let answer = tailscale::keep(
            &server.world.paths,
            &server.world.runner(),
            &version(running),
            &mut Vec::new(),
        );

        let said = answer.err().map(|e| e.message);
        let expected = refused.map(|why| format!("tailscale {running} is not kept: {why}"));
        assert_eq!(said, expected, "{stage:?} {running}");
        let left = match stage {
            Stage::Waiting if refused.is_none() => Stage::Kept,
            _ => stage,
        };
        assert_eq!(server.step().stage, left, "{stage:?} {running}");
    }
}

#[test]
fn a_start_while_a_step_is_under_way_goes_on_with_it_and_does_not_replace_it() {
    let server = Server::with(NEW);
    server.cut_at(Stage::Waiting);

    let said = server.start("1.10.13");

    assert_eq!(said, "tailscale 1.10.12: already under way\n");
    assert_eq!(
        (server.step().to, server.step().stage),
        (version(NEW), Stage::Waiting)
    );
}
