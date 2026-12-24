//! `drydock toolchain --local`: the plan read from the file of lists on the Mac and the marker in
//! drydock's folder, the pin read from main, the tree written there with its values and switched
//! by `toolchain.sh`, the address of the profile `private` read from Tailscale, and git's name
//! and email the profile `identity` sets in `~/.gitconfig`. Stand-ins for `op`, `curl`, `nix`,
//! `sh`, `tailscale` and `git`: no test runs the real `toolchain.sh`, nor Nix, nor Tailscale,
//! nor git on the person's own settings, nor reaches main.

mod common;
mod engine_rig;
mod support;

use std::fs;
use std::io::Cursor;
use std::os::unix::fs::{MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use common::{FakeOp, runner_of};
use drydock::commands::server::{Request, drive};
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Plan, Step, Verb};
use drydock::engine::{AddressGiven, Engine, Mac};
use drydock::model::MacFile;
use drydock::op::Item;
use drydock::screen::Workers;
use drydock::store::{OnePasswordStore, Store, Want};
use drydock::toolchain_pin::date_of;
use drydock::workdir::Workdir;
use drydock_core::error::Result;
use drydock_core::process::Runner;
use drydock_core::types::{ListenAddress, Package, Profile};
use engine_rig::vault::VAULT_OP;
use engine_rig::{MAIN_DATE, main_lock, operator_item, story, what_failed};
use serde_json::{Value, json};
use support::{mac_by_hand, settings};

// Whose Mac it is: a folder that is there, owned by the account running the tests.
const HOME: &str = env!("CARGO_MANIFEST_DIR");

const GIT_SET: &str = "[user]\n\tname = Test One\n\temail = test1@example.com\n";

// Records each run and the tree's values, fails with the status the knob `sh-fails` holds, and
// else says what the knob `sh-says` holds on standard error. As Home Manager does with the links
// an earlier generation left, it removes the stand-in git's `~/.gitconfig` when that is a link,
// and what the link points to.
const SH: &str = r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >>"$d/sh-calls"
cp "$(dirname "$1")/machine/values.json" "$d/sh-values"
if [ -f "$d/sh-fails" ]; then echo "error: boom" >&2; exit "$(cat "$d/sh-fails")"; fi
if [ -f "$d/sh-says" ]; then cat "$d/sh-says" >&2; fi
g="$d/git-home/.gitconfig"
if [ -L "$g" ]; then rm -f "$(readlink "$g")" "$g"; fi
# A detached switch writes to a file beside the tree, which a later run can find locked.
if [ -f "$(dirname "$(dirname "$1")")/toolchain.out" ]; then echo "$@" >>"$d/sh-detached"; fi
"#;

// Prints the knob `tailscale-out` and exits with `tailscale-status` (0 when absent).
const TAILSCALE: &str = r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >>"$d/tailscale-calls"
cat "$d/tailscale-out" 2>/dev/null
exit "$(cat "$d/tailscale-status" 2>/dev/null || echo 0)"
"#;

// Main's lock: prints the knob `lock-out` and exits with `lock-status` (0 when absent); each read
// is a line of `lock-reads`, its arguments.
const CURL: &str = r#"#!/bin/sh
d=$(dirname "$0")
echo "$*" >>"$d/lock-reads"
cat "$d/lock-out" 2>/dev/null
exit "$(cat "$d/lock-status" 2>/dev/null || echo 0)"
"#;

struct Rig {
    fake: FakeOp,
    store: OnePasswordStore,
    workdir: Workdir,
    runner: Runner,
    item: Arc<Item>,
}

fn rig() -> Rig {
    rig_with(None, true)
}

// `nix`: what DRYDOCK_NIX names in place of a stand-in that is there.
fn rig_with(nix: Option<&str>, tailscale: bool) -> Rig {
    // Built through stand-ins of its own, which must be gone before this rig's.
    let item = operator_item("vault-a");
    let fake = FakeOp::new(&[]);
    fake.script("op", VAULT_OP);
    let store = OnePasswordStore::new(fake.child());
    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    let nix = match nix {
        None => fake.script("nix", "#!/bin/sh\nexit 0\n"),
        Some(path) => PathBuf::from(path),
    };
    let tailscale = if tailscale {
        fake.script("tailscale", TAILSCALE)
    } else {
        PathBuf::from("/nonexistent/drydock-test/tailscale")
    };
    // Answers with the knob `id-out`, else with the number of the account that owns `HOME`.
    let uid = fs::metadata(HOME).unwrap().uid();
    let id = format!("#!/bin/sh\ncat \"$(dirname \"$0\")/id-out\" 2>/dev/null || echo {uid}\n");
    let runner = runner_of(&[
        ("DRYDOCK_SH", &fake.script("sh", SH)),
        ("DRYDOCK_NIX", &nix),
        ("DRYDOCK_TAILSCALE", &tailscale),
        ("DRYDOCK_ID", &fake.script("id", &id)),
        ("DRYDOCK_GIT", &fake.git()),
        ("DRYDOCK_CURL", &fake.script("curl", CURL)),
    ]);
    let workdir = Workdir::new(fake.path().parent().unwrap().join("work"));
    fs::write(fake.path().with_file_name("tailscale-out"), "100.64.0.1\n").unwrap();
    fs::write(fake.path().with_file_name("lock-out"), main_lock(MAIN_DATE)).unwrap();
    Rig {
        fake,
        store,
        workdir,
        runner,
        item,
    }
}

