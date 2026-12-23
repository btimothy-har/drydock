//! The Cloudflare credential, through stand-in `op` and `curl` programs that write down what
//! they were given.

mod common;

use std::time::Duration;

use common::{FakeOp, NO_WAIT, runner_of, stepping, wait};
use drydock::cloudflare::{Found, Outcome, Zones, keep, read, required};
use drydock::op::OpClient;
use drydock::vendor::{Check, Vendors};
use drydock_core::error::Result;
use drydock_core::process::Secret;
use serde_json::json;

const TOKEN: &str = "cf_TOKEN-0123.abc";
const NOT_AN_ITEM: &str = "[ERROR] \"cloudflare\" isn't an item in the \"drydock\" vault.\n";
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";

fn words(args: &str) -> Vec<String> {
    args.split('|').map(str::to_owned).collect()
}

fn token() -> Secret {
    Secret::token(TOKEN.to_owned()).unwrap()
}

// A client of a vault that is not the default, so that a vault written into the code is seen.
fn in_harbor(op: &FakeOp) -> OpClient {
    op.client(NO_WAIT, &[("DRYDOCK_VAULT", "harbor")])
}

// `op` that has no such item and takes the write.
fn fresh() -> FakeOp {
    FakeOp::new(&[("", NOT_AN_ITEM, 1), ("", "", 0)])
}

// One page of the list of zones: each (name, account), and how many pages the list has.
fn zone_list(zones: &[(&str, &str)], total_pages: u32) -> String {
    let result: Vec<_> = zones
        .iter()
        .map(|(name, account)| json!({"id": "z", "name": name, "account": {"id": account}}))
        .collect();
    json!({"success": true, "result": result, "result_info": {"total_pages": total_pages}})
        .to_string()
}

// What `keep` returned and the check lines it reported; `zones` are the answers of the
// stand-in `curl` per call (`zones-<page>`).
fn kept(
    op: &FakeOp,
    client: OpClient,
    zones: &[(&str, String, i32)],
) -> (Result<Outcome>, Vec<Check>) {
    let answers: Vec<(&str, &str, i32)> = zones
        .iter()
        .map(|(call, body, status)| (*call, body.as_str(), *status))
        .collect();
    let curl = op.curl(&answers);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let mut reported = Vec::new();
    let result = keep(&runner, &client, token(), |check| {
        reported.push(check.clone());
    });
    (result, reported)
}

fn failed(why: &str) -> Vec<Check> {
    vec![Check {
        what: "Cloudflare",
        outcome: Err(why.to_owned()),
    }]
}

fn item(fields: &[(&str, &str, &str)]) -> String {
    let fields: Vec<_> = fields
        .iter()
        .map(|(label, kind, value)| json!({"label": label, "type": kind, "value": value}))
        .collect();
    json!({"title": "cloudflare", "fields": fields}).to_string()
}

fn all_fields() -> Vec<(&'static str, &'static str, &'static str)> {
    vec![
        ("cloudflare api token", "CONCEALED", TOKEN),
        ("domains", "STRING", "beta.test alpha.test"),
        ("account", "STRING", "acc123"),
    ]
}

