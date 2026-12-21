//! Tailscale's device API as `curl` is asked it: which machines a name finds, and the removal of
//! one, over a stand-in `curl` that records each run's arguments and standard input.

mod common;

use common::{FakeOp, runner_of};
use drydock::tailscale::{Client, Device};
use drydock_core::process::{Runner, Secret};

const FLAGS: [&str; 5] = ["--silent", "--show-error", "--fail", "--max-time", "20"];
const TAG: &str = "tag:drydock-server";
const TOKEN: &str = "https://api.tailscale.com/api/v2/oauth/token";
const DEVICES: &str = "https://api.tailscale.com/api/v2/tailnet/-/devices";
const TOKEN_ANSWER: &str =
    r#"{"access_token":"tskey-api-tok123","token_type":"Bearer","expires_in":3600}"#;
const REMOVE: &str = "https://api.tailscale.com/api/v2/device/nAAA";
const TOKEN_REFUSED: &str = "Tailscale refused the client id and secret or did not answer: check them in the Tailscale console and that this Mac is online";
const LIST_REFUSED: &str = "Tailscale refused the device list or did not answer: add the scope \"devices:core\" to the client in the Tailscale console, and check that this Mac is online";
const NOT_A_LIST: &str = "Tailscale's answer was not a list of devices";
const NO_ID: &str = "Tailscale's list names a device without an id";
const REMOVE_REFUSED: &str = "Tailscale refused to remove the machine or did not answer: the client needs the scope \"devices:core\" with write access, and this Mac must be online";
const ORCHARD: &str = r#"{"devices":[{"id":"111","nodeId":"nAAA","name":"orchard.example-tailnet.ts.net","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;

fn secret(text: &str) -> Secret {
    Secret::text(text.to_owned()).unwrap()
}

// A stand-in curl answering the token, the list and the removal as given: (call, body, status).
fn world(answers: &[(&str, &str, i32)]) -> (FakeOp, Runner) {
    let op = FakeOp::new(&[]);
    let curl = op.curl(answers);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    (op, runner)
}

// The arguments of a run: `--disable` first, so curl reads no ~/.curlrc of the person.
fn args(rest: &[&str], url: &str) -> Vec<String> {
    ["--disable"]
        .iter()
        .chain(&FLAGS)
        .chain(rest)
        .chain(&[url])
        .map(|a| (*a).to_owned())
        .collect()
}

#[test]
fn a_name_finds_its_tagged_machine_with_a_token_made_from_the_client() {
    let (op, runner) = world(&[("token", TOKEN_ANSWER, 0), ("devices", ORCHARD, 0)]);
    let (id, key) = (secret("cid"), secret("csecret"));

    let found = Client::new(&runner, &id, &key)
        .find("orchard", TAG)
        .unwrap();

    assert_eq!(
        found,
        [Device {
            id: "nAAA".to_owned(),
            name: "orchard.example-tailnet.ts.net".to_owned()
        }]
    );
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--data", "@-"], TOKEN),
            "client_id=cid&client_secret=csecret&grant_type=client_credentials\n".to_owned()
        )
    );
    assert_eq!(
        op.curl_run(2).unwrap(),
        (
            args(&["--header", "@-"], DEVICES),
            "Authorization: Bearer tskey-api-tok123\n".to_owned()
        )
    );
    assert!(op.curl_run(3).is_none());
}

// A device of the list: `name` is the full name, `tags` the JSON array or none.
fn device(extra: &str) -> String {
    format!(
        r#"{{"name":"orchard.example-tailnet.ts.net","hostname":"orchard","tags":["tag:drydock-server"]{extra}}}"#
    )
}

