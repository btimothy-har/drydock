//! `drydock app add` and `drydock app remove`: the words they take, and the run of each over the
//! shared plan and run of the plain commands.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::io::Cursor;
use std::time::Duration;

use app_rig::switching::{BOTH, PRIVATE, PUBLIC, change_web, switch_web, web_is};
use app_rig::{Apps, RECORD_LANTERN, ROUTE, SERVICE_TALLY, TUNNEL, add, only_reads, remove_tally};
use common::runner_of;
use drydock::commands::app;
use drydock::commands::server::{self, Request};
use drydock::engine::Action;
use drydock::engine::Service::{Answers, NameUnresolved, NotAnswering};
use drydock_core::error::Error;
use engine_rig::orchard_name;

const NO_ADDRESS: &str = "service ui needs an address: give --private, --public <domain> or both, or take the service away with --remove";

fn words(line: &str) -> Vec<String> {
    line.split_whitespace().map(str::to_owned).collect()
}

fn run(apps: &Apps, line: &str) -> (String, Result<(), Error>) {
    let request = app::parse(&words(line)).unwrap();
    let mut out = Vec::new();
    let done = server::drive(
        &request,
        &runner_of(&[]),
        &apps.engine(),
        false,
        &mut Cursor::new(""),
        &mut out,
    );
    (String::from_utf8(out).unwrap(), done)
}

#[test]
fn a_mistake_in_the_command_line_is_a_usage_error() {
    let rows = [
        ("", "usage: drydock app add <server> <app>"),
        (
            "list orchard tally",
            "usage: drydock app add <server> <app>",
        ),
        ("add orchard", "usage: drydock app add <server> <app>"),
        (
            "add orchard tally extra",
            "usage: drydock app add <server> <app>",
        ),
        (
            "remove orchard tally --port 18080",
            "usage: drydock app remove <server> <app>",
        ),
        (
            "remove orchard tally --private",
            "usage: drydock app remove <server> <app>",
        ),
        (
            "remove orchard tally --public example.test",
            "usage: drydock app remove <server> <app>",
        ),
        (
            "add orchard tally --purge",
            "usage: drydock app add <server> <app>",
        ),
        (
            "address orchard tally",
            "usage: drydock app address <server> <app>",
        ),
        (
            "address orchard tally --private --port 18080",
            "usage: drydock app address <server> <app>",
        ),
        (
            "address orchard tally --private --purge",
            "usage: drydock app address <server> <app>",
        ),
        (
            "address orchard web --remove",
            "usage: drydock app address <server> <app>",
        ),
        (
            "address orchard web --service ui --remove --private",
            "usage: drydock app address <server> <app>",
        ),
        (
            "address orchard web --service ui --remove --port 18081",
            "usage: drydock app address <server> <app>",
        ),
        (
            "add orchard web --service ui --private",
            "usage: drydock app add <server> <app>",
        ),
        (
            "remove orchard web --service ui",
            "usage: drydock app remove <server> <app>",
        ),
        (
            "remove orchard web --remove",
            "usage: drydock app remove <server> <app>",
        ),
        ("address orchard web --service ui --port 18081", NO_ADDRESS),
        ("address orchard web --service ui", NO_ADDRESS),
        (
            "address orchard web --service Ui --private",
            "service \"Ui\" must match",
        ),
        (
            "secrets orchard",
            "usage: drydock app secrets <server> <app>",
        ),
        (
            "secrets orchard tally --purge",
            "usage: drydock app secrets <server> <app>",
        ),
        (
            "secrets orchard tally --port 18080",
            "usage: drydock app secrets <server> <app>",
        ),
        ("secrets orchard tally --token x", "unknown option --token"),
        ("add orchard tally --port 0", "port 0 must be"),
        ("add orchard tally --port 70000", "port 70000 must be"),
        ("add orchard tally --port x", "--port must be a number"),
        ("add Orchard tally", "server name \"Orchard\" must match"),
        ("add orchard Tally", "app name \"Tally\" must match"),
        (
            "add orchard tally --private tally",
            "usage: drydock app add <server> <app>",
        ),
        (
            "add orchard tally --public Example",
            "hostname \"tally.Example\" must be",
        ),
        (
            "add orchard tally --secret API_KEY",
            "unknown option --secret",
        ),
        ("add orchard tally --yes --yes", "--yes given twice"),
        ("add orchard tally --base main", "unknown option --base"),
    ];
    for (line, message) in rows {
        let refused = app::parse(&words(line)).unwrap_err();

        assert!(refused.message.starts_with(message), "{line}: {refused:?}");
        assert_eq!(refused, Error::usage(refused.message.clone()), "{line}");
    }
}

