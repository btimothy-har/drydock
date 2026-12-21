//! The worker of the Cloudflare page: what it sends the screen while the credential is checked and
//! kept, over stand-ins of `curl` and of `op`.

mod common;

use common::{FakeOp, runner_of};
use drydock::cloudflare::{Answers, Outcome};
use drydock::screen::{Msg, keep_action};
use drydock::vendor::Check;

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
fn a_submission_ends_with_one_kept_whether_the_check_failed_the_item_was_there_or_it_could_not_be_made() {
    let there = r#"{"title":"cloudflare","fields":[]}"#;
    let op_says_token = format!("[ERROR] template says {TOKEN}\n");
    // (case, what `op` answers in turn, what curl answers: body and status, the lines told)
    let table = [
        ("a failed check", vec![("", NOT_AN_ITEM, 1)], ("", 22), 1),
        ("an item already there", vec![(there, "", 0)], ("", 22), 0),
        ("an item that cannot be made", vec![("", NOT_AN_ITEM, 1), ("", &op_says_token, 1)], (ZONE, 0), 1),
    ];
    for (case, replies, (body, status), lines) in table {
        let op = FakeOp::new(&replies);
        let curl = op.curl(&[("zone-alpha.test", body, status)]);
        let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
        let answers = Answers::new(TOKEN.to_owned(), "alpha.test").unwrap();
        let mut sent = Vec::new();

        keep_action(&runner, &op.child(), answers, &mut |msg| sent.push(msg));

        let (last, told) = sent.split_last().unwrap();
        assert!(matches!(last, Msg::CloudflareKept(_)), "{case}");
        assert!(told.iter().all(|msg| matches!(msg, Msg::CloudflareChecked(_))), "{case}");
        assert_eq!(told.len(), lines, "{case}");
    }
}
