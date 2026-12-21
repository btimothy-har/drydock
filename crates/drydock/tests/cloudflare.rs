//! The Cloudflare credential, through stand-in `op` and `curl` programs that write down what
//! they were given.

mod common;

use common::{FakeOp, NO_WAIT, runner_of, stepping, wait};
use drydock::cloudflare::{Answers, Outcome, keep, read, required};
use drydock::op::OpClient;
use drydock::vendor::Check;
use drydock_core::error::Result;
use serde_json::json;

const TOKEN: &str = "cf_TOKEN-0123.abc";
const NOT_AN_ITEM: &str = "[ERROR] \"cloudflare\" isn't an item in the \"drydock\" vault.\n";
const ZONE_123: &str = r#"{"success":true,"result":[{"id":"z1","account":{"id":"acc123"}}]}"#;
const ZONE_1: &str = r#"{"success":true,"result":[{"id":"z1","account":{"id":"acc1"}}]}"#;
const ZONE_2: &str = r#"{"success":true,"result":[{"id":"z2","account":{"id":"acc2"}}]}"#;
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";

fn words(args: &str) -> Vec<String> {
    args.split('|').map(str::to_owned).collect()
}

fn answers(domains: &str) -> Answers {
    Answers::new(TOKEN.to_owned(), domains).unwrap()
}

// A client of a vault that is not the default, so that a vault written into the code is seen.
fn in_harbor(op: &FakeOp) -> OpClient {
    op.client(NO_WAIT, &[("DRYDOCK_VAULT", "harbor")])
}

// `op` that has no such item and takes the write.
fn fresh() -> FakeOp {
    FakeOp::new(&[("", NOT_AN_ITEM, 1), ("", "", 0)])
}

