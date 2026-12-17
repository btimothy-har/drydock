//! What 1Password holds for a server's secrets, through a stand-in `op` that writes down what it
//! was given.

mod common;

use common::{FakeOp, NO_WAIT};
use drydock::op::server::{Standing, account_name, next_account, token_title, vault_name};
use drydock::op::{OpMode, STDIN_TEMPLATE_FLAGS};
use drydock_core::process::Secret;
use drydock_core::types::{AppName, SecretName, ServerName};
use serde_json::json;

const NOT_A_VAULT: &str = "[ERROR] \"srv-orchard\" isn't a vault in this account.\n";
const NOT_AN_ITEM: &str = "[ERROR] \"srv-orchard token\" isn't an item in the \"drydock\" vault.\n";
const TALLY: &str = r#"[{"id":"a","title":"tally"}]"#;
// What vault drydock really holds: the operator item and other servers' tokens besides this one's.
const DRYDOCK_OTHERS: &str = r#"[{"title":"drydock operator"},{"title":"srv-other token"}]"#;
const TOKEN_ITEM: &str =
    r#"[{"title":"drydock operator"},{"title":"srv-other token"},{"title":"srv-orchard token"}]"#;
const TOKEN: &str = "ops_eyJ.abc-123";
const VAULT_GET: &str = "vault|get|srv-orchard|--format|json";
const LIST_VAULT: &str = "item|list|--vault|srv-orchard|--format|json";
const LIST_DRYDOCK: &str = "item|list|--vault|drydock|--format|json";