fn devices(listed: &[String]) -> String {
    format!(r#"{{"devices":[{}]}}"#, listed.join(","))
}

#[test]
fn only_a_tagged_machine_that_is_not_shared_in_and_is_named_exactly_is_found() {
    let tagged = |name: &str, host: &str, id: &str| {
        format!(
            r#"{{"nodeId":"{id}","name":"{name}","hostname":"{host}","tags":["tag:drydock-server"]}}"#
        )
    };
    let rows: [(&str, &str, Vec<String>, &[&str]); 7] = [
        (
            "a machine with a node id and an old id has its node id",
            "orchard",
            vec![device(r#","nodeId":"nAAA","id":"111""#)],
            &["nAAA"],
        ),
        (
            "a machine with an old id only has that id",
            "orchard",
            vec![device(r#","id":"111""#)],
            &["111"],
        ),
        (
            "a machine whose name was changed in the console is found by its host name",
            "orchard",
            vec![tagged("newname.example-tailnet.ts.net", "orchard", "nAAA")],
            &["nAAA"],
        ),
        (
            "a machine whose full name Tailscale numbered is not found by that full name",
            "newname",
            vec![tagged("newname.example-tailnet.ts.net", "orchard", "nAAA")],
            &[],
        ),
        (
            "a longer name, another case, another tag, no tag and a shared-in machine are not found",
            "orchard",
            vec![
                tagged("orchard-1.example-tailnet.ts.net", "orchard-1", "nAAA"),
                tagged("Orchard.example-tailnet.ts.net", "Orchard", "nBBB"),
                r#"{"nodeId":"nCCC","name":"orchard.example-tailnet.ts.net","hostname":"orchard","tags":["tag:drydock-app"]}"#.to_owned(),
                r#"{"nodeId":"nDDD","name":"orchard.example-tailnet.ts.net","hostname":"orchard"}"#.to_owned(),
                r#"{"nodeId":"nEEE","name":"orchard.other-tailnet.ts.net","hostname":"orchard","tags":["tag:drydock-server"],"isExternal":true}"#.to_owned(),
            ],
            &[],
        ),
        (
            "two machines of the name are both found, in the list's order",
            "orchard",
            vec![
                tagged("orchard.example-tailnet.ts.net", "orchard", "nAAA"),
                tagged("orchard.example-tailnet.ts.net", "orchard", "nBBB"),
            ],
            &["nAAA", "nBBB"],
        ),
        ("an empty list finds nothing", "orchard", vec![], &[]),
    ];
    for (case, asked, listed, ids) in rows {
        let (_op, runner) = world(&[
            ("token", TOKEN_ANSWER, 0),
            ("devices", &devices(&listed), 0),
        ]);
        let (id, key) = (secret("cid"), secret("csecret"));

        let found = Client::new(&runner, &id, &key).find(asked, TAG).unwrap();

        let found: Vec<&str> = found.iter().map(|device| device.id.as_str()).collect();
        assert_eq!(found, ids, "{case}");
    }
}

#[test]
fn a_refused_or_unreadable_answer_says_what_to_check_and_nothing_of_it() {
    let unnamed = devices(&[device("")]);
    let rows = [
        (
            "an http error on the token",
            (r#"{"error":"leak"}"#, 22),
            (ORCHARD, 0),
            TOKEN_REFUSED,
            1,
        ),
        (
            "a token answer without a token",
            (r#"{"other":"leak"}"#, 0),
            (ORCHARD, 0),
            TOKEN_REFUSED,
            1,
        ),
        (
            "an http error on the list",
            (TOKEN_ANSWER, 0),
            (r#"{"message":"leak"}"#, 22),
            LIST_REFUSED,
            2,
        ),
        (
            "a list answer that is not JSON",
            (TOKEN_ANSWER, 0),
            ("leak", 0),
            NOT_A_LIST,
            2,
        ),
        (
            "a list answer without a list",
            (TOKEN_ANSWER, 0),
            (r#"{"devices":"leak"}"#, 0),
            NOT_A_LIST,
            2,
        ),
        (
            "a matching machine with no id",
            (TOKEN_ANSWER, 0),
            (unnamed.as_str(), 0),
            NO_ID,
            2,
        ),
    ];
    for (case, (token, token_status), (list, list_status), said, runs) in rows {
        let (op, runner) = world(&[
            ("token", token, token_status),
            ("devices", list, list_status),
        ]);
        let (id, key) = (secret("cid"), secret("csecret"));

        let error = Client::new(&runner, &id, &key)
            .find("orchard", TAG)
            .unwrap_err();

        assert_eq!((error.code, error.message.as_str()), (1, said), "{case}");
        assert!(
            op.curl_run(runs).is_some() && op.curl_run(runs + 1).is_none(),
            "{case}: the token is asked for first and the list only with it"
        );
    }
}

#[test]
fn without_curl_a_call_says_it_cannot_run_curl() {
    let runner = runner_of(&[("DRYDOCK_CURL", std::path::Path::new("/nonexistent/curl"))]);
    let (id, key) = (secret("cid"), secret("csecret"));
    let client = Client::new(&runner, &id, &key);

    let said = [
        client.find("orchard", TAG).unwrap_err().message,
        client.delete("nAAA").unwrap_err().message,
    ];

    assert_eq!(said, ["cannot run curl"; 2]);
}

#[test]
fn a_client_secret_curl_cannot_be_sent_is_refused_before_any_run() {
    let (op, runner) = world(&[("token", TOKEN_ANSWER, 0), ("devices", ORCHARD, 0)]);
    let (id, key) = (secret("cid"), secret("a secret with spaces"));

    let error = Client::new(&runner, &id, &key)
        .find("orchard", TAG)
        .unwrap_err();

    assert_eq!(
        error.message,
        "the client id or secret has a character the check cannot send"
    );
    assert!(op.curl_run(1).is_none());
}

#[test]
fn a_machine_is_removed_by_its_id_with_the_token_on_standard_input_and_no_credential_in_an_argument()
 {
    let (op, runner) = world(&[("token", TOKEN_ANSWER, 0), ("remove", "", 0)]);
    let (id, key) = (secret("cid"), secret("csecret"));

    Client::new(&runner, &id, &key).delete("nAAA").unwrap();

    assert_eq!(
        op.curl_run(2).unwrap(),
        (
            args(&["--request", "DELETE", "--header", "@-"], REMOVE),
            "Authorization: Bearer tskey-api-tok123\n".to_owned()
        )
    );
    let said: String = (1..=2)
        .map(|n| op.curl_run(n).unwrap().0.join(" "))
        .collect();
    for credential in ["cid", "csecret", "tskey-api-tok123"] {
        assert!(!said.contains(credential), "{credential}");
    }
}

#[test]
fn a_removal_curl_refuses_says_what_to_check_and_nothing_of_the_answer() {
    let (_op, runner) = world(&[
        ("token", TOKEN_ANSWER, 0),
        ("remove", r#"{"message":"leak"}"#, 22),
    ]);
    let (id, key) = (secret("cid"), secret("csecret"));

    let error = Client::new(&runner, &id, &key).delete("nAAA").unwrap_err();

    assert_eq!((error.code, error.message.as_str()), (1, REMOVE_REFUSED));
}

#[test]
fn an_id_that_could_change_the_path_is_refused_before_any_run() {
    for bad in ["a/b", "a b", "a?x", "..", ""] {
        let (op, runner) = world(&[("token", TOKEN_ANSWER, 0), ("remove", "", 0)]);
        let (id, key) = (secret("cid"), secret("csecret"));

        let error = Client::new(&runner, &id, &key).delete(bad).unwrap_err();

        assert_eq!(
            error.message, "a device id may hold only letters, digits, - and _",
            "{bad:?}"
        );
        assert!(op.curl_run(1).is_none(), "{bad:?}");
    }
}

#[test]
fn a_machine_is_found_by_the_tag_asked_for_and_not_by_the_default_one() {
    let listed = devices(&[
        device(r#","nodeId":"nAAA""#),
        r#"{"nodeId":"nBBB","name":"orchard.example-tailnet.ts.net","hostname":"orchard","tags":["tag:servers"]}"#.to_owned(),
    ]);
    let (_op, runner) = world(&[("token", TOKEN_ANSWER, 0), ("devices", &listed, 0)]);
    let (id, key) = (secret("cid"), secret("csecret"));

    let found = Client::new(&runner, &id, &key)
        .find("orchard", "tag:servers")
        .unwrap();

    let found: Vec<&str> = found.iter().map(|device| device.id.as_str()).collect();
    assert_eq!(found, ["nBBB"]);
}