#[test]
fn the_words_of_an_add_or_a_remove_make_the_request() {
    let flags = |request: Request| (request.dry_run, request.yes, request.json);
    let table = [
        (
            "add orchard tally --port 18080",
            add("tally", Some(18080), None, None),
            (false, false, false),
        ),
        (
            "add orchard tally",
            add("tally", None, None, None),
            (false, false, false),
        ),
        (
            "add orchard tally --port 18080 --private --public example.test --dry-run --yes --json",
            add(
                "tally",
                Some(18080),
                Some("tally"),
                Some("tally.example.test"),
            ),
            (true, true, true),
        ),
        (
            "address orchard web --private",
            switch_web(PRIVATE),
            (false, false, false),
        ),
        (
            "address orchard web --private --public example.test --yes",
            switch_web(BOTH),
            (false, true, false),
        ),
        (
            "address orchard web --service ui --port 18081 --private --public example.test",
            change_web(
                None,
                &[("ui", Some((18081, (true, Some("web-ui.example.test")))))],
            ),
            (false, false, false),
        ),
        (
            "address orchard web --service ui --remove",
            change_web(None, &[("ui", None)]),
            (false, false, false),
        ),
        (
            "remove orchard tally",
            remove_tally(false),
            (false, false, false),
        ),
        (
            "remove orchard tally --purge",
            remove_tally(true),
            (false, false, false),
        ),
        (
            "secrets orchard tally --dry-run --yes --json",
            Action::Secrets {
                server: orchard_name(),
                app: app_rig::app("tally"),
            },
            (true, true, true),
        ),
    ];
    for (line, action, expected) in table {
        let request = app::parse(&words(line)).unwrap();

        assert_eq!(request.action, action, "{line}");
        assert_eq!(flags(request), expected, "{line}");
    }
}

const ADDED: &str = "Add app tally to orchard (port 10620, private tally)\n\
    1. 1Password create ssh key: tally\n\
    2. orchard create app: tally\n\
    3. Tailscale wait answer from private address: tally\n\
    4. 1Password record app: tally\n\
    Undo: remove app tally from orchard, then purge its account and home\n\
    prepare\n\
    1/4 1Password create ssh key: tally\n\
    1/4 done\n\
    2/4 orchard create app: tally\n\
    note: orchard ran 2 steps\n\
    2/4 done\n\
    3/4 Tailscale wait answer from private address: tally\n\
    3/4 done\n\
    4/4 1Password record app: tally\n\
    4/4 done\n\
    note: To log in: ssh app-tally@orchard   key: 1Password item \"login key orchard tally\"\n\
    finished: done\n";

#[test]
fn an_add_with_no_port_prints_its_plan_and_each_event_and_how_to_deploy() {
    let apps = Apps::new();

    let (out, done) = run(&apps, "add orchard tally --private --yes");

    assert_eq!(out, ADDED);
    assert_eq!(done, Ok(()));
}

#[test]
fn a_purge_takes_out_the_app_an_add_made_and_a_remove_of_an_app_that_is_not_there_does_nothing() {
    let apps = Apps::added();

    let (_, purged) = run(&apps, "remove orchard tally --purge --yes");
    let (out, absent) = run(&apps, "remove orchard tally --yes");

    assert_eq!(purged, Ok(()));
    assert_eq!(apps.entry(), None);
    assert_eq!(out, "");
    assert_eq!(absent, Err(Error::failure("tally is not on orchard")));
}

