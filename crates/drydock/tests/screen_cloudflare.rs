//! The workers of the Cloudflare page and of the add form: what they send the screen while the
//! credential is checked and kept, and what Cloudflare says of the token, over stand-ins of `curl`
//! and of `op`.

mod common;

use common::{FakeOp, runner_of};
use drydock::cloudflare::{Outcome, Zones};
use drydock::screen::{Cloudflare, Msg, keep_action, read_cloudflare_action};
use drydock::vendor::Check;
use drydock_core::error::Error;
use drydock_core::process::Secret;
use drydock_core::types::Zone;

const TOKEN: &str = "cf_TOKEN-0123.abc";
const NOT_AN_ITEM: &str = "[ERROR] \"cloudflare\" isn't an item in the \"drydock\" vault.\n";
const ZONE: &str =
    r#"{"success":true,"result":[{"id":"z1","name":"alpha.test","account":{"id":"acc123"}}]}"#;
const THERE: &str = r#"{"title":"cloudflare","fields":[{"label":"cloudflare api token","type":"CONCEALED","value":"cf_TOKEN-0123.abc"}]}"#;
const REFUSED: &str = "Cloudflare refused the token or did not answer: check that it is an active API token with zone read, and that this Mac is online";

#[test]
#[rustfmt::skip]
fn a_submission_tells_its_check_lines_then_how_it_ended_once_and_asks_op_to_make_the_item_only_for_a_good_token() {
    let op_says_token = format!("[ERROR] template says {TOKEN}\n");
    let line = |outcome: Result<&str, &str>| Check {
        what: "Cloudflare",
        outcome: outcome.map(str::to_owned).map_err(str::to_owned),
    };
    let not_made = Error::failure("1Password did not make the item \"cloudflare\": check 1Password and try again");
    // (case, what `op` answers in turn, what curl answers: body and status, the lines told, how it
    // ended, whether `op` was asked to make the item)
    let table = [
        ("a good token", vec![("", NOT_AN_ITEM, 1), ("", "", 0)], (ZONE, 0), vec![line(Ok("token valid; 1 domain found: alpha.test"))], Ok(Outcome::Made), true),
        ("a failed check", vec![("", NOT_AN_ITEM, 1)], ("", 22), vec![line(Err(REFUSED))], Ok(Outcome::CheckFailed), false),
        ("an item already there", vec![(THERE, "", 0)], ("", 22), vec![], Ok(Outcome::AlreadyThere), false),
        ("an item that cannot be made", vec![("", NOT_AN_ITEM, 1), ("", &op_says_token, 1)], (ZONE, 0), vec![line(Ok("token valid; 1 domain found: alpha.test"))], Err(not_made), true),
    ];
    for (case, replies, (body, status), want_told, want_end, wrote) in table {
        let op = FakeOp::new(&replies);
        let curl = op.curl(&[("zones-1", body, status)]);
        let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
        let token = Secret::token(TOKEN.to_owned()).unwrap();
        let mut sent = Vec::new();

        keep_action(&runner, &op.child(), &Zones::default(), token, &mut |msg| sent.push(msg));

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

#[test]
#[rustfmt::skip]
fn the_read_of_the_token_sends_what_cloudflare_says_of_it_once() {
    let alpha = Zone::try_from("alpha.test".to_owned()).unwrap();
    let no_token = r#"{"title":"cloudflare","fields":[]}"#;
    let unusable = r#"the item "cloudflare" has no field "cloudflare api token": edit it in the 1Password app, or delete it there and set Cloudflare up again on the drydock screen's Cloudflare row"#;
    // (case, what `op` answers, what curl answers: body and status, what is sent)
    let table = [
        ("an item and the zones", (THERE, "", 0), (ZONE, 0), Cloudflare::Domains(vec![alpha])),
        ("no item", ("", NOT_AN_ITEM, 1), (ZONE, 0), Cloudflare::NotSet),
        ("an item and no answer", (THERE, "", 0), ("", 22), Cloudflare::Refused(REFUSED.to_owned())),
        ("an item with no token", (no_token, "", 0), (ZONE, 0), Cloudflare::Unreadable(unusable.to_owned())),
    ];
    for (case, reply, (body, status), want) in table {
        let op = FakeOp::new(&[reply]);
        let curl = op.curl(&[("zones-1", body, status)]);
        let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
        let mut sent = Vec::new();

        read_cloudflare_action(&runner, &op.child(), &Zones::default(), false, &mut |msg| sent.push(msg));

        let [Msg::CloudflareRead { fresh: false, answer: read }] = &sent[..] else {
            panic!("{case}: expected one answer, got {} messages", sent.len());
        };
        assert_eq!(read, &want, "{case}");
    }
}

#[test]
fn a_token_newly_kept_makes_the_answer_kept_for_the_one_before_stale() {
    // `op`: the read of the first ask, then keep finds no item and makes one, then the read of
    // the second ask.
    let op = FakeOp::new(&[
        (THERE, "", 0),
        ("", NOT_AN_ITEM, 1),
        ("", "", 0),
        (THERE, "", 0),
    ]);
    let curl = op.curl(&[("zones-1", ZONE, 0)]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let zones = Zones::default();
    read_cloudflare_action(&runner, &op.child(), &zones, false, &mut |_| {});
    let token = Secret::token(TOKEN.to_owned()).unwrap();
    keep_action(&runner, &op.child(), &zones, token, &mut |_| {});

    read_cloudflare_action(&runner, &op.child(), &zones, false, &mut |_| {});

    // Once for the first ask, once for the check of the token kept, once more for the second ask.
    assert!(op.curl_run(3).is_some());
}

#[test]
fn a_read_that_is_not_fresh_takes_the_answer_of_a_moment_ago_and_a_fresh_one_asks_again() {
    // (case, whether each read is fresh, how many times Cloudflare was asked)
    let table = [
        ("two reads that are not fresh", [false, false], 1),
        ("a fresh read after one that is not", [false, true], 2),
        (
            "a read that is not fresh after a fresh one",
            [true, false],
            1,
        ),
    ];
    for (case, reads, asked) in table {
        let op = FakeOp::new(&[(THERE, "", 0)]);
        let curl = op.curl(&[("zones-1", ZONE, 0)]);
        let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
        let zones = Zones::default();

        for fresh in reads {
            read_cloudflare_action(&runner, &op.child(), &zones, fresh, &mut |_| {});
        }

        assert!(op.curl_run(asked).is_some(), "{case}");
        assert!(op.curl_run(asked + 1).is_none(), "{case}");
    }
}