#[test]
fn a_valid_token_lists_the_zones_it_sees_then_keeps_the_token_by_one_write_with_the_template_on_standard_input()
 {
    let op = fresh();
    let page = zone_list(&[("beta.test", "acc123"), ("alpha.test", "acc123")], 1);

    let (result, reported) = kept(&op, in_harbor(&op), &[("zones-1", page, 0)]);

    assert_eq!(result.unwrap(), Outcome::Made);
    assert_eq!(
        reported,
        [Check {
            what: "Cloudflare",
            outcome: Ok("token valid; 2 domains found: alpha.test, beta.test".to_owned())
        }]
    );
    let (argv, stdin) = op.curl_run(1).unwrap();
    let url = "https://api.cloudflare.com/client/v4/zones?page=1&per_page=50".to_owned();
    let fixed = "--disable|--silent|--show-error|--fail|--max-time|20|--header|@-";
    assert_eq!(argv, [words(fixed), vec![url]].concat());
    assert_eq!(stdin, format!("Authorization: Bearer {TOKEN}\n"));
    assert!(op.curl_run(2).is_none());
    let read_item = "item|get|cloudflare|--vault|harbor|--format|json";
    assert_eq!(op.argv(1).unwrap(), words(read_item));
    assert_eq!(op.argv(2).unwrap(), words("item|create|--vault|harbor"));
    assert!(op.argv(3).is_none());
    let sent: serde_json::Value = serde_json::from_str(&op.stdin(2)).unwrap();
    assert_eq!(
        sent,
        json!({"title": "cloudflare", "category": "SECURE_NOTE", "fields": [
            {"label": "cloudflare api token", "type": "CONCEALED", "value": TOKEN}]})
    );
    for call in [1, 2] {
        let argv = op.argv(call).unwrap().join(" ");
        assert!(!argv.contains(TOKEN) && !argv.contains("acc123") && !argv.contains(".test"));
    }
}

#[test]
fn a_list_of_several_pages_is_read_to_its_last_page() {
    let op = fresh();
    let zones = [
        ("zones-1", zone_list(&[("alpha.test", "acc123")], 2), 0),
        (
            "zones-2",
            zone_list(&[("Beta.test", "acc123"), ("alpha.test", "acc123")], 2),
            0,
        ),
    ];

    let (result, reported) = kept(&op, op.child(), &zones);

    assert_eq!(result.unwrap(), Outcome::Made);
    assert_eq!(
        reported[0].outcome,
        Ok("token valid; 2 domains found: alpha.test, beta.test".to_owned())
    );
    let urls: Vec<_> = [1, 2]
        .map(|n| op.curl_run(n).unwrap().0.last().unwrap().clone())
        .to_vec();
    assert_eq!(
        urls,
        [
            "https://api.cloudflare.com/client/v4/zones?page=1&per_page=50",
            "https://api.cloudflare.com/client/v4/zones?page=2&per_page=50"
        ]
    );
    assert!(op.curl_run(3).is_none());
}

#[test]
fn one_domain_is_counted_in_the_singular() {
    let op = fresh();

    let (_, reported) = kept(
        &op,
        op.child(),
        &[("zones-1", zone_list(&[("alpha.test", "acc123")], 1), 0)],
    );

    assert_eq!(
        reported[0].outcome,
        Ok("token valid; 1 domain found: alpha.test".to_owned())
    );
}

