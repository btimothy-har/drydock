//! The worker of the Cloudflare page: what it sends the screen while the credential is checked and
//! kept, over stand-ins of `curl` and of `op`.

mod common;

use common::{FakeOp, runner_of};
use drydock::cloudflare::{Answers, Outcome};
use drydock::screen::{Msg, keep_action};
use drydock::vendor::Check;
use drydock_core::error::Error;

const TOKEN: &str = "cf_TOKEN-0123.abc";
const NOT_AN_ITEM: &str = "[ERROR] \"cloudflare\" isn't an item in the \"drydock\" vault.\n";
const ZONE: &str = r#"{"success":true,"result":[{"id":"z1","account":{"id":"acc123"}}]}"#;

#[test]
fn a_good_token_is_told_checked_then_kept_once_with_the_token_on_standard_input() {
    let op = FakeOp::new(&[("", NOT_AN_ITEM, 1), ("", "", 0)]);
    let curl = op.curl(&[("zone-alpha.test", ZONE, 0)]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let answers = Answers::new(TOKEN.to_owned(), "alpha.test").unwrap();
    let mut sent = Vec::new();

    keep_action(&runner, &op.child(), answers, &mut |msg| sent.push(msg));

    let [
        Msg::CloudflareChecked(line),
        Msg::CloudflareKept(Ok(Outcome::Made)),
    ] = &sent[..]
    else {
        panic!(
            "expected the line then the end, got {} messages",
            sent.len()
        );
    };
    let told = Check {
        what: "Cloudflare",
        outcome: Ok("token valid; 1 domain in your account".to_owned()),
    };
    assert_eq!(line, &told);
    assert!(op.stdin(2).contains(TOKEN));
}

#[test]
#[rustfmt::skip]
fn a_submission_tells_its_check_lines_then_how_it_ended_once_and_writes_only_a_good_token() {
    let there = r#"{"title":"cloudflare","fields":[]}"#;
    let op_says_token = format!("[ERROR] template says {TOKEN}\n");
    let line = |outcome: Result<&str, &str>| Check {
        what: "Cloudflare",
        outcome: outcome.map(str::to_owned).map_err(str::to_owned),
    };
    let refused = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";
    let not_made = Error::failure("1Password did not make the item \"cloudflare\": check 1Password and try again");
    // (case, what `op` answers in turn, what curl answers: body and status, the lines told, how it
    // ended, whether an item was written)
    let table = [
        ("a failed check", vec![("", NOT_AN_ITEM, 1)], ("", 22), vec![line(Err(refused))], Ok(Outcome::CheckFailed), false),
        ("an item already there", vec![(there, "", 0)], ("", 22), vec![], Ok(Outcome::AlreadyThere), false),
        ("an item that cannot be made", vec![("", NOT_AN_ITEM, 1), ("", &op_says_token, 1)], (ZONE, 0), vec![line(Ok("token valid; 1 domain in your account"))], Err(not_made), true),
    ];
    for (case, replies, (body, status), want_told, want_end, wrote) in table {
        let op = FakeOp::new(&replies);
        let curl = op.curl(&[("zone-alpha.test", body, status)]);
        let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
        let answers = Answers::new(TOKEN.to_owned(), "alpha.test").unwrap();
        let mut sent = Vec::new();

        keep_action(&runner, &op.child(), answers, &mut |msg| sent.push(msg));

        let (Some(Msg::CloudflareKept(end)), told) = (sent.pop(), sent) else {
            panic!("{case}: the last message is not the end");
        };
        let told: Vec<Check> = told
            .into_iter()
            .map(|msg| match msg {
                Msg::CloudflareChecked(check) => check,
                _ => panic!("{case}: a message other than a check line before the end"),
            })
            .collect();
        assert_eq!((told, end), (want_told, want_end), "{case}");
        assert_eq!(op.argv(2).is_some(), wrote, "{case}");
    }
}
