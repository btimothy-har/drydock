//! An add whose addresses cannot be made, and a remove whose plan reaches beyond its own app's
//! addresses, are refused up front, the same in their plan and in their run, before the entry, the
//! key, an apply or the server is touched.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::collections::BTreeMap;

use app_rig::switching::{BOTH, PRIVATE, PUBLIC, WEB, switch, switch_web, web_at};
use app_rig::{
    Apps, RECORD_LANTERN, SERVICE_TALLY, add, app, held_app, lantern, public_app, remove_app,
    remove_tally, tally,
};
use drydock::engine::Action;
use drydock::engine::plan::Plan;
use drydock::model::{App, AppService, ServerFile};
use drydock::store::{StateFile, Write};
use drydock_core::types::ServerName;
use engine_rig::{REPLACE_MACHINE, orchard_name, state_text};
use support::server;

type Refusal = (&'static str, fn(&Apps), Action, &'static str);
type Planned = (&'static str, fn(&Apps), Action);

const ZONE: &str = r#"{"success":true,"result":[{"id":"zone1"}]}"#;
const RECORD: &str = r#"{"success":true,"result":[{"id":"rec1"}]}"#;
const DOES_NOT_ANSWER: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";
const NO_ZONE: &str = r#"{"success":true,"result":[]}"#;

// What `tofu plan` prints for the one object `action`d.
fn plans(addr: &str, action: &str) -> String {
    let addr = addr.replace('"', "\\\"");
    format!(
        r#"{{"type":"planned_change","change":{{"resource":{{"addr":"{addr}"}},"action":"{action}"}}}}
{{"type":"change_summary","changes":{{"add":1,"change":0,"remove":0}}}}"#
    )
}

// The record holds the app `name` as `held`.
fn holds(apps: &Apps, name: &str, held: App) {
    let mut record = apps.record();
    record.apps.insert(app(name), held);
    let row = Write {
        server: orchard_name(),
        record,
        state: None,
    };
    apps.world.store().write(row).unwrap();
}

// `web` with the service `ui`, which is public only.
fn web_with_ui() -> App {
    let service = AppService {
        port: 18080.try_into().unwrap(),
        private: None,
        public: Some("web-ui.example.test".to_owned().try_into().unwrap()),
    };
    App {
        services: BTreeMap::from([("ui".to_owned().try_into().unwrap(), service)]),
        ..web_at(PRIVATE)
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

// OpenTofu creates lantern's DNS record, and Cloudflare answers the look at the zone with `zone`
// and the look at the record with `record`, when it answers at all.
fn lantern_lookups(apps: &Apps, zone: Option<&str>, record: Option<&str>) {
    apps.world.put_cloudflare_item();
    apps.world
        .set("plan-summary", &plans(RECORD_LANTERN, "create"));
    for (look, answer) in [
        ("zone-example.test", zone),
        ("record-lantern.example.test", record),
    ] {
        if let Some(answer) = answer {
            apps.world.set(&format!("curl-out.{look}"), answer);
        }
    }
}

// The token is kept in 1Password, and Cloudflare does not answer the list of its zones.
fn silent_cloudflare(apps: &Apps) {
    apps.world.put_cloudflare_item();
    apps.world.unset("curl-out.zones-1");
}

#[test]
fn an_action_whose_addresses_cannot_be_made_is_refused_in_plan_and_run_with_nothing_changed() {
    // (the case, what is given, the action, what it is refused with)
    let rows: Vec<Refusal> = vec![
        (
            "a public host and no Cloudflare item",
            |_| (),
            lantern(),
            "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
        ),
        (
            "a public app held and no Cloudflare item",
            |apps| holds(apps, "lantern", public_app("lantern.example.test", true)),
            tally(),
            "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
        ),
        (
            "a public host under none of the domains Cloudflare says",
            |apps| apps.world.put_cloudflare_item(),
            add("lantern", Some(18090), None, Some("lantern.other.test")),
            "lantern.other.test is under none of the domains the token sees in Cloudflare: give the token Zone Read for that domain in Cloudflare",
        ),
        (
            "a public host that only ends as a domain's name does",
            |apps| apps.world.put_cloudflare_item(),
            add("lantern", Some(18090), None, Some("badexample.test")),
            "badexample.test is under none of the domains the token sees in Cloudflare: give the token Zone Read for that domain in Cloudflare",
        ),
        (
            "a public host that is not the app under a domain Cloudflare says",
            |apps| apps.world.put_cloudflare_item(),
            add(
                "lantern",
                Some(18090),
                None,
                Some("lantern.sub.example.test"),
            ),
            "lantern.sub.example.test is not lantern under a domain the token sees in Cloudflare: those domains are example.test: add the app under one of them",
        ),
        (
            "a public host and Cloudflare not answering",
            silent_cloudflare,
            lantern(),
            DOES_NOT_ANSWER,
        ),
        (
            "a public app held and Cloudflare not answering",
            |apps| {
                silent_cloudflare(apps);
                holds(apps, "lantern", public_app("lantern.example.test", true));
            },
            remove_app("lantern", false),
            DOES_NOT_ANSWER,
        ),
        (
            "a plan that also changes the machine",
            |apps| apps.world.set("plan-summary", REPLACE_MACHINE),
            tally(),
            "OpenTofu's plan for orchard also changes vultr_instance.server, which an app does not touch: nothing was done; drydock server update orchard shows that change and, when it is in place, makes it",
        ),
        (
            "a remove whose plan also changes the machine",
            |apps| {
                holds(apps, "tally", held_app(18080, Some("tally"), true));
                apps.world.set("plan-summary", REPLACE_MACHINE);
            },
            remove_tally(false),
            "OpenTofu's plan for orchard also changes vultr_instance.server, which an app does not touch: nothing was done; drydock server update orchard shows that change and, when it is in place, makes it",
        ),
        (
            "a remove of a public app and no Cloudflare item",
            |apps| holds(apps, "lantern", public_app("lantern.example.test", true)),
            remove_app("lantern", false),
            "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
        ),
        (
            "a remove whose plan would make the Service of an app that stays",
            |apps| {
                holds(apps, "tally", held_app(18080, Some("tally"), true));
                holds(apps, "sibling", held_app(19090, Some("sibling"), false));
                let made = r#"tailscale_service.private["sibling"]"#;
                apps.world.set("plan-summary", &plans(made, "create"));
            },
            remove_tally(false),
            "OpenTofu's plan for orchard also creates svc:sibling, which removing an app does not do: nothing was done; if a change of its app's addresses was cut off, run that change again, else the app's add or remove; then remove this one",
        ),
        (
            "a remove whose plan would replace the Service of an app that stays",
            |apps| {
                holds(apps, "tally", held_app(18080, Some("tally"), true));
                holds(apps, "sibling", held_app(19090, Some("sibling"), false));
                let made = r#"tailscale_service.private["sibling"]"#;
                apps.world.set("plan-summary", &plans(made, "replace"));
            },
            remove_tally(false),
            "OpenTofu's plan for orchard also creates svc:sibling, which removing an app does not do: nothing was done; if a change of its app's addresses was cut off, run that change again, else the app's add or remove; then remove this one",
        ),
        (
            "a private name another server's app holds",
            |apps| grove_holds(apps, "wiki", held_app(18080, Some("tally"), false)),
            tally(),
            "the private name tally is already used by app wiki on grove: choose another app name",
        ),
        (
            "a name that a service of another server's app has",
            |apps| grove_holds(apps, "web", web_with_ui()),
            add("web-ui", Some(18099), Some("web-ui"), None),
            "the name web-ui is already used by service ui of app web on grove: choose another name",
        ),
        (
            "a name that a service of this server has",
            |apps| holds(apps, "web", web_with_ui()),
            add("web-ui", Some(18099), Some("web-ui"), None),
            "service ui of app web and app web-ui are both called web-ui",
        ),
        (
            "a switch of an app whose service another server's app is called as",
            |apps| {
                holds(apps, "web", web_with_ui());
                grove_holds(apps, "web-ui", held_app(18099, Some("web-ui"), false));
            },
            switch_web(PRIVATE),
            "the name web-ui is already used by app web-ui on grove: choose another name",
        ),
        (
            "a public host another server's app holds",
            |apps| grove_holds(apps, "blog", public_app("lantern.example.test", false)),
            lantern(),
            "the host lantern.example.test is already used by app blog on grove: choose another app name or another domain",
        ),
        (
            "a private name a Service of the tailnet holds",
            |apps| {
                apps.world
                    .set("plan-summary", &plans(SERVICE_TALLY, "create"));
                apps.world.set(
                    "curl-out.services",
                    r#"{"vipServices":[{"name":"svc:tally"}]}"#,
                );
            },
            tally(),
            "a Tailscale Service named tally already exists in Tailscale and is not one this server made: choose another app name, or delete that Service in Tailscale's console if nothing uses it",
        ),
        (
            "a tailnet that will not list its Services",
            |apps| {
                apps.world
                    .set("plan-summary", &plans(SERVICE_TALLY, "create"))
            },
            tally(),
            "Tailscale would not list this tailnet's Tailscale Services: a private address needs them and an OAuth client that may read them; a public address alone needs neither",
        ),
        (
            "a host a DNS record holds",
            |apps| lantern_lookups(apps, Some(ZONE), Some(RECORD)),
            lantern(),
            "a DNS record for lantern.example.test already exists in Cloudflare and is not one this server made: choose another app name or another domain, or delete that record in the Cloudflare dashboard if nothing uses it",
        ),
        (
            "a zone that will not list its records",
            |apps| lantern_lookups(apps, None, None),
            lantern(),
            "Cloudflare would not list the records of example.test: the token needs permission to read DNS in that domain",
        ),
        (
            "a record lookup the token may not make",
            |apps| lantern_lookups(apps, Some(ZONE), None),
            lantern(),
            "Cloudflare would not list the records of example.test: the token needs permission to read DNS in that domain",
        ),
        (
            "a zone the token cannot see",
            |apps| lantern_lookups(apps, Some(NO_ZONE), None),
            lantern(),
            "the token cannot see the domain example.test in Cloudflare: check the token's zone and DNS permissions and its domain list",
        ),
        (
            "a switch to a host another server's app holds",
            |apps| {
                holds(apps, "web", web_at(PRIVATE));
                grove_holds(apps, "blog", public_app(WEB, false));
            },
            switch_web(PUBLIC),
            "the host web.example.test is already used by app blog on grove: choose another app name or another domain",
        ),
        (
            "a switch to a private name another server's app holds",
            |apps| {
                holds(apps, "web", web_at(PUBLIC));
                grove_holds(apps, "wiki", held_app(18080, Some("web"), false));
            },
            switch_web(PRIVATE),
            "the private name web is already used by app wiki on grove: choose another app name",
        ),
        (
            "a switch to a private name a Service of the tailnet holds",
            |apps| {
                holds(apps, "web", web_at(PUBLIC));
                apps.world.put_cloudflare_item();
                let made = r#"tailscale_service.private["web"]"#;
                apps.world.set("plan-summary", &plans(made, "create"));
                let held = r#"{"vipServices":[{"name":"svc:web"}]}"#;
                apps.world.set("curl-out.services", held);
            },
            switch_web(PRIVATE),
            "a Tailscale Service named web already exists in Tailscale and is not one this server made: choose another app name, or delete that Service in Tailscale's console if nothing uses it",
        ),
        (
            "a switch to a host a DNS record holds",
            |apps| {
                holds(apps, "web", web_at(PRIVATE));
                lantern_lookups(apps, Some(ZONE), None);
                let made = r#"cloudflare_dns_record.public["web.example.test"]"#;
                apps.world.set("plan-summary", &plans(made, "create"));
                apps.world.set("curl-out.record-web.example.test", RECORD);
            },
            switch_web(PUBLIC),
            "a DNS record for web.example.test already exists in Cloudflare and is not one this server made: choose another app name or another domain, or delete that record in the Cloudflare dashboard if nothing uses it",
        ),
        (
            "a switch whose plan also changes the machine",
            |apps| {
                holds(apps, "web", web_at(BOTH));
                apps.world.put_cloudflare_item();
                apps.world.set("plan-summary", REPLACE_MACHINE);
            },
            switch_web(PRIVATE),
            "OpenTofu's plan for orchard also changes vultr_instance.server, which an app does not touch: nothing was done; drydock server update orchard shows that change and, when it is in place, makes it",
        ),
        (
            "a switch to public and no Cloudflare item",
            |apps| holds(apps, "web", web_at(PRIVATE)),
            switch_web(PUBLIC),
            "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
        ),
        (
            "a switch that leaves no address",
            |apps| holds(apps, "web", web_at(PRIVATE)),
            switch_web((false, None)),
            "web needs an address: leave private or public on, or remove the app",
        ),
        (
            "a switch of an app whose add has not ended",
            |apps| holds(apps, "tally", held_app(18080, Some("tally"), false)),
            switch("tally", BOTH),
            "tally cannot change its addresses yet: its add has not ended: run it again first, drydock app add orchard tally --port 18080 --private",
        ),
        (
            "a switch of an app the server does not have",
            |_| (),
            switch_web(PRIVATE),
            "web is not on orchard",
        ),
        (
            "a plan that moves an object",
            |apps| {
                apps.world
                    .set("plan-summary", &plans(SERVICE_TALLY, "move"))
            },
            tally(),
            "the plan holds a change of a kind drydock does not know, `move` of svc:tally: nothing was applied",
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
fn an_add_of_an_address_this_server_already_made_is_planned_without_reading_the_vendor() {
    for (add, made) in [(tally(), SERVICE_TALLY), (lantern(), RECORD_LANTERN)] {
        let apps = Apps::new();
        apps.world.put_cloudflare_item();
        apps.world.set("plan-summary", &plans(made, "replace"));

        let (planned, _) = apps.plan(&add);

        assert!(planned.is_ok(), "{made}: {planned:?}");
    }
}

#[test]
fn a_private_add_is_planned_while_cloudflare_does_not_answer_and_never_asks_it() {
    let apps = Apps::new();
    silent_cloudflare(&apps);
    apps.world
        .set("plan-summary", &plans(SERVICE_TALLY, "replace"));

    let (planned, _) = apps.plan(&tally());

    assert!(planned.is_ok(), "{planned:?}");
    assert_eq!(apps.world.recorded("zones-asked"), "");
}

#[test]
fn an_add_of_names_no_other_holds_is_planned() {
    let rows: [Planned; 3] = [
        (
            "another Service on the tailnet",
            |apps| {
                apps.world
                    .set("plan-summary", &plans(SERVICE_TALLY, "create"));
                apps.world.set(
                    "curl-out.services",
                    r#"{"vipServices":[{"name":"svc:other"}]}"#,
                );
            },
            tally(),
        ),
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
