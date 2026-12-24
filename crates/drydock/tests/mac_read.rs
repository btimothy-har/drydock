//! What the screen shows of this Mac before anything is planned: the file of lists, the marker and
//! the tree's lock in drydock's folder, git's name and email, and when the marker was written.
//! Stand-ins for `git`, `date`, and for `op`, `curl` and `tailscale`, which no read may start.

mod common;
mod engine_rig;
mod support;

use std::fs;
use std::path::PathBuf;

use common::{FakeOp, runner_of};
use drydock::engine::{AddressGiven, Installed, Mac, ThisMac, read_mac};
use drydock::model::MacFile;
use drydock::toolchain_tree::name_with;
use drydock::workdir::Workdir;
use engine_rig::{MAIN_DATE, main_lock};

const LISTS: &str = r#"{"profiles":["desk"],"packages":["sqlite"],"port":2200}"#;

const GIT_NAME: &str = "[user]\n\tname = Test One\n";
const GIT_BOTH: &str = "[user]\n\tname = Test One\n\temail = test1@example.test\n";
// Git cannot read it and exits 128.
const GIT_BROKEN: &str = "[user\n";

// Prints the knob `date-out` and exits with `date-status` (0 when absent); each call is a line of
// `date-calls`, its arguments.
const DATE: &str = r#"#!/bin/sh
d=$(dirname "$0")
echo "$@" >>"$d/date-calls"
cat "$d/date-out" 2>/dev/null
exit "$(cat "$d/date-status" 2>/dev/null || echo 0)"
"#;

// Writes a line to `<name>-calls` beside itself.
const RECORDS: &str = r#"#!/bin/sh
echo called >>"$0-calls"
"#;

// What a read of this Mac finds there.
struct Found<'a> {
    // The file of lists, when there is one.
    file: Option<&'a str>,
    // The date of the lock the marker names; the marker is there when this is.
    marker: Option<u64>,
    // The date of the lock beside the marker's tree.
    lock: u64,
    date_status: &'a str,
    git: &'a str,
}

struct Seen {
    read: drydock_core::error::Result<ThisMac>,
    mac: Mac,
    workdir: PathBuf,
    date_calls: Option<String>,
    // The stand-ins of the programs that no read may start, as called.
    started: Vec<&'static str>,
}

// One read in a folder of its own: the stand-ins of a test are gone when it returns.
fn read(held: &Found) -> Seen {
    let fake = FakeOp::new(&[]);
    let (curl, tailscale) = (
        fake.script("curl", RECORDS),
        fake.script("tailscale", RECORDS),
    );
    let runner = runner_of(&[
        ("DRYDOCK_OP", &fake.path()),
        ("DRYDOCK_CURL", &curl),
        ("DRYDOCK_TAILSCALE", &tailscale),
        ("DRYDOCK_GIT", &fake.git()),
        ("DRYDOCK_DATE", &fake.script("date", DATE)),
    ]);
    let folder = fake.path().parent().unwrap().to_path_buf();
    let mac = Mac {
        profiles: None,
        packages: None,
        address: AddressGiven::Keep,
        user: "test1".to_owned(),
        home: "/home/test1".to_owned(),
        file: folder.join("config/drydock/toolchain.json"),
    };
    if let Some(text) = held.file {
        fs::create_dir_all(mac.file.parent().unwrap()).unwrap();
        fs::write(&mac.file, text).unwrap();
    }
    let workdir = Workdir::new(folder.join("work"));
    if let Some(date) = held.marker {
        let root = workdir.root();
        fs::create_dir_all(root.join("toolchain")).unwrap();
        let named = name_with(main_lock(date).as_bytes());
        fs::write(
            root.join("toolchain.applied"),
            format!("{}\nvalues\n", named.as_str()),
        )
        .unwrap();
        fs::write(root.join("toolchain/flake.lock"), main_lock(held.lock)).unwrap();
    }
    // A day and month that `%d %m` pads with a zero.
    fs::write(folder.join("date-out"), "05 01 09:05\n").unwrap();
    fs::write(folder.join("date-status"), held.date_status).unwrap();
    fs::create_dir_all(fake.git_home().join(".config/git")).unwrap();
    fs::write(fake.git_home().join(".config/git/config"), held.git).unwrap();

    let read = read_mac(&runner, &workdir, mac.clone());
    Seen {
        read,
        mac,
        workdir: workdir.root().to_path_buf(),
        date_calls: fake.recorded("date-calls"),
        started: [
            ("op", fake.argv(1).is_some()),
            ("curl", fake.recorded("curl-calls").is_some()),
            ("tailscale", fake.recorded("tailscale-calls").is_some()),
        ]
        .into_iter()
        .filter_map(|(name, called)| called.then_some(name))
        .collect(),
    }
}