const LAST_PUBLIC_REMOVED: &str = "Remove app web from orchard\n\
    1. Cloudflare remove address: web.example.test (add 0, change 0, destroy 1)\n\
    2. orchard remove tunnel: connector\n\
    3. Cloudflare remove tunnel: orchard (add 0, change 0, destroy 2)\n\
    4. orchard remove app: web\n\
    5. 1Password record app: web\n\
    prepare\n\
    1/5 Cloudflare remove address: web.example.test (add 0, change 0, destroy 1)\n\
    1/5 done\n\
    2/5 orchard remove tunnel: connector\n\
    2/5 done\n\
    3/5 Cloudflare remove tunnel: orchard (add 0, change 0, destroy 2)\n\
    3/5 done\n\
    4/5 orchard remove app: web\n\
    note: orchard ran 1 step\n\
    4/5 done\n\
    5/5 1Password record app: web\n\
    5/5 done\n\
    finished: done\n";

#[test]
fn a_remove_of_the_last_public_app_prints_and_takes_its_host_first_then_the_connector() {
    let apps = web_is(PUBLIC, false);

    let (out, done) = run(&apps, "remove orchard web --yes");

    assert_eq!(out, LAST_PUBLIC_REMOVED);
    assert_eq!(done, Ok(()));
}

#[test]
fn a_plan_with_nothing_to_undo_prints_no_undo_line() {
    let apps = Apps::added();

    let (out, done) = run(&apps, "remove orchard tally --dry-run");

    assert_eq!(
        out,
        "Remove app tally from orchard\n1. orchard remove app: tally\n2. 1Password record app: tally\n"
    );
    assert_eq!(done, Ok(()));
}

#[test]
fn a_dry_run_of_an_add_prints_its_plan_and_changes_nothing() {
    let apps = Apps::new();

    let (out, done) = run(&apps, "add orchard tally --private --dry-run");

    assert_eq!(out, ADDED.split("prepare\n").next().unwrap());
    assert_eq!(done, Ok(()));
    assert!(only_reads(&apps.calls()));
}

#[test]
fn a_dry_run_of_a_public_add_with_the_cloudflare_item_prints_the_address_row_and_changes_nothing() {
    let apps = Apps::new();
    apps.finds(&[
        (TUNNEL, "create"),
        (ROUTE, "create"),
        (RECORD_LANTERN, "create"),
    ]);
    let set_up = apps.calls().len();

    let (out, done) = run(&apps, "add orchard lantern --public example.test --dry-run");

    let plan = "Add app lantern to orchard (port 10620, public lantern.example.test)\n\
        1. 1Password create ssh key: lantern\n\
        2. Cloudflare create address: lantern.example.test (add 3, change 0, destroy 0)\n\
        3. orchard create app: lantern\n\
        4. 1Password record app: lantern\n\
        Undo: remove app lantern from orchard, then purge its account and home\n";
    assert_eq!(out, plan);
    assert_eq!(done, Ok(()));
    assert!(only_reads(&apps.calls_after(set_up)));
}

#[test]
fn a_public_add_with_no_cloudflare_item_is_refused_in_the_plan_asking_and_writing_nothing() {
    let refused = Error::failure(
        "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"drydock\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written.",
    );
    for flag in ["--yes", "--dry-run"] {
        let apps = Apps::new();

        let (out, done) = run(
            &apps,
            &format!("add orchard lantern --public example.test {flag}"),
        );

        assert_eq!((out.as_str(), done), ("", Err(refused.clone())), "{flag}");
        assert!(only_reads(&apps.calls()), "{flag}");
    }
}

#[test]
fn a_public_domain_the_token_does_not_see_in_cloudflare_is_refused_in_the_plan_and_writes_nothing()
{
    let apps = Apps::new();
    apps.finds(&[
        (TUNNEL, "create"),
        (ROUTE, "create"),
        (RECORD_LANTERN, "create"),
    ]);
    let set_up = apps.calls().len();

    let (out, done) = run(&apps, "add orchard lantern --public other.test --yes");

    let refused = Error::failure(
        "lantern.other.test is under none of the domains the token sees in Cloudflare: give the token Zone Read for that domain in Cloudflare",
    );
    assert_eq!((out.as_str(), done), ("", Err(refused)));
    assert!(only_reads(&apps.calls_after(set_up)));
}