fn server(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

fn words(args: &str) -> Vec<String> {
    args.split('|').map(str::to_owned).collect()
}

fn names(list: &[&str]) -> Vec<SecretName> {
    list.iter()
        .map(|n| SecretName::try_from((*n).to_owned()).unwrap())
        .collect()
}

fn create_in(vault: &str) -> Vec<String> {
    let mut argv = words(&format!("item|create|--vault|{vault}"));
    argv.extend(STDIN_TEMPLATE_FLAGS.iter().map(|word| (*word).to_owned()));
    argv
}

#[test]
fn the_objects_of_a_server_are_named_after_it_and_the_next_account_after_the_held_one() {
    let orchard = server("orchard");
    assert_eq!(vault_name(&orchard).as_str(), "srv-orchard");
    assert_eq!(token_title(&orchard).as_str(), "srv-orchard token");
    assert_eq!(account_name(&orchard, 2), "srv-orchard-2");

    let rows = [
        ("none held", "orchard", None, Ok("srv-orchard-1")),
        (
            "one held",
            "orchard",
            Some("srv-orchard-3"),
            Ok("srv-orchard-4"),
        ),
        (
            "a sign is not a number drydock wrote",
            "orchard",
            Some("srv-orchard-+3"),
            Err(
                r#"the recorded service account "srv-orchard-+3" is not named srv-orchard-<number>"#,
            ),
        ),
        (
            "a leading zero is not a number drydock wrote",
            "orchard",
            Some("srv-orchard-03"),
            Err(
                r#"the recorded service account "srv-orchard-03" is not named srv-orchard-<number>"#,
            ),
        ),
        (
            "no number comes after the last",
            "orchard",
            Some("srv-orchard-4294967295"),
            Err(
                r#"the recorded service account "srv-orchard-4294967295" is not named srv-orchard-<number>"#,
            ),
        ),
        (
            "two digits come after nine",
            "my-server",
            Some("srv-my-server-9"),
            Ok("srv-my-server-10"),
        ),
        (
            "a name of another server",
            "orchard",
            Some("srv-other-1"),
            Err(r#"the recorded service account "srv-other-1" is not named srv-orchard-<number>"#),
        ),
        (
            "no number",
            "orchard",
            Some("srv-orchard-"),
            Err(r#"the recorded service account "srv-orchard-" is not named srv-orchard-<number>"#),
        ),
    ];
    for (case, name, held, want) in rows {
        let got = next_account(&server(name), held).map_err(|e| e.message);

        assert_eq!(
            got,
            want.map(str::to_owned).map_err(str::to_owned),
            "{case}"
        );
    }
}

const STALE: &str = "1Password already has a vault named srv-orchard and the files record no service account for it: a vault of an earlier server is never reused; delete or rename it in 1Password, then run this again";
const GONE: &str = "the vault srv-orchard is not in 1Password but its token item is: drydock cannot make the account read a new vault; delete the token item and the service account srv-orchard-1, then run this again";
const WRITES: &str =
    "DRYDOCK_OP_MODE=writes cannot tell what 1Password holds for orchard: run without it";

#[test]
fn what_one_password_holds_is_read_by_titles_and_a_vault_that_is_not_ours_stops_it() {
    let held = Some("srv-orchard-1");
    let standing = |vault, token_item, items: &[&str]| {
        Ok(Standing {
            vault,
            token_item,
            items: items.iter().map(|t| (*t).to_owned()).collect(),
            login_keys: Vec::new(),
        })
    };
    // case, mode, held account, op's answers, what is told, the calls made, in order
    let rows = [
        (
            "the first run: no vault yet",
            OpMode::Child,
            None,
            vec![("", NOT_A_VAULT, 1)],
            standing(false, false, &[]),
            vec![VAULT_GET],
        ),
        (
            "a vault of that name and no account on record",
            OpMode::Child,
            None,
            vec![("{}", "", 0)],
            Err(STALE.to_owned()),
            vec![VAULT_GET],
        ),
        (
            "the first run in the mode that trusts the files",
            OpMode::Writes,
            None,
            vec![("", NOT_A_VAULT, 1)],
            standing(false, false, &[]),
            vec![VAULT_GET],
        ),
        (
            "a later run: the vault and its token item",
            OpMode::Child,
            held,
            vec![(TALLY, "", 0), (TOKEN_ITEM, "", 0)],
            standing(true, true, &["tally"]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "the token was lost",
            OpMode::Child,
            held,
            vec![("[]", "", 0), (DRYDOCK_OTHERS, "", 0)],
            standing(true, false, &[]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "the run stopped before the vault was made",
            OpMode::Child,
            held,
            vec![("", NOT_A_VAULT, 1), (DRYDOCK_OTHERS, "", 0)],
            standing(false, false, &[]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "the vault was deleted by hand",
            OpMode::Child,
            held,
            vec![("", NOT_A_VAULT, 1), (TOKEN_ITEM, "", 0)],
            Err(GONE.to_owned()),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "a later run in the mode that trusts the files",
            OpMode::Writes,
            held,
            vec![("", "", 0)],
            Err(WRITES.to_owned()),
            vec![],
        ),
        (
            "a listing that fails for another reason",
            OpMode::Child,
            held,
            vec![("", "[ERROR] network down\n", 1)],
            Err("op item list failed: [ERROR] network down".to_owned()),
            vec![LIST_VAULT],
        ),
        (
            "the listing of vault drydock fails",
            OpMode::Child,
            held,
            vec![(TALLY, "", 0), ("", "[ERROR] network down\n", 1)],
            Err("op item list failed: [ERROR] network down".to_owned()),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
    ];
    for (case, mode, held, replies, want, calls) in rows {
        let op = FakeOp::new(&replies);
        let client = op.client(mode, NO_WAIT, &[]);

        let got = client
            .standing(&server("orchard"), held)
            .map_err(|e| e.message);

        assert_eq!(got, want, "{case}");
        assert_eq!(client.calls() as usize, calls.len(), "{case}");
        for (n, call) in calls.iter().enumerate() {
            assert_eq!(op.argv(n as u32 + 1).unwrap(), words(call), "{case}");
        }
    }
}

const NO_OPERATOR: &str = "1Password does not list the item \"drydock operator\" in vault drydock: drydock may be reading another 1Password account; nothing was deleted";
// What vault drydock holds for a server with two apps, besides another server's key.
const DRYDOCK_FULL: &str = r#"[{"title":"drydock operator"},{"title":"srv-orchard token"},{"title":"login key orchard plain"},{"title":"login key orchard tally"},{"title":"login key other tally"}]"#;
const DELETE_TOKEN: &str = "item|delete|srv-orchard token|--vault|drydock";
const DELETE_KEY: &str = "item|delete|login key orchard tally|--vault|drydock";
const DELETE_VAULT: &str = "vault|delete|srv-orchard";

fn apps(list: &[&str]) -> Vec<AppName> {
    list.iter()
        .map(|n| AppName::try_from((*n).to_owned()).unwrap())
        .collect()
}

#[test]
fn what_a_destroy_has_to_remove_is_read_by_titles_and_only_in_the_right_account() {
    let held = |vault, token_item, items: &[&str], keys: &[&str]| {
        Ok(Standing {
            vault,
            token_item,
            items: items.iter().map(|t| (*t).to_owned()).collect(),
            login_keys: apps(keys),
        })
    };
    let twice = r#"[{"title":"drydock operator"},{"title":"srv-orchard token"},{"title":"srv-orchard token"}]"#;
    let no_drydock = "[ERROR] \"drydock\" isn't a vault in this account.\n";
    // case, mode, op's answers, what is told, the calls made, in order
    let rows = [
        (
            "everything is there, another server's key is not ours",
            OpMode::Child,
            vec![(TALLY, "", 0), (DRYDOCK_FULL, "", 0)],
            held(true, true, &["tally"], &["plain", "tally"]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "a token item left by an earlier server, no vault, no keys",
            OpMode::Child,
            vec![("", NOT_A_VAULT, 1), (TOKEN_ITEM, "", 0)],
            held(false, true, &[], &[]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "a vault and nothing in drydock but the operator item",
            OpMode::Child,
            vec![(TALLY, "", 0), (r#"[{"title":"drydock operator"}]"#, "", 0)],
            held(true, false, &["tally"], &[]),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "another 1Password account: no operator item",
            OpMode::Child,
            vec![("[]", "", 0), ("[]", "", 0)],
            Err(NO_OPERATOR.to_owned()),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "another 1Password account: no vault drydock",
            OpMode::Child,
            vec![("", NOT_A_VAULT, 1), ("", no_drydock, 1)],
            Err(NO_OPERATOR.to_owned()),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "a token item twice",
            OpMode::Child,
            vec![(TALLY, "", 0), (twice, "", 0)],
            Err("vault drydock holds two items titled \"srv-orchard token\": delete one in 1Password, then run this again".to_owned()),
            vec![LIST_VAULT, LIST_DRYDOCK],
        ),
        (
            "the mode that cannot read",
            OpMode::Writes,
            vec![("", "", 0)],
            Err(WRITES.to_owned()),
            vec![],
        ),
    ];
    for (case, mode, replies, want, calls) in rows {
        let op = FakeOp::new(&replies);
        let client = op.client(mode, NO_WAIT, &[]);

        let got = client
            .holdings(&server("orchard"), &apps(&["plain", "tally"]))
            .map_err(|e| e.message);

        assert_eq!(got, want, "{case}");
        assert_eq!(client.calls() as usize, calls.len(), "{case}");
        for (n, call) in calls.iter().enumerate() {
            assert_eq!(op.argv(n as u32 + 1).unwrap(), words(call), "{case}");
        }
    }
}

#[test]
fn a_delete_is_done_when_the_object_is_gone_afterwards_and_fails_with_op_s_words_when_it_is_not() {
    let boom = "[ERROR] boom\n";
    type Delete = fn(&drydock::op::OpClient) -> drydock_core::error::Result<()>;
    let rows: [(&str, Delete, &str); 3] = [
        (
            "the token item",
            |c| c.delete_token(&server("orchard")),
            DELETE_TOKEN,
        ),
        (
            "a login key",
            |c| c.delete_login_key(&server("orchard"), &apps(&["tally"])[0]),
            DELETE_KEY,
        ),
        (
            "the vault",
            |c| c.delete_vault_of(&server("orchard")),
            DELETE_VAULT,
        ),
    ];
    // Each scenario has its own stand-in `op`; it answers, then reports what it was asked.
    let run = |delete: Delete, replies: &[(&str, &str, i32)]| {
        let op = FakeOp::new(replies);
        let client = op.child();
        let done = delete(&client).map_err(|e| e.message);
        (done, client.calls(), op.argv(1).unwrap())
    };
    let gone = [
        ("", boom, 1),
        ("", NOT_A_VAULT, 1),
        (r#"[{"title":"drydock operator"}]"#, "", 0),
    ];
    let there = [("", boom, 1), (TALLY, "", 0), (DRYDOCK_FULL, "", 0)];
    for (case, delete, call) in rows {
        let (done, calls, first) = run(delete, &[("", "", 0)]);
        assert_eq!((done, calls, first), (Ok(()), 1, words(call)), "{case}");

        // `op` fails, and the listings no longer hold the object: it went by another hand.
        let (done, calls, _) = run(delete, &gone);
        assert_eq!(
            (done, calls),
            (Ok(()), 3),
            "{case}: the delete, the two listings"
        );

        // `op` fails and the object is still listed.
        let (done, _, _) = run(delete, &there);
        assert!(done.unwrap_err().contains("boom"), "{case}");
    }
}

#[test]
fn the_token_goes_into_the_token_item_on_standard_input_and_in_no_argument() {
    let op = FakeOp::new(&[("", "", 0)]);
    let token = Secret::token(TOKEN.to_owned()).unwrap();

    op.child().store_token(&server("orchard"), &token).unwrap();

    assert_eq!(op.argv(1).unwrap(), create_in("drydock"));
    let sent: serde_json::Value = serde_json::from_str(&op.stdin(1)).unwrap();
    assert_eq!(
        sent,
        json!({"title": "srv-orchard token", "category": "SECURE_NOTE", "fields": [
            {"label": "token", "type": "CONCEALED", "value": TOKEN}]})
    );
}

#[test]
fn an_apps_item_is_made_in_the_servers_vault_with_one_empty_field_per_name() {
    let op = FakeOp::new(&[("", "", 0)]);
    let app = AppName::try_from("tally".to_owned()).unwrap();

    op.child()
        .make_app_item(
            &server("orchard"),
            &app,
            &names(&["API_KEY", "DATABASE_URL"]),
        )
        .unwrap();

    assert_eq!(op.argv(1).unwrap(), create_in("srv-orchard"));
    let sent: serde_json::Value = serde_json::from_str(&op.stdin(1)).unwrap();
    let field = |label| json!({"label": label, "type": "CONCEALED", "value": ""});
    let want = json!({"title": "tally", "category": "SECURE_NOTE",
        "fields": [field("API_KEY"), field("DATABASE_URL")]});
    assert_eq!(sent, want);
}

#[test]
fn the_token_item_is_read_from_vault_drydock_and_an_item_without_a_token_is_an_error() {
    let item =
        r#"{"title":"srv-orchard token","fields":[{"label":"token","value":"ops_eyJ.abc-123"}]}"#;
    let no_field = r#"{"title":"srv-orchard token","fields":[{"label":"notes"}]}"#;
    let rows = [
        ("the item", item, "", 0, Ok(Some(TOKEN))),
        ("no item", "", NOT_AN_ITEM, 1, Ok(None)),
        (
            "an item with no token field",
            no_field,
            "",
            0,
            Err("the item has no field \"token\""),
        ),
    ];
    for (case, out, err, status, want) in rows {
        let op = FakeOp::new(&[(out, err, status)]);

        let got = op.child().token(&server("orchard"));

        assert_eq!(
            op.argv(1).unwrap(),
            words("item|get|srv-orchard token|--vault|drydock|--format|json"),
            "{case}"
        );
        let shown = got
            .map(|secret| secret.map(|s| op.reveal(&s)))
            .map_err(|e| e.message);
        let want = want
            .map(|token| token.map(str::to_owned))
            .map_err(str::to_owned);
        assert_eq!(shown, want, "{case}");
    }
}