#[test]
fn a_check_that_fails_is_reported_and_writes_nothing() {
    let no_zone = "the token sees no domain in Cloudflare: give it Zone Read permission for the domains to use, and check the zones it covers";
    let two_accounts = "the token sees domains in more than one Cloudflare account: limit the token to one account, in Cloudflare";
    let no_account = r#"{"success":true,"result":[{"id":"z1","name":"alpha.test"}]}"#;
    let one = |name: &str, account: &str, pages: u32| zone_list(&[(name, account)], pages);
    for (case, zones, why, curl_runs) in [
        (
            "curl refused",
            vec![("zones-1", String::new(), 22)],
            REFUSED,
            1,
        ),
        (
            "no zone",
            vec![("zones-1", zone_list(&[], 1), 0)],
            no_zone,
            1,
        ),
        (
            "two accounts on one page",
            vec![(
                "zones-1",
                zone_list(&[("alpha.test", "acc1"), ("beta.test", "acc2")], 1),
                0,
            )],
            two_accounts,
            1,
        ),
        (
            "two accounts over two pages",
            vec![
                ("zones-1", one("alpha.test", "acc1", 2), 0),
                ("zones-2", one("beta.test", "acc2", 2), 0),
            ],
            two_accounts,
            2,
        ),
        (
            "success false",
            vec![("zones-1", r#"{"success":false,"result":[]}"#.to_owned(), 0)],
            REFUSED,
            1,
        ),
        (
            "not json",
            vec![("zones-1", "not json".to_owned(), 0)],
            REFUSED,
            1,
        ),
        (
            "a zone without an account",
            vec![("zones-1", no_account.to_owned(), 0)],
            REFUSED,
            1,
        ),
        (
            "a second page that curl refuses",
            vec![
                ("zones-1", one("alpha.test", "acc1", 2), 0),
                ("zones-2", String::new(), 22),
            ],
            REFUSED,
            2,
        ),
    ] {
        let op = fresh();

        let (result, reported) = kept(&op, op.child(), &zones);

        assert!(
            matches!(result, Ok(Outcome::CheckFailed)),
            "{case}: {result:?}"
        );
        assert_eq!(reported, failed(why), "{case}");
        assert_eq!(op.recorded("count").unwrap(), "1\n", "{case}");
        assert!(op.argv(2).is_none(), "{case}");
        assert!(op.curl_run(curl_runs + 1).is_none(), "{case}");
    }
}

#[test]
fn an_item_that_is_already_there_is_an_outcome_before_any_check_or_write() {
    let op = FakeOp::new(&[(&item(&all_fields()[..1]), "", 0)]);

    let (result, reported) = kept(&op, op.child(), &[]);

    assert_eq!(result.unwrap(), Outcome::AlreadyThere);
    assert!(reported.is_empty());
    assert!(op.curl_run(1).is_none() && op.argv(2).is_none());
}

#[test]
fn an_item_that_is_there_without_the_token_ends_the_submission_with_what_it_lacks() {
    let op = FakeOp::new(&[(&item(&all_fields()[1..]), "", 0)]);

    let (result, reported) = kept(&op, op.child(), &[]);

    let error = result.unwrap_err();
    assert!(
        error.message.contains(r#"no field "cloudflare api token""#),
        "{}",
        error.message
    );
    assert!(reported.is_empty());
    assert!(op.curl_run(1).is_none() && op.argv(2).is_none());
}

#[test]
fn a_write_op_refuses_is_a_fixed_sentence_that_holds_none_of_what_op_said() {
    let op = FakeOp::new(&[
        ("", NOT_AN_ITEM, 1),
        ("", &format!("[ERROR] template says {TOKEN}\n"), 1),
    ]);

    let (result, _) = kept(
        &op,
        op.child(),
        &[("zones-1", zone_list(&[("alpha.test", "acc123")], 1), 0)],
    );

    assert_eq!(
        result.unwrap_err().message,
        "1Password did not make the item \"cloudflare\": check 1Password and try again"
    );
}

#[test]
fn nobody_approving_1password_ends_the_keep_before_curl_is_run() {
    let op = FakeOp::new(&[("", "[ERROR] authorization timeout\n", 1)]);
    let client = op.client(wait(300, 0), &[]).with_clock(stepping(100));

    let (result, _) = kept(
        &op,
        client,
        &[("zones-1", zone_list(&[("alpha.test", "acc123")], 1), 0)],
    );

    assert!(
        result
            .unwrap_err()
            .message
            .contains("did not approve this Mac")
    );
    assert!(op.curl_run(1).is_none());
}

#[test]
fn an_item_that_still_has_domains_and_account_fields_reads_as_the_token_alone() {
    let op = FakeOp::new(&[(&item(&all_fields()), "", 0)]);

    let token = read(&op.child()).unwrap().unwrap();

    assert_eq!(op.reveal(&token), TOKEN);
    assert_eq!(op.recorded("count").unwrap(), "1\n");
    assert!(op.curl_run(1).is_none() && op.argv(2).is_none());
}

#[test]
fn with_no_item_the_plain_path_says_what_is_missing_and_starts_nothing() {
    let op = FakeOp::new(&[("", NOT_AN_ITEM, 1)]);

    let none = read(&op.child()).unwrap();
    let missing = required(&in_harbor(&op)).unwrap_err();

    assert!(none.is_none());
    assert_eq!(
        missing.message,
        "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"harbor\". Set it up on the drydock screen, in a terminal (Enter on the Cloudflare row); nothing was asked or written."
    );
    assert!(op.curl_run(1).is_none() && op.argv(3).is_none());
    assert_eq!(
        op.argv(2).unwrap(),
        words("item|get|cloudflare|--vault|harbor|--format|json")
    );
}

#[test]
fn an_item_without_the_token_field_is_an_error_naming_the_field_and_what_to_do() {
    let op = FakeOp::new(&[(&item(&all_fields()[1..]), "", 0)]);

    let error = read(&op.child()).err().unwrap();

    assert_eq!(
        error.message,
        "the item \"cloudflare\" has no field \"cloudflare api token\": edit it in the 1Password app, or delete it there and set Cloudflare up again on the drydock screen's Cloudflare row"
    );
}

// The page of zones the stand-in `curl` answers to the list; calling again with other zones
// changes the answer of the same stand-in.
fn answering(op: &FakeOp, zones: &[(&str, &str)]) -> std::path::PathBuf {
    op.curl(&[("zones-1", &zone_list(zones, 1), 0)])
}

// How many times the stand-in `curl` was run.
fn asks(op: &FakeOp) -> usize {
    (1..).take_while(|&n| op.curl_run(n).is_some()).count()
}

fn names(found: &Found) -> Vec<&str> {
    found.domains.iter().map(|zone| zone.as_str()).collect()
}

#[test]
fn two_asks_inside_the_ttl_are_answered_by_cloudflare_once() {
    let op = FakeOp::new(&[]);
    let runner = runner_of(&[("DRYDOCK_CURL", &answering(&op, &[("alpha.test", "acc1")]))]);
    let vendors = Vendors::new(&runner);
    let zones = Zones::default();
    let first = zones.get(&vendors, &token()).unwrap();
    answering(&op, &[("beta.test", "acc1")]);

    let second = zones.get(&vendors, &token()).unwrap();

    assert_eq!(
        (names(&first), names(&second)),
        (vec!["alpha.test"], vec!["alpha.test"])
    );
    assert_eq!(asks(&op), 1);
}

#[test]
fn an_answer_older_than_the_ttl_is_asked_again() {
    let op = FakeOp::new(&[]);
    let runner = runner_of(&[("DRYDOCK_CURL", &answering(&op, &[("alpha.test", "acc1")]))]);
    let vendors = Vendors::new(&runner);
    let zones = Zones::with_ttl(Duration::ZERO);
    zones.get(&vendors, &token()).unwrap();
    answering(&op, &[("beta.test", "acc1")]);

    let second = zones.get(&vendors, &token()).unwrap();

    assert_eq!(names(&second), ["beta.test"]);
    assert_eq!(asks(&op), 2);
}

#[test]
fn an_ask_that_fails_leaves_the_answer_kept_as_it_was() {
    let op = FakeOp::new(&[]);
    let runner = runner_of(&[("DRYDOCK_CURL", &answering(&op, &[("alpha.test", "acc1")]))]);
    let vendors = Vendors::new(&runner);
    let zones = Zones::default();
    zones.get(&vendors, &token()).unwrap();
    op.curl(&[("zones-1", "", 22)]);
    assert_eq!(
        zones.fresh(&vendors, &token()).unwrap_err().message,
        REFUSED
    );
    answering(&op, &[("beta.test", "acc1")]);

    let next = zones.get(&vendors, &token()).unwrap();

    assert_eq!(names(&next), ["alpha.test"]);
    assert_eq!(asks(&op), 2);
}

#[test]
fn an_ask_that_fails_is_not_kept() {
    let op = FakeOp::new(&[]);
    let curl = op.curl(&[("zones-1", "", 22)]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let vendors = Vendors::new(&runner);
    let zones = Zones::default();
    assert_eq!(zones.get(&vendors, &token()).unwrap_err().message, REFUSED);
    answering(&op, &[("alpha.test", "acc1")]);

    let second = zones.get(&vendors, &token()).unwrap();

    assert_eq!(names(&second), ["alpha.test"]);
    assert_eq!(asks(&op), 2);
}