// A private add whose Service is new: its host may need the person's approval.
fn needing_approval() -> Apps {
    let apps = Apps::new();
    apps.finds(&[(SERVICE_TALLY, "create")]);
    apps
}

const APPROVE: &str = "approve tally in Tailscale if required";

#[test]
fn the_approval_of_a_new_service_is_a_footnote_of_its_row_and_no_row_of_the_plan() {
    let (out, done) = run(&needing_approval(), "add orchard tally --private --yes");

    assert_eq!(done, Ok(()));
    let lines: Vec<&str> = out.lines().collect();
    let service = lines
        .iter()
        .position(|line| line.starts_with("2. Tailscale create private address:"))
        .unwrap();
    assert_eq!(lines[service + 1], format!("note: {APPROVE}"), "{out}");
    assert!(!out.contains("by hand"), "{out}");
}

#[test]
fn the_json_of_an_add_has_the_approval_as_the_footnote_of_its_step_and_no_footnote_key_on_the_others()
 {
    let (out, done) = run(
        &needing_approval(),
        "add orchard tally --private --dry-run --json",
    );

    assert_eq!(done, Ok(()));
    let plan: serde_json::Value = serde_json::from_str(out.lines().next().unwrap()).unwrap();
    let footnotes: Vec<Option<&serde_json::Value>> = plan["steps"]
        .as_array()
        .unwrap()
        .iter()
        .map(|step| step.get("footnote"))
        .collect();
    let approval = serde_json::json!(APPROVE);
    assert_eq!(
        footnotes,
        [None, Some(&approval), None, None, None],
        "{plan}"
    );
    assert!(!out.contains("by_hand"), "{out}");
}

#[test]
fn the_wait_for_the_service_prints_a_note_for_each_change_of_what_it_sees_and_not_for_each_look() {
    let apps = needing_approval();
    apps.service_says(
        &[NameUnresolved, NameUnresolved, NotAnswering, Answers],
        Duration::from_secs(3600),
    );

    let (out, done) = run(&apps, "add orchard tally --private --yes");

    assert_eq!(done, Ok(()));
    let waits: Vec<&str> = out
        .lines()
        .filter(|line| line.starts_with("note: private address tally: "))
        .collect();
    assert_eq!(
        waits,
        [
            "note: private address tally: the name does not resolve yet (usually its host is not approved)",
            "note: private address tally: approved, not answering (port 443)"
        ]
    );
}

#[test]
fn on_a_terminal_an_add_or_a_remove_is_asked_yes_or_no_and_not_for_the_servers_name() {
    // The words, the world the question is asked in, the answer, and the last line printed.
    type Made = fn() -> Apps;
    let rows: [(&str, Made, &str, &str); 3] = [
        (
            "add orchard tally --private",
            Apps::new,
            "n\n",
            "Nothing was done.",
        ),
        (
            "add orchard tally --private",
            Apps::new,
            "y\n",
            "finished: done",
        ),
        (
            "remove orchard tally --purge",
            Apps::added,
            "y\n",
            "finished: done",
        ),
    ];
    for (line, world, answer, last) in rows {
        let apps = world();
        let request = app::parse(&words(line)).unwrap();
        let mut out = Vec::new();

        let done = server::drive(
            &request,
            &runner_of(&[]),
            &apps.engine(),
            true,
            &mut Cursor::new(answer),
            &mut out,
        );

        let out = String::from_utf8(out).unwrap();
        assert_eq!(done, Ok(()), "{line} {answer:?}");
        assert!(out.contains("Do this? [y/N] "), "{out}");
        assert!(
            out.ends_with(&format!("{last}\n")),
            "{line} {answer:?}: {out}"
        );
    }
}
