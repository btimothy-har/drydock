//! An add whose addresses cannot be made is refused up front, the same in its plan and in its
//! run, before the entry, the key, an apply or the server is touched.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::collections::BTreeMap;

use app_rig::{Apps, app, held_app, lantern, tally};
use drydock::engine::Action;
use drydock::engine::plan::Plan;
use drydock::model::{App, ServerFile};
use drydock::store::{StateFile, Write};
use drydock_core::types::{Hostname, ServerName};
use engine_rig::state_text;
use support::server;

type Refusal = (&'static str, fn(&Apps), Action, &'static str);
type Planned = (&'static str, fn(&Apps), Action);

// The app public at `host`, with its login key when `key`.
fn public_app(host: &str, key: bool) -> App {
    let host = Hostname::try_from(host.to_owned()).unwrap();
    App {
        public: Some(host),
        ..held_app(18090, None, key)
    }
}

// Another server, `grove`, whose one app is `name`.
fn grove_holds(apps: &Apps, name: &str, held: App) {
    let record = ServerFile {
        secret_service_account: None,
        apps: BTreeMap::from([(app(name), held)]),
        ..server()
    };
    let grove = ServerName::try_from("grove".to_owned()).unwrap();
    let row = Write {
        server: grove,
        record,
        state: Some(StateFile::parse(state_text(1, "line", "opaque").into_bytes()).unwrap()),
    };
    apps.world.store().write(row).unwrap();
}

#[test]
fn an_add_whose_addresses_cannot_be_made_is_refused_in_plan_and_run_with_nothing_changed() {
    // (the case, what is given, the add, what it is refused with)
    let rows: Vec<Refusal> = vec![
        (
            "a private name another server's app holds",
            |apps| grove_holds(apps, "wiki", held_app(18080, Some("tally"), false)),
            tally(),
            "the private name tally is already used by app wiki on grove: choose another private name",
        ),
        (
            "a public host another server's app holds",
            |apps| grove_holds(apps, "blog", public_app("lantern.example.test", false)),
            lantern(),
            "the host lantern.example.test is already used by app blog on grove: choose another host",
        ),
    ];
    for (case, given, action, said) in rows {
        let apps = Apps::new();
        given(&apps);
        let before = apps.record();
        let mark = apps.calls().len();
        let shown = Plan {
            title: String::new(),
            steps: Vec::new(),
        };

        let planned = apps.engine().plan(&action).expect_err(case).message;
        let ran = apps
            .engine()
            .run(&action, &shown, &mut |_| (), &|| false)
            .expect_err(case)
            .message;

        assert_eq!(planned, said, "{case}: planned");
        assert_eq!(ran, said, "{case}: run");
        // Nothing is written, applied or sent to the server: only reads are made.
        let calls = apps.calls_after(mark);
        let reads = ["op list", "op get", "op other"];
        assert!(
            calls.iter().all(|c| reads.contains(&c.as_str())),
            "{case}: {calls:?}"
        );
        assert!(
            !apps.world.recorded("tofu-args").contains("apply"),
            "{case}"
        );
        assert_eq!(apps.record(), before, "{case}: the record");
        assert!(!apps.world.server_folder_exists(), "{case}: the folder");
    }
}

#[test]
fn an_add_of_names_no_other_holds_is_planned() {
    let rows: [Planned; 2] = [
        (
            "another private name on another server",
            |apps| grove_holds(apps, "wiki", held_app(18080, Some("wiki"), false)),
            tally(),
        ),
        (
            "another host on another server",
            |apps| {
                apps.world.put_cloudflare_item();
                grove_holds(apps, "blog", public_app("blog.example.test", false));
            },
            lantern(),
        ),
    ];
    for (case, given, action) in rows {
        let apps = Apps::new();
        given(&apps);

        let (planned, _) = apps.plan(&action);

        assert!(planned.is_ok(), "{case}: {planned:?}");
    }
}
