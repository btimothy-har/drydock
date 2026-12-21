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