fn notes(events: &[Event]) -> Vec<&str> {
    (events.iter())
        .filter_map(|e| match e {
            Event::Note { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

fn files_under(folder: &Path) -> Vec<PathBuf> {
    (fs::read_dir(folder).unwrap())
        .flat_map(|entry| {
            let path = entry.unwrap().path();
            if path.is_dir() {
                files_under(&path)
            } else {
                vec![path]
            }
        })
        .collect()
}

fn row(account: Account, verb: Verb, target: &str) -> Step {
    Step {
        account,
        verb,
        target: target.to_owned(),
        undo: None,
        footnote: None,
        server: None,
    }
}

impl Rig {
    fn mac(&self, profiles: Option<&[Profile]>, packages: Option<&[&str]>) -> Mac {
        Mac {
            profiles: profiles.map(<[Profile]>::to_vec),
            packages: packages.map(|words| {
                (words.iter())
                    .map(|w| Package::try_from((*w).to_owned()).unwrap())
                    .collect()
            }),
            address: AddressGiven::Keep,
            user: "test1".to_owned(),
            home: HOME.to_owned(),
            file: self.file(),
        }
    }

    fn engine(&self) -> Engine<'_> {
        Engine::new(&self.runner, &self.store, &self.workdir, &self.item)
    }

    // The Mac of `profiles` whose home is the stand-in git's, with git's name and email where
    // Home Manager writes them.
    fn mac_with_git(&self, profiles: &[Profile]) -> Mac {
        let home = self.fake.git_home();
        fs::create_dir_all(home.join(".config/git")).unwrap();
        fs::write(home.join(".config/git/config"), GIT_SET).unwrap();
        Mac {
            home: home.display().to_string(),
            ..self.mac(Some(profiles), None)
        }
    }

    fn plan(&self, mac: &Mac) -> Result<Plan> {
        self.engine().plan_mac(mac)
    }

    fn run(&self, mac: &Mac) -> (Ending, Vec<Event>) {
        let plan = self.plan(mac).unwrap();
        let mut events = Vec::new();
        let ending = (self.engine())
            .run_mac(mac, &plan, &mut |e| events.push(e), &|| false)
            .unwrap();
        (ending, events)
    }

    fn by_hand(&self, args: &[&str]) {
        let out = std::process::Command::new(self.fake.path())
            .args(args)
            .output()
            .unwrap();
        assert!(out.status.success());
    }

    fn knob(&self, name: &str, text: &str) {
        fs::write(self.fake.path().with_file_name(name), text).unwrap();
    }

    fn recorded(&self, name: &str) -> String {
        self.fake.recorded(name).unwrap_or_default()
    }

    // The values the last switch was given.
    fn values(&self) -> Value {
        serde_json::from_str(&self.recorded("sh-values")).unwrap()
    }

    // Where this rig's Mac keeps its lists: in the folder of its stand-ins, never the real home.
    fn file(&self) -> PathBuf {
        self.fake
            .path()
            .with_file_name("config/drydock/toolchain.json")
    }

    fn lists(&self) -> Option<MacFile> {
        let text = fs::read_to_string(self.file()).ok()?;
        Some(serde_json::from_str(&text).unwrap())
    }

    fn keep(&self, text: &str) {
        fs::create_dir_all(self.file().parent().unwrap()).unwrap();
        fs::write(self.file(), text).unwrap();
    }

    // The plan's row for the file, which is there when a run would write it.
    fn lists_row(&self) -> Step {
        row(
            Account::Mac,
            Verb::Record,
            &format!("lists: {}", self.file().display()),
        )
    }

    fn marker(&self) -> Option<String> {
        fs::read_to_string(self.workdir.root().join("toolchain.applied")).ok()
    }
}

#[test]
fn a_mac_dry_run_prints_its_plan_as_lines_or_json_and_writes_nothing() {
    let rig = rig();
    let action = rig.mac_with_git(&[Profile::Desk, Profile::Private, Profile::Identity]);
    let calls = rig.recorded("count");
    let dry_run = |json| {
        let request = Request {
            action: action.clone(),
            dry_run: true,
            yes: true,
            json,
        };
        let mut out = Vec::new();
        let done = drive(
            &request,
            &rig.runner,
            &rig.engine(),
            false,
            &mut Cursor::new(""),
            &mut out,
        );
        assert!(done.is_ok(), "{done:?}");
        String::from_utf8(out).unwrap()
    };

    let (text, json) = (dry_run(false), dry_run(true));

    assert_eq!(
        text,
        format!(
            "Toolchain of this Mac\n1. this Mac record lists: {}\n2. this Mac record git: Test One <test1@example.com>\n3. this Mac install toolchain: base, desk, private, identity · versions from 17 Dec\n",
            rig.file().display()
        )
    );
    let rows: Value = serde_json::from_str(&json).unwrap();
    assert_eq!(rows["steps"][1]["account"], "mac");
    assert_eq!(rig.lists(), None);
    assert!(!rig.file().parent().unwrap().exists());
    assert_eq!(rig.recorded("count"), calls);
    assert!(!rig.workdir.root().join("toolchain").exists());
    assert_eq!(rig.marker(), None);
    assert_eq!(rig.recorded("sh-calls"), "");
    assert!(!rig.fake.git_home().join(".gitconfig").exists());
}

#[test]
fn a_mac_run_given_yes_switches_without_asking() {
    let rig = rig();
    let request = Request {
        action: rig.mac(None, None),
        dry_run: false,
        yes: true,
        json: false,
    };

    let done = drive(
        &request,
        &rig.runner,
        &rig.engine(),
        false,
        &mut Cursor::new(""),
        &mut Vec::new(),
    );

    assert!(done.is_ok(), "{done:?}");
    assert_eq!(rig.recorded("sh-calls").lines().count(), 1);
    assert!(rig.marker().is_some());
}

#[test]
fn a_plan_records_the_file_when_its_lists_change_and_says_how_the_switch_moves_the_toolchain() {
    let rig = rig();
    let first = rig.plan(&rig.mac(None, None)).unwrap();
    rig.run(&rig.mac(None, None));
    let again = rig.plan(&rig.mac(None, None)).unwrap();
    let changed = rig.plan(&rig.mac(None, Some(&["jq"]))).unwrap();

    let record = rig.lists_row();
    assert_eq!(first.title, "Toolchain of this Mac");
    assert_eq!(
        first.steps,
        [
            record.clone(),
            row(
                Account::Mac,
                Verb::Install,
                "toolchain: base · versions from 17 Dec"
            )
        ]
    );
    assert_eq!(
        again.steps,
        [row(
            Account::Mac,
            Verb::Check,
            "toolchain: base · versions from 17 Dec (unchanged)"
        )]
    );
    let verbs: Vec<_> = changed.steps.iter().map(|s| (&s.target, s.verb)).collect();
    assert_eq!(verbs[0], (&record.target, Verb::Record));
    assert_eq!(verbs[1].1, Verb::Change);
}

// When the carried lock's packages were committed, which moves with every update of the pins.
fn carried() -> u64 {
    let lock: Value = serde_json::from_slice(drydock::toolchain_tree::lock()).unwrap();
    lock["nodes"]["nixpkgs"]["locked"]["lastModified"]
        .as_u64()
        .unwrap()
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs()
}

// Main's lock with `edit` made to it.
fn edited(edit: impl Fn(&mut Value)) -> String {
    let mut lock: Value = serde_json::from_str(&main_lock(MAIN_DATE)).unwrap();
    edit(&mut lock);
    lock.to_string()
}

#[test]
fn a_plan_names_the_pin_main_serves_by_its_day_or_says_why_it_kept_the_carried_one() {
    let kept = |why: &str| {
        format!(
            "toolchain: base · versions from {} ({why}: kept the newest known)",
            date_of(carried())
        )
    };
    let refused = |reason: &str| kept(&format!("main's pin was refused ({reason})"));
    let incomplete = refused("an input lacks a full revision, hash or date");
    let hm = |field: &str| format!("/nodes/home-manager/locked/{field}");
    let agents = |field: &str| format!("/nodes/nixpkgs-agents/locked/{field}");
    let young = "an input is newer than its hold (3 days, 1 for the agents' nixpkgs)";
    for (case, served, status, target) in [
        (
            "main's lock",
            main_lock(MAIN_DATE),
            "0",
            "toolchain: base · versions from 17 Dec".to_owned(),
        ),
        (
            "a captive portal's page",
            "<html><body>Sign in to the network</body></html>".to_owned(),
            "0",
            refused("it is not a lock"),
        ),
        (
            "another owner in nixpkgs' locked",
            edited(|l| l["nodes"]["nixpkgs"]["locked"]["owner"] = "someone".into()),
            "0",
            refused("its inputs are not drydock's"),
        ),
        (
            "a short revision",
            edited(|l| *l.pointer_mut(&hm("rev")).unwrap() = "abc123".into()),
            "0",
            incomplete.clone(),
        ),
        (
            "a hash of another kind",
            edited(|l| *l.pointer_mut(&hm("narHash")).unwrap() = "md5-AAAA".into()),
            "0",
            incomplete.clone(),
        ),
        (
            "no date",
            edited(|l| {
                l.pointer_mut("/nodes/home-manager/locked")
                    .unwrap()
                    .as_object_mut()
                    .unwrap()
                    .remove("lastModified");
            }),
            "0",
            incomplete,
        ),
        (
            "a lock not quite 3 days old",
            main_lock(now() - 3 * 86_400 + 600),
            "0",
            refused(young),
        ),
        (
            "the agents' nixpkgs 2 days old",
            edited(|l| {
                *l.pointer_mut(&agents("lastModified")).unwrap() = (now() - 2 * 86_400).into()
            }),
            "0",
            "toolchain: base · versions from 17 Dec".to_owned(),
        ),
        (
            "the agents' nixpkgs not quite 1 day old",
            edited(|l| {
                *l.pointer_mut(&agents("lastModified")).unwrap() = (now() - 86_400 + 600).into()
            }),
            "0",
            refused(young),
        ),
        (
            "main out of reach",
            String::new(),
            "6",
            kept("main could not be reached"),
        ),
    ] {
        let rig = rig();
        rig.knob("lock-out", &served);
        rig.knob("lock-status", status);

        let plan = rig.plan(&rig.mac(None, None)).unwrap();

        assert_eq!(
            plan.steps[1],
            row(Account::Mac, Verb::Install, &target),
            "{case}"
        );
    }
}

#[test]
fn out_of_reach_of_main_a_mac_switches_to_the_newer_of_the_pin_it_switched_to_and_the_carried_one()
{
    let carried_lock = String::from_utf8(drydock::toolchain_tree::lock().to_vec()).unwrap();
    let newer = main_lock(now() - 3 * 86_400 - 60);
    // (case, the lock the last switch was given, what the tree holds of it after, what is switched
    // to)
    let older = main_lock(carried() - 86_400);
    let edited = main_lock(now() - 3 * 86_400 - 120);
    for (case, switched, held, wanted) in [
        ("a newer pin", &newer, &newer, &newer),
        ("an older pin", &older, &older, &carried_lock),
        (
            "a lock edited after the switch",
            &newer,
            &edited,
            &carried_lock,
        ),
    ] {
        let rig = rig();
        rig.knob("lock-out", switched);
        rig.run(&rig.mac(None, None));
        let lock = rig.workdir.root().join("toolchain/flake.lock");
        fs::write(&lock, held).unwrap();
        rig.knob("lock-status", "6");

        rig.run(&rig.mac(None, None));

        assert_eq!(&fs::read_to_string(&lock).unwrap(), wanted, "{case}");
    }
}

#[test]
fn a_plan_and_its_run_on_one_engine_read_main_once_over_https_alone() {
    let rig = rig();
    let engine = rig.engine();
    let plan = engine.plan_mac(&rig.mac(None, None)).unwrap();

    let ending = engine
        .run_mac(&rig.mac(None, None), &plan, &mut |_| {}, &|| false)
        .unwrap();

    assert_eq!(ending, Ending::Done);
    assert_eq!(
        rig.recorded("lock-reads"),
        "--disable --silent --fail --proto =https --max-time 20 --max-filesize 1000000 \
         https://raw.githubusercontent.com/btimothy-har/drydock/main/toolchain/flake.lock\n"
    );
}

#[test]
fn a_screen_reads_main_again_at_each_plan_and_its_run_shares_the_read_of_its_plan() {
    let rig = rig();
    let mut workers = Workers::new();
    let mac = rig.mac(None, None);
    let first = rig.engine().with_main_pin(workers.plan_main_pin());
    first.plan_mac(&mac).unwrap();
    let second = rig.engine().with_main_pin(workers.plan_main_pin());
    let plan = second.plan_mac(&mac).unwrap();

    let run = rig.engine().with_main_pin(workers.main_pin());
    run.run_mac(&mac, &plan, &mut |_| {}, &|| false).unwrap();

    assert_eq!(rig.recorded("lock-reads").lines().count(), 2);
}

#[test]
fn a_curl_that_cannot_start_fails_the_plan_and_the_next_plan_reads_main_again() {
    let rig = rig();
    let engine = rig.engine();
    let curl = rig.fake.path().with_file_name("curl");
    fs::remove_file(&curl).unwrap();

    let failed = engine.plan_mac(&rig.mac(None, None)).unwrap_err();
    rig.fake.script("curl", CURL);
    let plan = engine.plan_mac(&rig.mac(None, None)).unwrap();

    assert_eq!(failed.to_string(), "cannot run curl");
    assert_eq!(
        plan.steps[1],
        row(
            Account::Mac,
            Verb::Install,
            "toolchain: base · versions from 17 Dec"
        )
    );
}

#[test]
fn a_run_records_the_lists_then_switches_the_tree_with_its_values_and_leaves_the_marker() {
    let rig = rig();
    let calls = rig.recorded("count");
    let stale = rig.workdir.root().join("toolchain/profiles/old.nix");
    fs::create_dir_all(stale.parent().unwrap()).unwrap();
    fs::write(&stale, "{ }").unwrap();

    let (ending, events) = rig.run(&rig.mac(Some(&[Profile::Desk, Profile::Base]), Some(&["jq"])));

    assert_eq!(story(&events), "start 0, done 0, start 1, done 1, Done");
    assert_eq!(ending, Ending::Done);
    let kept = fs::read_to_string(rig.file()).unwrap();
    assert_eq!(
        serde_json::from_str::<Value>(&kept).unwrap(),
        json!({"profiles": ["desk"], "packages": ["jq"]})
    );
    let mode = fs::metadata(rig.file()).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let folder = fs::metadata(rig.file().parent().unwrap()).unwrap();
    assert_eq!(folder.permissions().mode() & 0o777, 0o700);
    assert_eq!(rig.recorded("count"), calls);
    let tree = rig.workdir.root().join("toolchain");
    assert!(!stale.exists());
    let mode = fs::metadata(&tree).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    assert_eq!(
        fs::read_to_string(tree.join("flake.lock")).unwrap(),
        main_lock(MAIN_DATE)
    );
    assert_eq!(
        rig.recorded("sh-calls"),
        format!("{}\n", tree.join("toolchain.sh").display())
    );
    assert_eq!(rig.recorded("sh-detached"), rig.recorded("sh-calls"));
    assert_eq!(
        rig.values(),
        json!({
            "version": 1,
            "user": "test1",
            "home": HOME,
            "profiles": ["base", "desk"],
            "packages": ["jq"],
            "private": null,
        })
    );
    let marker = rig.marker().unwrap();
    let values = drydock_core::sha256::sha256_hex(rig.recorded("sh-values").as_bytes());
    assert_eq!(
        marker,
        format!(
            "{}\n{values}\n",
            drydock::toolchain_tree::name_with(main_lock(MAIN_DATE).as_bytes()).as_str()
        )
    );
    assert_eq!(rig.recorded("tailscale-calls"), "");
}

#[test]
fn an_unchanged_toolchain_is_not_switched_again() {
    let rig = rig();
    rig.run(&rig.mac(None, None));

    let (ending, _) = rig.run(&rig.mac(None, None));

    assert_eq!(ending, Ending::Done);
    assert_eq!(rig.recorded("sh-calls").lines().count(), 1);
}

#[test]
fn a_switch_that_ends_well_shows_its_warnings_and_nothing_else_it_said() {
    let warned = "toolchain.sh: warning: removing old generations failed; the switch is done";
    let said = format!("Starting Home Manager activation\n{warned}\n");
    for (case, says, told) in [
        ("a switch that warns", said.as_str(), vec![warned]),
        ("a quiet switch", "", vec![]),
    ] {
        let rig = rig();
        rig.knob("sh-says", says);

        let (ending, events) = rig.run(&rig.mac(None, None));

        assert_eq!(ending, Ending::Done, "{case}");
        assert_eq!(notes(&events), told, "{case}");
    }
}

#[test]
fn a_failed_switch_keeps_the_recorded_lists_leaves_no_marker_and_says_why() {
    for with_packages in [true, false] {
        let rig = rig();
        let hint = format!(
            r#"{} holds the packages jq, and a name Nix does not know fails the switch: give the right ones with drydock toolchain --local --package <name>, or edit "packages" in that file"#,
            rig.file().display()
        );
        let (packages, said) = match with_packages {
            true => (Some(&["jq"][..]), vec![hint.as_str()]),
            false => (None, vec![]),
        };
        rig.run(&rig.mac(None, None));
        // The status a server's lock gives, which on the Mac is the switch's own.
        rig.knob("sh-fails", "99");

        let (ending, events) = rig.run(&rig.mac(Some(&[Profile::Desk]), packages));

        assert_eq!(ending, Ending::Failed);
        assert_eq!(
            what_failed(&events),
            "the toolchain switch failed (status 99): error: boom"
        );
        assert_eq!(notes(&events), said);
        assert_eq!(rig.marker(), None);
        assert_eq!(rig.lists().unwrap().profiles, [Profile::Desk]);
        assert_eq!(
            rig.plan(&rig.mac(None, None)).unwrap().steps,
            [row(
                Account::Mac,
                Verb::Install,
                "toolchain: base, desk · versions from 17 Dec"
            )]
        );
    }
}

#[test]
fn private_gives_the_switch_the_address_tailscale_gives_and_the_files_port_and_forwards() {
    let rig = rig();
    rig.run(&rig.mac(Some(&[Profile::Private]), None));
    let defaults = rig.values()["private"].clone();
    rig.keep(r#"{"profiles": ["private"], "port": 2200, "forwards": ["localhost:*"]}"#);

    rig.run(&rig.mac(None, None));

    assert_eq!(defaults, json!({"address": "100.64.0.1", "forwards": []}));
    assert_eq!(
        rig.values()["private"],
        json!({"address": "100.64.0.1", "port": 2200, "forwards": ["localhost:*"]})
    );
    assert_eq!(
        rig.recorded("tailscale-calls"),
        "ip -4\nip -4\nip -4\nip -4\n"
    );
    // Every file the stand-ins keep, the vault's items among them, beside the knobs and the
    // tree drydock hands the switch.
    let kept: Vec<String> = files_under(rig.fake.path().parent().unwrap())
        .into_iter()
        .filter(|path| !path.starts_with(rig.workdir.root()))
        .filter(|path| !path.ends_with("tailscale-out") && !path.ends_with("sh-values"))
        .filter(|path| fs::read_to_string(path).is_ok_and(|text| text.contains("100.64.0.1")))
        .map(|path| path.display().to_string())
        .collect();
    assert_eq!(kept, Vec::<String>::new());
}

#[test]
fn the_address_of_the_sshd_is_the_one_given_else_the_files_else_tailscales() {
    let private = |address: Option<&str>| match address {
        Some(address) => format!(r#"{{"profiles":["private"],"address":"{address}"}}"#),
        None => r#"{"profiles":["private"]}"#.to_owned(),
    };
    let set =
        |address: &str| AddressGiven::Set(ListenAddress::try_from(address.to_owned()).unwrap());
    // (case, Tailscale is installed, the file before, the address given, the address the switch
    // is given, the address the file keeps)
    for (case, installed, before, given, switched, kept) in [
        (
            "the file's",
            false,
            private(Some("192.0.2.7")),
            AddressGiven::Keep,
            "192.0.2.7",
            Some("192.0.2.7"),
        ),
        (
            "the file's, in IPv6",
            false,
            private(Some("2001:db8::7")),
            AddressGiven::Keep,
            "2001:db8::7",
            Some("2001:db8::7"),
        ),
        (
            "given over the file's",
            false,
            private(Some("192.0.2.7")),
            set("2001:db8::1"),
            "2001:db8::1",
            Some("2001:db8::1"),
        ),
        (
            "given where the file has none",
            false,
            private(None),
            set("192.0.2.8"),
            "192.0.2.8",
            Some("192.0.2.8"),
        ),
        (
            "cleared",
            true,
            private(Some("192.0.2.7")),
            AddressGiven::Clear,
            "100.64.0.1",
            None,
        ),
    ] {
        let rig = rig_with(None, installed);
        rig.keep(&before);

        let (ending, _) = rig.run(&Mac {
            address: given,
            ..rig.mac(None, None)
        });

        assert_eq!(ending, Ending::Done, "{case}");
        assert_eq!(rig.values()["private"]["address"], switched, "{case}");
        assert_eq!(
            (rig.lists().unwrap().address).map(|address| address.to_string()),
            kept.map(str::to_owned),
            "{case}"
        );
        // Tailscale is asked only when the Mac has no address of its own.
        assert_eq!(
            rig.recorded("tailscale-calls").is_empty(),
            kept.is_some(),
            "{case}"
        );
    }
}

#[test]
fn a_change_of_the_address_alone_records_the_lists_and_changes_the_switch() {
    let rig = rig();
    rig.keep(r#"{"profiles":["private"]}"#);
    rig.run(&rig.mac(None, None));
    let address = ListenAddress::try_from("192.0.2.7".to_owned()).unwrap();

    let plan = rig.plan(&Mac {
        address: AddressGiven::Set(address),
        ..rig.mac(None, None)
    });

    let verbs: Vec<Verb> = plan.unwrap().steps.iter().map(|step| step.verb).collect();
    assert_eq!(verbs, [Verb::Record, Verb::Change]);
}

#[test]
fn without_private_tailscale_is_neither_needed_nor_run() {
    let rig = rig_with(None, false);

    let (ending, _) = rig.run(&rig.mac(Some(&[Profile::Desk]), None));

    assert_eq!(ending, Ending::Done);
    assert_eq!(rig.values()["private"], Value::Null);
}

#[test]
fn an_address_tailscale_cannot_give_refuses_the_plan_and_nothing_is_written() {
    let no_address =
        "Tailscale gave no address of this Mac: sign in to the Tailscale app, then run again";
    let missing = "the profile private needs the Tailscale app and its command \"tailscale\" on drydock's PATH (https://tailscale.com/download/mac, then turn on its command line in the app's settings); or set DRYDOCK_TAILSCALE to where it is";
    let outside = |address: &str| {
        format!(
            "Tailscale gave {address}, which is not one of Tailscale's addresses (100.64.0.0/10): the profile private listens on this Mac's Tailscale address only"
        )
    };
    let cases = [
        ("there", true, "100.64.0.1\n", "1", no_address.to_owned()),
        (
            "not an address",
            true,
            "Logged out.\n",
            "0",
            no_address.to_owned(),
        ),
        ("the wildcard", true, "0.0.0.0\n", "0", outside("0.0.0.0")),
        (
            "another network's",
            true,
            "192.0.2.1\n",
            "0",
            outside("192.0.2.1"),
        ),
        (
            "just below",
            true,
            "100.63.255.255\n",
            "0",
            outside("100.63.255.255"),
        ),
        (
            "just above",
            true,
            "100.128.0.1\n",
            "0",
            outside("100.128.0.1"),
        ),
        (
            "another first octet",
            true,
            "10.64.0.1\n",
            "0",
            outside("10.64.0.1"),
        ),
        ("not installed", false, "", "0", missing.to_owned()),
    ];
    for (case, installed, out, status, refused) in cases {
        let rig = rig_with(None, installed);
        rig.knob("tailscale-out", out);
        rig.knob("tailscale-status", status);

        let error = rig
            .plan(&rig.mac(Some(&[Profile::Private]), None))
            .unwrap_err();

        assert_eq!(error.to_string(), refused, "{case}");
        assert_eq!(rig.lists(), None, "{case}");
    }
}

#[test]
fn without_a_nix_that_runs_the_plan_and_the_run_are_refused_before_anything_is_read() {
    // The stand-in nix, left without its execute bit, or a path with nothing there.
    for missing in [false, true] {
        let rig = rig_with(missing.then_some("/nonexistent/drydock-test/nix"), true);
        let nix = match missing {
            true => PathBuf::from("/nonexistent/drydock-test/nix"),
            false => rig.fake.path().with_file_name("nix"),
        };
        if !missing {
            fs::set_permissions(&nix, fs::Permissions::from_mode(0o644)).unwrap();
        }
        let nix = nix.display();
        let calls = rig.recorded("count");
        let shown = Plan {
            title: String::new(),
            steps: Vec::new(),
        };

        let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
        let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

        let refused = format!(
            "Nix is not installed at {nix}, where toolchain.sh runs it: install it from https://nixos.org/download/; or set DRYDOCK_NIX to the absolute path of nix"
        );
        assert_eq!(planned.to_string(), refused, "{nix}");
        assert_eq!(ran.unwrap_err().to_string(), refused, "{nix}");
        assert_eq!(rig.recorded("count"), calls, "{nix}");
        assert!(!rig.workdir.root().exists(), "{nix}");
    }
}

#[test]
fn a_run_as_root_or_with_another_accounts_home_is_refused_before_anything_is_read() {
    let uid = fs::metadata(HOME).unwrap().uid();
    let as_root = "drydock toolchain --local switches the toolchain of the account that runs it, never root's: run it as your own account, without sudo";
    let other = format!(
        "HOME ({HOME}) is not a folder of the account running drydock: run drydock toolchain --local as the account whose home it is"
    );
    for (id, refused) in [("0", as_root.to_owned()), (&(uid + 1).to_string(), other)] {
        let rig = rig();
        rig.knob("id-out", &format!("{id}\n"));
        let calls = rig.recorded("count");
        let shown = Plan {
            title: String::new(),
            steps: Vec::new(),
        };

        let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
        let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

        assert_eq!(planned.to_string(), refused, "{id}");
        assert_eq!(ran.unwrap_err().to_string(), refused, "{id}");
        assert_eq!(rig.recorded("count"), calls, "{id}");
        assert!(!rig.workdir.root().exists(), "{id}");
    }
}

#[test]
fn a_switch_an_earlier_drydock_left_running_refuses_the_plan_and_the_run() {
    let rig = rig();
    rig.run(&rig.mac(None, None));
    let shown = rig.plan(&rig.mac(None, None)).unwrap();
    let out = fs::File::create(rig.workdir.root().join("toolchain.out")).unwrap();
    out.lock().unwrap();

    let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
    let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

    let refused = "a toolchain switch an earlier drydock started is still running on this Mac: run the same command again when it ends";
    assert_eq!(planned.to_string(), refused);
    assert_eq!(ran.unwrap_err().to_string(), refused);
    assert!(rig.marker().is_some());
    assert_eq!(rig.recorded("sh-calls").lines().count(), 1);
}

#[test]
fn while_another_drydock_works_the_plan_and_the_run_are_refused() {
    let rig = rig();
    let shown = rig.plan(&rig.mac(None, None)).unwrap();
    let _held = rig.workdir.lock().unwrap();

    let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
    let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

    let refused = "another drydock is working on this machine: wait for it to finish";
    assert_eq!(planned.to_string(), refused);
    assert_eq!(ran.unwrap_err().to_string(), refused);
    assert_eq!(
        (rig.lists(), rig.recorded("sh-calls")),
        (None, String::new())
    );
}

#[test]
fn a_stop_ends_the_run_where_it_is_heard_and_switches_nothing_after_it() {
    for (case, heard_from, recorded) in [
        ("before the record", 0, false),
        ("after the record", 1, true),
    ] {
        let rig = rig();
        let desk = rig.mac(Some(&[Profile::Desk]), None);
        let shown = rig.plan(&desk).unwrap();
        let asked = std::cell::Cell::new(0);
        let stop = || {
            asked.set(asked.get() + 1);
            asked.get() > heard_from
        };

        let ending = (rig.engine())
            .run_mac(&desk, &shown, &mut |_| {}, &stop)
            .unwrap();

        assert_eq!(ending, Ending::Stopped, "{case}");
        assert_eq!(rig.lists().is_some(), recorded, "{case}");
        assert_eq!(rig.recorded("sh-calls"), "", "{case}");
        assert_eq!(rig.marker(), None, "{case}");
    }
}

#[test]
fn identity_sets_gits_name_and_email_in_a_plain_gitconfig_before_the_switch_and_keeps_the_rest() {
    // Git's name and email in ~/.config/git/config, where Home Manager writes them, and
    // ~/.gitconfig without them that holds the 1Password app's signing: a plain file, or a link
    // into the Nix store as an earlier Home Manager generation leaves it, which the switch
    // removes, and which may hold them already; or a plain file that gives the name twice.
    let set = "[gpg]\n\tformat = ssh\n[user]\n\tname = Test One\n\temail = test1@example.com\n";
    let gpg = "[gpg]\n\tformat = ssh\n";
    let twice = "[gpg]\n\tformat = ssh\n[user]\n\tname = Test One\n[user]\n\tname = Test One\n";
    let once =
        "[gpg]\n\tformat = ssh\n[user]\n[user]\n\tname = Test One\n\temail = test1@example.com\n";
    for (case, held, link, after) in [
        ("a plain file", gpg, false, set),
        ("a link", gpg, true, set),
        ("a link that holds them already", set, true, set),
        ("a plain file that gives the name twice", twice, false, once),
    ] {
        let rig = rig();
        let identity = rig.mac_with_git(&[Profile::Identity]);
        let home = rig.fake.git_home();
        let stored = home.join("store-gitconfig");
        fs::write(&stored, held).unwrap();
        if link {
            std::os::unix::fs::symlink(&stored, home.join(".gitconfig")).unwrap();
        } else {
            fs::copy(&stored, home.join(".gitconfig")).unwrap();
        }

        let plan = rig.plan(&identity).unwrap();
        let (ending, _) = rig.run(&identity);

        assert_eq!(
            plan.steps,
            [
                rig.lists_row(),
                row(
                    Account::Mac,
                    Verb::Record,
                    "git: Test One <test1@example.com>"
                ),
                row(
                    Account::Mac,
                    Verb::Install,
                    "toolchain: base, identity · versions from 17 Dec"
                ),
            ],
            "{case}"
        );
        assert_eq!(ending, Ending::Done, "{case}");
        let gitconfig = home.join(".gitconfig");
        assert!(
            fs::symlink_metadata(&gitconfig).unwrap().is_file(),
            "{case}"
        );
        assert_eq!(fs::read_to_string(&gitconfig).unwrap(), after, "{case}");
        assert_eq!(fs::read_to_string(&stored).unwrap(), held, "{case}");
        assert!(
            !rig.workdir.root().join("gitconfig.edit").exists(),
            "{case}"
        );
        assert_eq!(rig.values()["profiles"], json!(["base"]), "{case}");
        assert_eq!(rig.values().get("identity"), None, "{case}");
    }
}

#[test]
fn a_plain_gitconfig_that_holds_gits_name_and_email_is_left_as_it_is() {
    let rig = rig();
    let identity = rig.mac_with_git(&[Profile::Identity]);
    let gitconfig = rig.fake.git_home().join(".gitconfig");
    fs::write(&gitconfig, GIT_SET).unwrap();
    let before = fs::metadata(&gitconfig).unwrap().ino();

    let (ending, _) = rig.run(&identity);

    assert_eq!(ending, Ending::Done);
    assert_eq!(fs::metadata(&gitconfig).unwrap().ino(), before);
    assert_eq!(fs::read_to_string(&gitconfig).unwrap(), GIT_SET);
}

#[test]
fn what_a_run_cut_short_while_git_edited_left_is_cleared_and_the_run_goes_ahead() {
    let rig = rig();
    let identity = rig.mac_with_git(&[Profile::Identity]);
    let scratch = rig.workdir.root().join("gitconfig.edit");
    fs::create_dir_all(rig.workdir.root()).unwrap();
    fs::write(&scratch, "[core]\n\teditor = vi\n").unwrap();
    fs::write(scratch.with_extension("edit.lock"), "").unwrap();

    let (ending, _) = rig.run(&identity);

    assert_eq!(ending, Ending::Done);
    let gitconfig = rig.fake.git_home().join(".gitconfig");
    assert_eq!(fs::read_to_string(gitconfig).unwrap(), GIT_SET);
    assert!(!scratch.exists() && !scratch.with_extension("edit.lock").exists());
}

#[test]
fn identity_without_gits_name_and_email_refuses_the_mac_plan() {
    let rig = rig();
    let identity = Mac {
        home: rig.fake.git_home().display().to_string(),
        ..rig.mac(Some(&[Profile::Identity]), None)
    };

    let refused = rig.plan(&identity).unwrap_err();

    assert_eq!(
        refused.to_string(),
        r#"the profile identity takes the name and email of git on this Mac, and git has none: run git config --global user.name "<your name>" and git config --global user.email <your email>, then run again"#
    );
}

#[test]
fn a_file_that_is_not_lists_refuses_the_plan_and_the_run_naming_the_file_and_the_place() {
    let rig = rig();
    let shown = rig.plan(&rig.mac(None, None)).unwrap();
    let file = rig.file().display().to_string();
    for (case, text, said) in [
        (
            "an unknown field",
            r#"{"profile": ["desk"]}"#,
            "unknown field `profile`, expected one of `profiles`, `packages`, `address`, `port`, `forwards` at line 1 column 10",
        ),
        (
            "an address of every interface",
            r#"{"address": "0.0.0.0"}"#,
            r#"address "0.0.0.0" must be one specific address, not 0.0.0.0 or :: at line 1 column 22"#,
        ),
        (
            "a truncated file",
            "{\"profiles\": [",
            "EOF while parsing a list at line 1 column 14",
        ),
    ] {
        rig.keep(text);

        let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
        let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

        let refused = format!("{file}: {said}");
        assert_eq!(planned.to_string(), refused, "{case}");
        assert_eq!(ran.unwrap_err().to_string(), refused, "{case}");
        assert_eq!(fs::read_to_string(rig.file()).unwrap(), text, "{case}");
        assert_eq!(rig.recorded("sh-calls"), "", "{case}");
    }
}

#[test]
fn a_file_that_exists_but_cannot_be_read_refuses_the_plan_and_the_run_and_is_not_replaced() {
    let rig = rig();
    let shown = rig.plan(&rig.mac(None, None)).unwrap();
    fs::create_dir_all(rig.file()).unwrap();

    let planned = rig.plan(&rig.mac(None, None)).unwrap_err();
    let ran = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

    for refused in [planned, ran.unwrap_err()] {
        let said = refused.to_string();
        assert!(
            said.starts_with(&format!("cannot read {}: ", rig.file().display())),
            "{said}"
        );
    }
    assert!(rig.file().is_dir());
    assert_eq!(rig.recorded("sh-calls"), "");
}

#[test]
fn a_plan_that_changed_since_it_was_shown_is_refused_and_nothing_is_done() {
    let rig = rig();
    let shown = rig.plan(&rig.mac(None, None)).unwrap();
    rig.keep(r#"{"profiles": ["desk"]}"#);

    let refused = (rig.engine()).run_mac(&rig.mac(None, None), &shown, &mut |_| {}, &|| false);

    assert_eq!(
        refused.unwrap_err().to_string(),
        "the plan changed since it was shown; nothing was done: open it again"
    );
    assert_eq!(rig.recorded("sh-calls"), "");
}

#[test]
fn an_item_mac_left_in_the_vault_is_neither_read_nor_changed() {
    let rig = rig();
    rig.by_hand(&mac_by_hand("mac desk1", &["private.port[text]=70000"]));
    let calls = rig.recorded("count");

    let (ending, _) = rig.run(&rig.mac(Some(&[Profile::Desk]), None));

    assert_eq!(ending, Ending::Done);
    assert_eq!(rig.lists().unwrap().profiles, [Profile::Desk]);
    assert_eq!(rig.recorded("count"), calls);
}

#[test]
fn given_lists_replace_the_recorded_ones_and_left_out_ones_stay_in_the_file() {
    let held = r#"{"profiles":["desk"],"packages":["jq"]}"#;
    let private = r#"{"profiles":["private"],"port":2200,"forwards":["localhost:*"]}"#;
    // (case, the file before, the lists given, the file after, the profiles the switch is given)
    for (case, before, given, after, switched) in [
        (
            "no file and no lists",
            None,
            (None, None),
            json!({}),
            json!(["base"]),
        ),
        (
            "nothing given",
            Some(held),
            (None, None),
            json!({"profiles": ["desk"], "packages": ["jq"]}),
            json!(["base", "desk"]),
        ),
        (
            "packages given",
            Some(held),
            (None, Some(&["ripgrep"][..])),
            json!({"profiles": ["desk"], "packages": ["ripgrep"]}),
            json!(["base", "desk"]),
        ),
        (
            "profiles given",
            Some(held),
            (Some(&[Profile::Private][..]), None),
            json!({"profiles": ["private"], "packages": ["jq"]}),
            json!(["base", "private"]),
        ),
        (
            "the port and forwards of the file",
            Some(private),
            (None, Some(&["jq"][..])),
            json!({"profiles": ["private"], "packages": ["jq"], "port": 2200, "forwards": ["localhost:*"]}),
            json!(["base", "private"]),
        ),
    ] {
        let rig = rig();
        if let Some(text) = before {
            rig.keep(text);
        }
        let given = rig.mac(given.0, given.1);

        let (ending, _) = rig.run(&given);

        assert_eq!(ending, Ending::Done, "{case}");
        let kept = fs::read_to_string(rig.file()).unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&kept).unwrap(),
            after,
            "{case}"
        );
        assert_eq!(rig.values()["profiles"], switched, "{case}");
        let packages = after.get("packages").cloned().unwrap_or(json!([]));
        assert_eq!(rig.values()["packages"], packages, "{case}");
        let private = &rig.values()["private"];
        assert_eq!(
            private["port"],
            after.get("port").cloned().unwrap_or(Value::Null),
            "{case}"
        );
        let forwards = after.get("forwards").cloned().unwrap_or(json!([]));
        assert_eq!(
            private.get("forwards").cloned().unwrap_or(json!([])),
            forwards,
            "{case}"
        );
        if let Some(text) = before
            && serde_json::from_str::<Value>(text).unwrap() == after
        {
            assert_eq!(
                kept, text,
                "a file that holds what is wanted is not written again"
            );
        }
    }
}