#[test]
fn reads_what_this_mac_holds() {
    let nothing = Found {
        file: None,
        marker: None,
        lock: MAIN_DATE,
        date_status: "0",
        git: GIT_BOTH,
    };
    let installed = Found {
        file: Some(LISTS),
        marker: Some(MAIN_DATE),
        ..nothing
    };
    let lists: MacFile = serde_json::from_str(LISTS).unwrap();
    let at = |nixpkgs_date| {
        Some(Installed {
            at: Some("5 Jan 09:05".to_owned()),
            nixpkgs_date,
        })
    };
    let date_call = |workdir: &PathBuf| {
        Some(format!(
            "-r {}/toolchain.applied +%d %m %H:%M\n",
            workdir.display()
        ))
    };
    // (case, what is held, the lists, what was installed, git, whether date was asked)
    for (case, held, lists, installed, git, asked) in [
        (
            "nothing yet",
            &nothing,
            MacFile::default(),
            None,
            Some("Test One <test1@example.test>"),
            false,
        ),
        (
            "installed",
            &installed,
            lists.clone(),
            at(Some(MAIN_DATE)),
            Some("Test One <test1@example.test>"),
            true,
        ),
        (
            "installed before the file of lists existed",
            &Found {
                file: None,
                ..installed
            },
            MacFile::default(),
            at(Some(MAIN_DATE)),
            Some("Test One <test1@example.test>"),
            true,
        ),
        (
            // As after an upgrade of drydock, whose tree no longer has the name the marker has.
            "another tree's lock",
            &Found {
                lock: MAIN_DATE + 86_400,
                ..installed
            },
            lists.clone(),
            at(Some(MAIN_DATE + 86_400)),
            Some("Test One <test1@example.test>"),
            true,
        ),
        (
            "date fails",
            &Found {
                date_status: "1",
                ..installed
            },
            lists.clone(),
            Some(Installed {
                at: None,
                nixpkgs_date: Some(MAIN_DATE),
            }),
            Some("Test One <test1@example.test>"),
            true,
        ),
        (
            "no email",
            &Found {
                git: GIT_NAME,
                ..nothing
            },
            MacFile::default(),
            None,
            None,
            false,
        ),
        (
            "git cannot read",
            &Found {
                git: GIT_BROKEN,
                ..nothing
            },
            MacFile::default(),
            None,
            None,
            false,
        ),
    ] {
        let seen = read(held);

        let want = ThisMac {
            mac: seen.mac.clone(),
            lists,
            recorded: held.file.is_some(),
            installed,
            git: git.map(str::to_owned),
        };
        assert_eq!(seen.read.unwrap(), want, "{case}");
        let call = if asked {
            date_call(&seen.workdir)
        } else {
            None
        };
        assert_eq!(seen.date_calls, call, "{case}: date");
        assert!(
            seen.started.is_empty(),
            "{case}: started {:?}",
            seen.started
        );
    }
}

#[test]
fn a_file_that_is_not_json_is_refused_naming_it() {
    let seen = read(&Found {
        file: Some("{"),
        marker: None,
        lock: MAIN_DATE,
        date_status: "0",
        git: GIT_BOTH,
    });

    let message = seen.read.unwrap_err().to_string();
    assert!(
        message.starts_with(&seen.mac.file.display().to_string()),
        "{message}"
    );
    assert!(seen.started.is_empty(), "started {:?}", seen.started);
}