// What `keep` returned and the check lines it reported; `zones` are the answers of the
// stand-in `curl` per call (`zone-<domain>`).
fn kept(
    op: &FakeOp,
    client: OpClient,
    zones: &[(&str, &str, i32)],
    domains: &str,
) -> (Result<Outcome>, Vec<Check>) {
    let curl = op.curl(zones);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let mut reported = Vec::new();
    let result = keep(&runner, &client, answers(domains), |check| {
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
fn what_was_typed_becomes_sorted_lower_case_domains_or_a_sentence_that_repeats_none_of_it() {
    let both = answers("Beta.test, alpha.test  alpha.test");
    let names: Vec<_> = both.domains.iter().map(|zone| zone.as_str()).collect();
    assert_eq!(names, ["alpha.test", "beta.test"]);
    assert!(!format!("{both:?}").contains(TOKEN));

    for (case, token, domains, want) in [
        ("no domain", TOKEN, "   ", "name at least one domain"),
        (
            "a word that is not a name",
            TOKEN,
            "alpha.test not_a_name",
            "domain 2 is not a name like example.test",
        ),
        (
            "a token with a space",
            "bad token",
            "alpha.test",
            "a token must be one or more of A-Za-z0-9._=+/-",
        ),
        (
            "an empty token",
            "",
            "alpha.test",
            "a token must be one or more of A-Za-z0-9._=+/-",
        ),
    ] {
        let error = Answers::new(token.to_owned(), domains).unwrap_err();
        assert_eq!(error.message, want, "{case}");
    }
}

#[test]
fn a_valid_token_is_checked_for_each_domain_then_kept_by_one_write_with_the_template_on_standard_input()
 {
    let op = fresh();
    let zones = [
        ("zone-alpha.test", ZONE_123, 0),
        ("zone-beta.test", ZONE_123, 0),
    ];

    let (result, reported) = kept(&op, in_harbor(&op), &zones, "beta.test alpha.test");

    assert!(matches!(result, Ok(Outcome::Made)), "{result:?}");
    assert_eq!(
        reported,
        [Check {
            what: "Cloudflare",
            outcome: Ok("token valid; 2 domains in your account".to_owned())
        }]
    );
    for (n, domain) in [(1, "alpha.test"), (2, "beta.test")] {
        let (argv, stdin) = op.curl_run(n).unwrap();
        let url = format!("https://api.cloudflare.com/client/v4/zones?name={domain}");
        let fixed = "--disable|--silent|--show-error|--fail|--max-time|20|--header|@-";
        assert_eq!(argv, [words(fixed), vec![url]].concat());
        assert_eq!(stdin, format!("Authorization: Bearer {TOKEN}\n"));
    }
    assert!(op.curl_run(3).is_none());
    let read_item = "item|get|cloudflare|--vault|harbor|--format|json";
    assert_eq!(op.argv(1).unwrap(), words(read_item));
    assert_eq!(op.argv(2).unwrap(), words("item|create|--vault|harbor"));
    assert!(op.argv(3).is_none());
    let sent: serde_json::Value = serde_json::from_str(&op.stdin(2)).unwrap();
    assert_eq!(
        sent,
        json!({"title": "cloudflare", "category": "SECURE_NOTE", "fields": [
            {"label": "cloudflare api token", "type": "CONCEALED", "value": TOKEN},
            {"label": "domains", "type": "STRING", "value": "alpha.test beta.test"},
            {"label": "account", "type": "STRING", "value": "acc123"}]})
    );
    for call in [1, 2] {
        let argv = op.argv(call).unwrap().join(" ");
        assert!(!argv.contains(TOKEN) && !argv.contains("acc123") && !argv.contains(".test"));
    }
}

#[test]
fn one_domain_is_counted_in_the_singular() {
    let op = fresh();

    let (_, reported) = kept(
        &op,
        op.child(),
        &[("zone-alpha.test", ZONE_123, 0)],
        "alpha.test",
    );

    assert_eq!(
        reported[0].outcome,
        Ok("token valid; 1 domain in your account".to_owned())
    );
}

#[test]
fn a_check_that_fails_is_reported_and_writes_nothing() {
    let cannot_see = "the token cannot see the domain alpha.test in Cloudflare: check the token's zone and DNS permissions and its domain list";
    let two_accounts = "these domains are in different Cloudflare accounts: alpha.test and beta.test; add one account's domains only";
    let no_account = r#"{"success":true,"result":[{"id":"z1"}]}"#;
    for (case, zones, why, curl_runs) in [
        (
            "curl refused",
            vec![("zone-alpha.test", "", 22)],
            REFUSED,
            1,
        ),
        (
            "a domain the token cannot see",
            vec![("zone-alpha.test", r#"{"success":true,"result":[]}"#, 0)],
            cannot_see,
            1,
        ),
        (
            "two accounts",
            vec![
                ("zone-alpha.test", ZONE_1, 0),
                ("zone-beta.test", ZONE_2, 0),
            ],
            two_accounts,
            2,
        ),
        (
            "success false",
            vec![("zone-alpha.test", r#"{"success":false,"result":[]}"#, 0)],
            REFUSED,
            1,
        ),
        (
            "not json",
            vec![("zone-alpha.test", "not json", 0)],
            REFUSED,
            1,
        ),
        (
            "a zone without an account",
            vec![("zone-alpha.test", no_account, 0)],
            REFUSED,
            1,
        ),
    ] {
        let op = fresh();

        let (result, reported) = kept(&op, op.child(), &zones, "alpha.test beta.test");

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
    let complete = item(&all_fields());
    let only_token = item(&all_fields()[..1]);
    for (case, existing) in [("a complete item", complete), ("half an item", only_token)] {
        let op = FakeOp::new(&[(&existing, "", 0)]);

        let (result, reported) = kept(&op, op.child(), &[], "alpha.test");

        assert!(
            matches!(result, Ok(Outcome::AlreadyThere)),
            "{case}: {result:?}"
        );
        assert!(reported.is_empty(), "{case}");
        assert!(op.curl_run(1).is_none() && op.argv(2).is_none(), "{case}");
    }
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
        &[("zone-alpha.test", ZONE_123, 0)],
        "alpha.test",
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
        &[("zone-alpha.test", ZONE_123, 0)],
        "alpha.test",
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
fn the_kept_item_reads_back_as_the_credential_and_asks_op_once_and_curl_never() {
    let op = FakeOp::new(&[(&item(&all_fields()), "", 0)]);

    let credential = read(&op.child()).unwrap().unwrap();

    let names: Vec<_> = credential
        .domains
        .iter()
        .map(|zone| zone.as_str())
        .collect();
    assert_eq!(names, ["alpha.test", "beta.test"]);
    assert_eq!(credential.account.as_str(), "acc123");
    assert_eq!(op.reveal(&credential.token), TOKEN);
    assert!(!format!("{credential:?}").contains(TOKEN));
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
        "Cloudflare is not set up: there is no item \"cloudflare\" in vault \"harbor\". Add the public address on the drydock screen, in a terminal; nothing was asked or written."
    );
    assert!(op.curl_run(1).is_none() && op.argv(3).is_none());
    assert_eq!(
        op.argv(2).unwrap(),
        words("item|get|cloudflare|--vault|harbor|--format|json")
    );
}

#[test]
fn an_item_that_lacks_a_field_or_holds_a_bad_domain_is_an_error_naming_what_to_do() {
    let edit = "edit it in the 1Password app, or delete it there and add the address again";
    let mut bad_domain = all_fields();
    bad_domain[1].2 = "alpha.test Not-A-Name";
    let mut cases = vec![(
        "a bad domain",
        item(&bad_domain),
        "the item \"cloudflare\" has a domain that is not a name like example.test: edit it in the 1Password app".to_owned(),
    )];
    let mut no_domain = all_fields();
    no_domain[1].2 = " , ";
    cases.push((
        "an emptied domain list",
        item(&no_domain),
        format!("the item \"cloudflare\" names no domain: {edit}"),
    ));
    for (i, label) in ["cloudflare api token", "domains", "account"]
        .iter()
        .enumerate()
    {
        let mut fields = all_fields();
        fields.remove(i);
        cases.push((
            "a missing field",
            item(&fields),
            format!("the item \"cloudflare\" has no field \"{label}\": {edit}"),
        ));
    }
    for (case, existing, want) in cases {
        let op = FakeOp::new(&[(&existing, "", 0)]);

        let error = read(&op.child()).unwrap_err();

        assert_eq!(error.message, want, "{case}");
    }
}
