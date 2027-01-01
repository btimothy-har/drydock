//! The services phase: private routes as Tailscale Services, against a stand-in `tailscale`
//! that answers a scripted status and writes down each call.

mod common;

use std::collections::BTreeSet;
use std::fs;
use std::io::Write as _;
use std::time::Duration;

use common::world::{COMMIT_1, KEY_A, KEY_H, VAULT, World, shown, uid};
use drydock_core::request::Request;
use drydock_server::journal::Journal;
use drydock_server::services::{Io, apply_with, drain_wait, plan};
use drydock_server::{Ctx, Report};
use serde_json::{Value, json};

// Writes down the call, and what the journal held when every call but the status was made;
// fails when it contains the text in `fail-on`, answers the status from `status.json`.
const TAILSCALE: &str = r#"#!/bin/sh
d=${0%/*}
echo "$*" >>"$d/calls"
[ "$*" = "serve status --json" ] || { echo "== $*"; cat "$d/root/var/lib/drydock/journal" 2>/dev/null; } >>"$d/journal-seen"
if [ -e "$d/fail-on" ]; then
  case "$*" in *"$(cat "$d/fail-on")"*) exit 1;; esac
fi
[ "$*" = "serve status --json" ] && cat "$d/status.json"
exit 0
"#;

// The step of a Service drydock holds under alpha, and of one whose start is open in the
// journal, which no app holds.
const ALPHA_REMOVED: &str = r#"{"step":"service","app":"alpha","did":"removed"}"#;
const UNHELD_REMOVED: &str = r#"{"step":"service","did":"removed"}"#;

/// The `name:port` items of a list, `-` for none.
fn route_items(list: &str) -> Vec<(&str, u16)> {
    list.split_whitespace()
        .filter(|item| *item != "-")
        .map(|item| {
            let (name, port) = item.split_once(':').unwrap();
            (name, port.parse().unwrap())
        })
        .collect()
}

// The request for a list of wanted routes: alpha, which wants none, and one app per route,
// named like its Service.
fn request_value(list: &str) -> Value {
    let mut apps = serde_json::Map::new();
    if list != "no-apps" {
        apps.insert(
            "alpha".to_owned(),
            json!({"login_key": KEY_A, "port": 18000, "private": null, "environment": null, "environment_token": null}),
        );
        for (name, port) in route_items(list) {
            apps.insert(
                name.to_owned(),
                json!({"login_key": KEY_H, "port": port, "private": name, "environment": null, "environment_token": null}),
            );
        }
    }
    json!({"version": 1, "apps": apps, "tunnel_token": null, "storage": null})
}

// The state for the routes the server owns. An owned route that is wanted too sits under its
// own app, the other owned routes under alpha. Every wanted app is in the state.
fn state_value(owned: &str, list: &str, retired: bool) -> Value {
    let wanted: Vec<&str> = route_items(list).iter().map(|(name, _)| *name).collect();
    let route = |(name, port): &(&str, u16)| json!({"name": name, "port": port});
    let owned = route_items(owned);
    let mut apps = serde_json::Map::new();
    let alpha: Vec<Value> = owned
        .iter()
        .filter(|(name, _)| !wanted.contains(name))
        .map(route)
        .collect();
    apps.insert(
        "alpha".to_owned(),
        json!({"uid": uid("alpha"), "secrets_item": "app-alpha", "private": alpha, "retired": retired}),
    );
    for name in &wanted {
        let held: Vec<Value> = owned.iter().filter(|(n, _)| n == name).map(route).collect();
        apps.insert(
            (*name).to_owned(),
            json!({"uid": uid(name), "secrets_item": null, "private": held, "retired": retired}),
        );
    }
    json!({"version": 1, "vault": VAULT, "drydock_commit": COMMIT_1, "cloudflare_hash": null, "apps": apps})
}

fn status_json(list: &str) -> String {
    let services: Vec<String> = list
        .split_whitespace()
        .filter(|item| *item != "-")
        .map(|item| {
            let (name, port) = item.split_once(':').unwrap();
            format!(
                r#""svc:{name}":{{"Web":{{"{name}.example.ts.net:443":{{"Handlers":{{"/":{{"Proxy":"http://127.0.0.1:{port}"}}}}}}}}}}"#
            )
        })
        .collect();
    format!(r#"{{"Services":{{{}}}}}"#, services.join(","))
}

/// A server with the stand-in `tailscale`, its files as the row describes them.
struct Host {
    world: World,
}

impl Host {
    fn new() -> Host {
        let world = World::new();
        world.standins.script("tailscale", TAILSCALE);
        Host { world }
    }

    fn prepare(&self, desired: &str, owned: &str, live: &str, fail_on: &str) {
        let world = &self.world;
        world.reset();
        let dir = &world.standins.dir;
        let _ = fs::remove_file(dir.join("calls"));
        let _ = fs::remove_file(dir.join("journal-seen"));
        let write = |path: std::path::PathBuf, text: &str| {
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, text).unwrap();
        };
        world.set_request(&request_value(desired));
        let wanted = if desired == "no-apps" { "-" } else { desired };
        match owned {
            "absent" => {}
            "empty" => write(world.state_file(), ""),
            "corrupt" => write(world.state_file(), "{"),
            list => {
                let (list, retired) = match list.strip_prefix("retired:") {
                    Some(list) => (list, true),
                    None => (list, false),
                };
                write(
                    world.state_file(),
                    &state_value(list, wanted, retired).to_string(),
                );
            }
        }
        match live {
            "empty" => write(dir.join("status.json"), ""),
            raw if raw.starts_with("raw:") => write(dir.join("status.json"), &raw[4..]),
            list => write(dir.join("status.json"), &status_json(list)),
        }
        if fail_on != "-" {
            write(dir.join("fail-on"), fail_on);
        }
    }

    fn ctx<'a>(
        &'a self,
        runner: &'a drydock_core::process::Runner,
        request: &'a Request,
    ) -> Ctx<'a> {
        Ctx {
            paths: &self.world.paths,
            runner,
            request,
            stage: &self.world.stage,
            exe: &self.world.exe,
            held_back: Default::default(),
        }
    }

    fn request(&self) -> Request {
        serde_json::from_value(self.world.request()).unwrap()
    }

    /// What a plan found, a failure of the phase among it.
    fn plan(&self) -> Report {
        let runner = self.world.runner();
        let request = self.request();
        let mut report = Report::default();
        report.run("services", |r| plan(&self.ctx(&runner, &request), r));
        report
    }

    /// What an apply did, a failure of the phase among it; a wait is written down among the calls.
    fn apply(&self, wait: Duration) -> Report {
        let runner = self.world.runner();
        let request = self.request();
        let calls = self.world.standins.dir.join("calls");
        let pause = |d: Duration| {
            let mut file = fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&calls)
                .unwrap();
            writeln!(file, "wait {}", d.as_secs()).unwrap();
        };
        let mut io = Io {
            drain_wait: wait,
            pause: &pause,
        };
        let mut report = Report::default();
        report.run("services", |r| {
            apply_with(&self.ctx(&runner, &request), &mut io, r)
        });
        report
    }

    /// The tailscale calls and waits, without the root check the stand-in `id` writes down.
    fn calls(&self) -> Vec<String> {
        let mut calls = self.world.calls();
        calls.retain(|c| !c.starts_with("id "));
        calls
    }

    fn state_text(&self) -> Option<String> {
        fs::read_to_string(self.world.state_file()).ok()
    }

    fn write_journal(&self, text: &str) {
        let path = self.world.paths.journal();
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn journal(&self) -> Option<String> {
        fs::read_to_string(self.world.paths.journal()).ok()
    }

    fn open_steps(&self) -> BTreeSet<String> {
        Journal::new(self.world.paths.journal())
            .open_steps()
            .unwrap()
    }

    /// What the journal held at each tailscale call but the status, under a line naming it.
    fn journal_seen(&self) -> String {
        fs::read_to_string(self.world.standins.dir.join("journal-seen")).unwrap_or_default()
    }

    /// The `app/name:port` of every private route left in the state, sorted.
    fn state_routes(&self) -> Vec<String> {
        let state = self.world.state_json();
        let mut routes: Vec<String> =
            state["apps"]
                .as_object()
                .unwrap()
                .iter()
                .flat_map(|(app, entry)| {
                    entry["private"].as_array().unwrap().iter().map(move |r| {
                        format!("{app}/{}:{}", r["name"].as_str().unwrap(), r["port"])
                    })
                })
                .collect();
        routes.sort();
        routes
    }
}

fn items(text: &str) -> Vec<String> {
    if text == "-" {
        Vec::new()
    } else {
        text.split(';').map(str::to_owned).collect()
    }
}

fn failure(report: &Report) -> Option<&str> {
    report.failed.as_ref().map(|failed| failed.message.as_str())
}

// A row per case: its arguments, the desired private routes, the state's, the live Services,
// the call that fails, the steps then the notes it must report, the message of the failure,
// the tailscale calls, and the routes the state has afterwards, each as `app/name:port` (`=`:
// the file is untouched). Lists are space-separated `name:port` items, `-` for none; `;` ends
// an item of the other columns. Special values: desired `no-apps`; state `absent` or
// `retired:<list>`; live `empty` or `raw:<json>`. Each desired route is an app named like its
// Service; an owned route that is wanted sits under that app, the others under alpha.
const ROWS: &str = r#"
plan adds a desired name that is not live|plan|zulu-admin:18011|-|-|-|{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json|=
apply adds a desired name that is not live and records it|apply|zulu-admin:18011|-|-|-|{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|zulu-admin/zulu-admin:18011
apply adds an owned name that is desired but not live|apply|zulu-admin:18011|zulu-admin:18011|-|-|{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|=
plan changes the port of an owned name|plan|hearth:18003|hearth:18002|hearth:18002|-|{"step":"service","app":"hearth","did":"changed"}|-|serve status --json|=
apply changes the port of an owned name and records the new port|apply|hearth:18003|hearth:18002|hearth:18002|-|{"step":"service","app":"hearth","did":"changed"}|-|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003|hearth/hearth:18003
plan removes an owned name that is no longer desired|plan|-|old-admin:18020|old-admin:18020|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json|=
apply drains then clears an owned name that is no longer desired|apply|-|old-admin:18020|old-admin:18020|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json;serve drain svc:old-admin;wait 0;serve clear svc:old-admin|-
apply drains and clears a retired app's live Service|apply|no-apps|retired:old-admin:18020|old-admin:18020|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json;serve drain svc:old-admin;wait 0;serve clear svc:old-admin|-
plan orders a removal before an add by name|plan|zulu-admin:18011|old-admin:18020|old-admin:18020|-|{"step":"service","app":"alpha","did":"removed"};{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json|=
apply runs the removal, then the add|apply|zulu-admin:18011|old-admin:18020|old-admin:18020|-|{"step":"service","app":"alpha","did":"removed"};{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json;serve drain svc:old-admin;wait 0;serve clear svc:old-admin;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|zulu-admin/zulu-admin:18011
apply reports a failed add and fails|apply|hearth:18003 zulu-admin:18011|hearth:18002|hearth:18002|zulu-admin|{"step":"service","app":"hearth","did":"changed"}|Tailscale Services not set: zulu-admin (serve)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|hearth/hearth:18003
apply does not clear after a failed drain|apply|-|old-admin:18020|old-admin:18020|drain|-|Tailscale Services not set: old-admin (drain)|serve status --json;serve drain svc:old-admin|=
plan does nothing when the host has converged|plan|hearth:18002|hearth:18002|hearth:18002|-|-|-|serve status --json|=
apply does nothing when the host has converged|apply|hearth:18002|hearth:18002|hearth:18002|-|-|-|serve status --json|=
apply does nothing for a wanted name live at its port, whoever set it|apply|hearth:18002|-|hearth:18002|-|-|-|serve status --json|=
plan says it forgets an owned name that is neither desired nor live|plan|-|old-admin:18020|-|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json|=
apply forgets an owned name that is neither desired nor live, with no call|apply|-|old-admin:18020|-|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json|-
plan takes the live port from the first handler by path|plan|hearth:18002|hearth:18002|raw:{"Services":{"svc:hearth":{"Web":{"h:443":{"Handlers":{"/api":{"Proxy":"http://127.0.0.1:18003"},"/":{"Proxy":"http://127.0.0.1:18002"}}}}}}}|-|-|-|serve status --json|=
plan treats a live port with a trailing slash as the same port|plan|hearth:18002|hearth:18002|hearth:18002/|-|-|-|serve status --json|=
plan leaves a live name that is neither owned nor desired alone|plan|-|-|manual:18030|-|Tailscale Service manual set by hand, left alone|-|serve status --json|=
apply leaves a live name that is neither owned nor desired alone|apply|-|-|manual:18030|-|Tailscale Service manual set by hand, left alone|-|serve status --json|=
apply leaves a removed name alone once the state no longer records it|apply|-|-|old-admin:18020|-|Tailscale Service old-admin set by hand, left alone|-|serve status --json|=
plan leaves a desired name set by hand alone when its port differs|plan|hearth:18003|-|hearth:18002|-|Tailscale Service hearth set by hand at :18002, left alone: the request wants it but the state file does not record it|-|serve status --json|=
apply leaves a desired name set by hand alone when its port differs|apply|hearth:18003|-|hearth:18002|-|Tailscale Service hearth set by hand at :18002, left alone: the request wants it but the state file does not record it|-|serve status --json|=
plan adds a name when there is no state file|plan|hearth:18002|absent|-|-|{"step":"service","app":"hearth","did":"created"}|-|serve status --json|=
plan reads a status with no services as no live names|plan|zulu-admin:18011|-|raw:{}|-|{"step":"service","app":"zulu-admin","did":"created"}|-|serve status --json|=
plan ignores a status key that is not a service|plan|-|-|raw:{"Services":{"other":{"Web":{}}}}|-|-|-|serve status --json|=
plan leaves an unowned live service with no proxy alone and named|plan|-|-|raw:{"Services":{"svc:x":{"Web":{}}}}|-|Tailscale Service x set by hand, left alone|-|serve status --json|=
apply removes an owned service whose live port cannot be read|apply|-|x:18020|raw:{"Services":{"svc:x":{"Web":{}}}}|-|{"step":"service","app":"alpha","did":"removed"}|-|serve status --json;serve drain svc:x;wait 0;serve clear svc:x|-
apply changes an owned name whose live port cannot be read|apply|x:18020|x:18020|raw:{"Services":{"svc:x":{"Web":{}}}}|-|{"step":"service","app":"x","did":"changed"}|-|serve status --json;serve --service=svc:x --https=443 http://127.0.0.1:18020|=
apply leaves an unowned wanted name with no readable port alone and named|apply|x:18020|-|raw:{"Services":{"svc:x":{"Web":{}}}}|-|Tailscale Service x set by hand at :?, left alone: the request wants it but the state file does not record it|-|serve status --json|=
plan stops when the status output is empty|plan|zulu-admin:18011|-|empty|-|-|cannot read tailscale serve status|serve status --json|=
plan stops when the status call fails|plan|zulu-admin:18011|hearth:18002|-|status|-|cannot read tailscale serve status|serve status --json|=
apply stops when the status call fails|apply|zulu-admin:18011|hearth:18002|-|status|-|cannot read tailscale serve status|serve status --json|=
apply stops at the status call before any change|apply|zulu-admin:18011 hearth:18003|old-admin:18020 hearth:18002|old-admin:18020 hearth:18002 manual:18030|status|-|cannot read tailscale serve status|serve status --json|=
apply carries on past a failed change of hearth|apply|zulu-admin:18011 hearth:18003|old-admin:18020 hearth:18002|old-admin:18020 hearth:18002 manual:18030|svc:hearth|{"step":"service","app":"alpha","did":"removed"};{"step":"service","app":"zulu-admin","did":"created"};Tailscale Service manual set by hand, left alone|Tailscale Services not set: hearth (serve)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve drain svc:old-admin;wait 0;serve clear svc:old-admin;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|hearth/hearth:18002 zulu-admin/zulu-admin:18011
apply carries on past a failed drain of old-admin|apply|zulu-admin:18011 hearth:18003|old-admin:18020 hearth:18002|old-admin:18020 hearth:18002 manual:18030|drain|{"step":"service","app":"hearth","did":"changed"};{"step":"service","app":"zulu-admin","did":"created"};Tailscale Service manual set by hand, left alone|Tailscale Services not set: old-admin (drain)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve drain svc:old-admin;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|alpha/old-admin:18020 hearth/hearth:18003 zulu-admin/zulu-admin:18011
apply carries on past a failed clear of old-admin|apply|zulu-admin:18011 hearth:18003|old-admin:18020 hearth:18002|old-admin:18020 hearth:18002 manual:18030|clear|{"step":"service","app":"hearth","did":"changed"};{"step":"service","app":"zulu-admin","did":"created"};Tailscale Service manual set by hand, left alone|Tailscale Services not set: old-admin (clear)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve drain svc:old-admin;wait 0;serve clear svc:old-admin;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|alpha/old-admin:18020 hearth/hearth:18003 zulu-admin/zulu-admin:18011
apply carries on past a failed add of zulu-admin|apply|zulu-admin:18011 hearth:18003|old-admin:18020 hearth:18002|old-admin:18020 hearth:18002 manual:18030|zulu-admin|{"step":"service","app":"hearth","did":"changed"};{"step":"service","app":"alpha","did":"removed"};Tailscale Service manual set by hand, left alone|Tailscale Services not set: zulu-admin (serve)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve drain svc:old-admin;wait 0;serve clear svc:old-admin;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|hearth/hearth:18003
apply names every Service it could not set|apply|zulu-admin:18011 hearth:18003|hearth:18002|hearth:18002|serve --service|-|Tailscale Services not set: hearth (serve), zulu-admin (serve)|serve status --json;serve --service=svc:hearth --https=443 http://127.0.0.1:18003;serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18011|=
"#;

#[test]
fn every_row_of_the_service_table_reports_calls_fails_and_saves_what_it_says() {
    let host = Host::new();
    for row in ROWS.lines().filter(|l| !l.is_empty()) {
        let [
            name,
            args,
            desired,
            owned,
            live,
            fail_on,
            want_out,
            want_failure,
            want_calls,
            want_state,
        ] = row.split('|').collect::<Vec<_>>()[..]
        else {
            panic!("bad row: {row}");
        };
        host.prepare(desired, owned, live, fail_on);
        let state_before = host.state_text();
        let tree_before = host.world.snapshot();

        let report = if args == "plan" {
            host.plan()
        } else {
            host.apply(Duration::ZERO)
        };

        assert_eq!(shown(&report), items(want_out), "{name}: steps and notes");
        assert_eq!(
            failure(&report),
            (want_failure != "-").then_some(want_failure),
            "{name}: failure"
        );
        assert_eq!(host.calls(), items(want_calls), "{name}: tailscale calls");
        if args == "plan" {
            assert_eq!(host.world.snapshot(), tree_before, "{name}: plan wrote");
        }
        if want_state == "=" {
            assert_eq!(host.state_text(), state_before, "{name}: state file");
        } else {
            let mut left = if want_state == "-" {
                Vec::new()
            } else {
                items(&want_state.replace(' ', ";"))
            };
            left.sort();
            assert_eq!(
                host.state_routes(),
                left,
                "{name}: routes left in the state"
            );
        }
    }
}

#[test]
fn an_empty_or_corrupt_state_file_stops_the_plan_naming_it_before_any_tailscale_call() {
    let host = Host::new();
    for state in ["empty", "corrupt"] {
        host.prepare("zulu-admin:18011", state, "-", "-");
        let state_before = host.state_text();

        let report = host.plan();

        assert!(
            failure(&report).is_some_and(|message| message.contains("state.json")),
            "{state}: {:?}",
            report.failed
        );
        assert_eq!(
            (shown(&report), host.calls(), host.state_text()),
            (Vec::<String>::new(), Vec::<String>::new(), state_before),
            "{state}"
        );
    }
}

#[test]
fn a_service_that_could_not_be_set_fails_the_phase_while_the_other_is_reported_and_the_next_plan_lists_it()
 {
    let host = Host::new();
    host.prepare("hearth:18002 orchard:18003", "absent", "-", "svc:hearth");

    let applied = host.world.document(&["services"], true);
    fs::write(
        host.world.standins.dir.join("status.json"),
        status_json("orchard:18003"),
    )
    .unwrap();
    let planned = host.world.document(&["services"], false);

    assert_eq!(
        applied,
        "{\"version\":1,\"steps\":[{\"step\":\"service\",\"app\":\"orchard\",\"did\":\"created\"}],\"notes\":[],\"failed\":{\"step\":\"services\",\"message\":\"Tailscale Services not set: hearth (serve)\"}}\n"
    );
    assert_eq!(
        planned,
        "{\"version\":1,\"steps\":[{\"step\":\"service\",\"app\":\"hearth\",\"did\":\"created\"}],\"notes\":[],\"failed\":null}\n"
    );
}

#[test]
fn a_removal_waits_the_drain_time_between_the_drain_and_the_clear() {
    let host = Host::new();
    host.prepare("-", "old-admin:18020", "old-admin:18020", "-");

    let report = host.apply(Duration::from_secs(30));

    assert_eq!(failure(&report), None);

    assert_eq!(
        host.calls(),
        [
            "serve status --json",
            "serve drain svc:old-admin",
            "wait 30",
            "serve clear svc:old-admin"
        ]
    );
}

#[test]
fn the_drain_wait_is_thirty_seconds_unless_whole_seconds_are_given() {
    for (value, want) in [
        (None, Some(30)),
        (Some(""), Some(30)),
        (Some("0"), Some(0)),
        (Some("7"), Some(7)),
        (Some("soon"), None),
        (Some("-1"), None),
        (Some("1.5"), None),
        (Some("99999999999999999999999"), None),
    ] {
        assert_eq!(
            drain_wait(value).ok().map(|d| d.as_secs()),
            want,
            "value {value:?}"
        );
    }
}

#[test]
fn an_ordinary_user_is_refused_before_any_tailscale_call() {
    let host = Host::new();
    host.prepare("zulu-admin:18011", "-", "-", "-");
    host.world.run_as(995);

    let report = host.apply(Duration::ZERO);

    assert!(failure(&report).is_some_and(|message| message.contains("must run as root")));
    assert_eq!(
        (shown(&report), host.calls()),
        (Vec::<String>::new(), Vec::<String>::new())
    );
}

#[test]
fn a_service_whose_removal_failed_stays_in_the_state_through_the_users_phase_until_it_is_cleared() {
    let host = Host::new();
    host.prepare("-", "old-admin:18020", "old-admin:18020", "clear");
    assert!(host.apply(Duration::ZERO).failed.is_some());

    host.world.apply("users").unwrap();
    assert_eq!(host.state_routes(), ["alpha/old-admin:18020"]);

    fs::remove_file(host.world.standins.dir.join("fail-on")).unwrap();
    let report = host.apply(Duration::ZERO);
    assert_eq!(
        (shown(&report), failure(&report)),
        (vec![ALPHA_REMOVED.to_owned()], None)
    );
    assert_eq!(host.state_routes(), Vec::<String>::new());
}

#[test]
fn a_second_apply_reports_nothing_and_changes_no_byte() {
    let host = Host::new();
    host.prepare(
        "hearth:18003 zulu-admin:18011",
        "old-admin:18020 hearth:18002",
        "old-admin:18020 hearth:18002",
        "-",
    );
    assert!(host.apply(Duration::ZERO).failed.is_none());
    // The stand-in's status now shows what the first run set.
    fs::write(
        host.world.standins.dir.join("status.json"),
        status_json("hearth:18003 zulu-admin:18011"),
    )
    .unwrap();
    let before = host.world.snapshot();

    let report = host.apply(Duration::ZERO);

    assert_eq!(
        (
            shown(&report),
            report.failed.is_none(),
            host.world.snapshot()
        ),
        (Vec::<String>::new(), true, before)
    );
}

#[test]
fn a_service_set_by_hand_at_another_port_is_never_recorded_so_it_is_left_alone_run_after_run() {
    let host = Host::new();
    host.prepare("hearth:18003", "-", "hearth:18002", "-");
    let note = "Tailscale Service hearth set by hand at :18002, left alone: the request wants it but the state file does not record it";

    host.world.apply_in_one_run(&["services", "users"]).unwrap();
    assert_eq!(host.state_routes(), Vec::<String>::new());

    for _ in 0..2 {
        assert_eq!(
            host.world.plan_in_one_run(&["services", "users"]).unwrap(),
            [note]
        );
        assert_eq!(
            host.world.apply_in_one_run(&["services", "users"]).unwrap(),
            [note]
        );
        assert_eq!(host.state_routes(), Vec::<String>::new());
    }

    let serves: Vec<String> = host
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("serve "))
        .collect();
    assert_eq!(serves, ["serve status --json"; 5]);
}

#[test]
fn a_service_drydock_set_stays_drydocks_when_the_users_phase_failed_after_it() {
    let host = Host::new();
    host.prepare("zulu-admin:18011", "-", "-", "-");
    // Alpha has no account, so the users phase has to create one, and cannot.
    host.world.fail("useradd");
    assert!(host.world.apply_in_one_run(&["services", "users"]).is_err());
    let dir = &host.world.standins.dir;
    fs::write(dir.join("status.json"), status_json("zulu-admin:18011")).unwrap();
    host.world.set_request(&request_value("-"));

    let plan = host.plan();

    assert_eq!(
        shown(&plan),
        [r#"{"step":"service","app":"zulu-admin","did":"removed"}"#]
    );
}

#[test]
fn a_service_set_for_a_new_app_stays_drydocks_when_the_users_phase_failed_and_the_route_moves() {
    let host = Host::new();
    host.prepare("zulu-admin:18011", "absent", "-", "-");
    host.world.fail("useradd");
    assert!(host.world.apply_in_one_run(&["services", "users"]).is_err());
    let dir = &host.world.standins.dir;
    fs::write(dir.join("status.json"), status_json("zulu-admin:18011")).unwrap();
    host.world.set_request(&request_value("zulu-admin:18012"));
    let changed = [r#"{"step":"service","app":"zulu-admin","did":"changed"}"#];

    let plan = host.plan();
    let applied = host.apply(Duration::ZERO);

    assert_eq!(shown(&plan), changed);
    assert_eq!(
        (shown(&applied), failure(&applied)),
        (changed.map(str::to_owned).to_vec(), None)
    );
    assert!(
        host.calls().contains(
            &"serve --service=svc:zulu-admin --https=443 http://127.0.0.1:18012".to_owned()
        )
    );
}

#[test]
fn the_users_phase_takes_a_new_apps_service_over_and_a_second_apply_changes_nothing() {
    let host = Host::new();
    host.prepare("zulu-admin:18011", "absent", "-", "-");
    host.world.apply_in_one_run(&["services", "users"]).unwrap();
    fs::write(
        host.world.standins.dir.join("status.json"),
        status_json("zulu-admin:18011"),
    )
    .unwrap();
    let before = host.world.snapshot();

    let plan = host.world.plan_in_one_run(&["services", "users"]).unwrap();
    host.world.apply_in_one_run(&["services", "users"]).unwrap();

    assert_eq!(host.state_routes(), ["zulu-admin/zulu-admin:18011"]);
    assert_eq!(host.open_steps(), BTreeSet::new());
    assert_eq!(
        (plan, host.world.snapshot()),
        (Vec::<String>::new(), before)
    );
}

// An app's own route and those of its services are each a Service of its own.
#[test]
fn a_service_of_an_app_is_added_moved_and_removed_while_the_apps_other_routes_stay() {
    let host = Host::new();
    host.prepare("web:18002", "absent", "-", "-");
    // `docs` is public only, so this server has no route for it. The names come in another order
    // than the services do once `web` has more than one.
    let steps = [
        ("the app alone", json!({}), "web:18002"),
        (
            "two services",
            json!({"ui": {"port": 18003, "private": "web-ui"}, "air": {"port": 18002, "private": "web-air"}, "docs": {"port": 18005, "private": null}}),
            "web:18002 web-air:18002 web-ui:18003",
        ),
        (
            "one on another port",
            json!({"ui": {"port": 18004, "private": "web-ui"}, "air": {"port": 18002, "private": "web-air"}}),
            "web:18002 web-air:18002 web-ui:18004",
        ),
        (
            "one removed",
            json!({"air": {"port": 18002, "private": "web-air"}}),
            "web:18002 web-air:18002",
        ),
    ];
    let mut live: Vec<&str> = Vec::new();
    for (case, services, routes) in steps {
        let mut request = request_value("web:18002");
        request["apps"]["web"]["services"] = services;
        host.world.set_request(&request);
        let _ = fs::remove_file(host.world.standins.dir.join("calls"));
        let wanted: Vec<&str> = routes.split(' ').collect();

        host.world.apply_in_one_run(&["services", "users"]).unwrap();

        let set: BTreeSet<String> = (host.calls().iter())
            .filter_map(|call| {
                let set = call.strip_prefix("serve --service=svc:")?;
                let (name, port) = set.split_once(" --https=443 http://127.0.0.1:")?;
                Some(format!("{name}:{port}"))
            })
            .collect();
        let new = (wanted.iter()).filter(|route| !live.contains(route));
        assert_eq!(set, new.map(|r| (*r).to_owned()).collect(), "{case}");
        let cleared: Vec<String> = (host.calls().into_iter())
            .filter(|call| call.starts_with("serve clear"))
            .collect();
        let gone = (live.iter())
            .map(|route| route.split(':').next().unwrap())
            .filter(|name| !wanted.iter().any(|w| w.split(':').next() == Some(name)))
            .map(|name| format!("serve clear svc:{name}"));
        assert_eq!(cleared, gone.collect::<Vec<_>>(), "{case}");
        let mut held: Vec<String> = wanted.iter().map(|r| format!("web/{r}")).collect();
        held.sort();
        assert_eq!(host.state_routes(), held, "{case}");
        let touched: Vec<String> = (host.calls().into_iter())
            .filter(|call| {
                ["stop", "restart", "kill", "terminate"]
                    .iter()
                    .any(|w| call.contains(w))
            })
            .collect();
        assert_eq!(touched, Vec::<String>::new(), "{case}: the app runs on");
        fs::write(
            host.world.standins.dir.join("status.json"),
            status_json(routes),
        )
        .unwrap();
        let plan = host.world.plan_in_one_run(&["services", "users"]).unwrap();
        assert_eq!(plan, Vec::<String>::new(), "{case}: a second run");
        live = wanted;
    }
}

#[test]
fn the_users_phase_closes_only_the_service_starts_its_apps_record() {
    let host = Host::new();
    host.prepare("zulu-admin:18011", "absent", "-", "-");
    host.write_journal("starting service-set other-admin\nstarting service-set zulu-admin\n");

    host.world.apply("users").unwrap();

    assert_eq!(
        host.open_steps(),
        BTreeSet::from(["service-set other-admin".to_owned()])
    );
}

#[test]
fn a_service_started_before_its_app_is_removed_without_an_app_when_its_route_is_gone() {
    let host = Host::new();
    host.prepare("-", "absent", "old-admin:18020", "-");
    host.write_journal("starting service-set old-admin\n");

    let report = host.apply(Duration::ZERO);

    assert_eq!(
        (shown(&report), failure(&report), host.journal()),
        (
            vec![UNHELD_REMOVED.to_owned()],
            None,
            Some("starting service-set old-admin\ndone service-set old-admin\n".to_owned())
        )
    );
}

#[test]
fn a_name_the_state_forgot_is_left_alone_when_a_hand_made_service_takes_it_later() {
    let host = Host::new();
    host.prepare("-", "old-admin:18020", "-", "-");
    let first_plan = host.plan();
    let removed = host.apply(Duration::ZERO);
    assert_eq!(failure(&removed), None);
    let dir = &host.world.standins.dir;
    fs::write(dir.join("status.json"), status_json("old-admin:18020")).unwrap();

    let plan = host.plan();
    let applied = host.apply(Duration::ZERO);

    let left_alone = ["Tailscale Service old-admin set by hand, left alone"];
    assert_eq!(shown(&first_plan), [ALPHA_REMOVED]);
    assert_eq!(shown(&plan), left_alone);
    assert_eq!(shown(&applied), left_alone);
    assert_eq!(failure(&applied), None);
    let serves: Vec<String> = host
        .calls()
        .into_iter()
        .filter(|c| c.starts_with("serve drain") || c.starts_with("serve clear"))
        .collect();
    assert_eq!(serves, Vec::<String>::new());
}

const SET_HEARTH: &str = "starting service-set hearth\n";
const SERVE_HEARTH: &str = "== serve --service=svc:hearth --https=443 http://127.0.0.1:18002\n";

// A row per case: the state (`absent`, or one that holds the app), what fails, the journal
// afterwards and the failure.
#[test]
fn a_service_is_started_in_the_journal_before_it_is_set_and_closed_once_its_app_records_it() {
    let rows = [
        (
            "app not in the state, set works",
            "absent",
            "-",
            SET_HEARTH,
            None,
        ),
        (
            "app not in the state, set fails",
            "absent",
            "--service",
            SET_HEARTH,
            Some("Tailscale Services not set: hearth (serve)"),
        ),
        (
            "app in the state, set works",
            "-",
            "-",
            "starting service-set hearth\ndone service-set hearth\n",
            None,
        ),
        (
            "app in the state, set fails",
            "-",
            "--service",
            SET_HEARTH,
            Some("Tailscale Services not set: hearth (serve)"),
        ),
    ];
    let host = Host::new();
    for (case, owned, fail_on, journal, failed) in rows {
        host.prepare("hearth:18002", owned, "-", fail_on);

        let report = host.apply(Duration::ZERO);

        assert_eq!(failure(&report), failed, "{case}");
        assert_eq!(host.journal().as_deref(), Some(journal), "{case}");
        assert_eq!(
            host.journal_seen(),
            format!("{SERVE_HEARTH}{SET_HEARTH}"),
            "{case}"
        );
    }
}

#[test]
fn a_removal_writes_nothing_to_the_journal() {
    let host = Host::new();
    host.prepare("-", "hearth:18002", "hearth:18002", "-");

    let report = host.apply(Duration::ZERO);

    assert_eq!(
        (shown(&report), failure(&report), host.journal()),
        (vec![ALPHA_REMOVED.to_owned()], None, None)
    );
    assert_eq!(
        host.journal_seen(),
        "== serve drain svc:hearth\n== serve clear svc:hearth\n"
    );
}

#[test]
fn an_open_start_for_a_name_nobody_wants_or_holds_is_forgotten_and_closed() {
    let host = Host::new();
    host.prepare("-", "-", "-", "-");
    host.write_journal(SET_HEARTH);

    let plan = host.plan();
    let applied = host.apply(Duration::ZERO);

    assert_eq!(shown(&plan), [UNHELD_REMOVED]);
    assert_eq!(
        (shown(&applied), failure(&applied), host.journal()),
        (
            vec![UNHELD_REMOVED.to_owned()],
            None,
            Some("starting service-set hearth\ndone service-set hearth\n".to_owned())
        )
    );
}

// A row per journal that cannot be used: its text (`-`: a folder in its place) and what its
// failure says besides the file's path.
#[test]
fn a_journal_that_cannot_be_used_stops_the_phase_naming_it_before_any_tailscale_call() {
    let rows = [
        ("a bad line", "garbage\n", "1: not a journal line"),
        (
            "a step that names no Service",
            "starting service-set not a name\n",
            "not a name",
        ),
        ("a folder", "-", "Is a directory"),
    ];
    let host = Host::new();
    for (case, text, says) in rows {
        for applying in [false, true] {
            host.prepare("hearth:18002", "-", "-", "-");
            let path = host.world.paths.journal();
            if text == "-" {
                fs::create_dir_all(&path).unwrap();
            } else {
                host.write_journal(text);
            }

            let report = if applying {
                host.apply(Duration::ZERO)
            } else {
                host.plan()
            };

            let message = failure(&report).unwrap_or_default();
            let shown_in = format!("{case}, applying {applying}");
            assert!(
                message.starts_with(path.to_str().unwrap()) && message.contains(says),
                "{shown_in}: {message}"
            );
            assert_eq!(
                (shown(&report), host.calls(), host.journal()),
                (
                    Vec::<String>::new(),
                    Vec::<String>::new(),
                    (text != "-").then(|| text.to_owned())
                ),
                "{shown_in}"
            );
        }
    }
}
