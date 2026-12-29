//! The login key of an app, deleted from 1Password by id, through a stand-in `op` that writes
//! down what it was given.

mod common;

use common::FakeOp;
use drydock_core::types::{AppName, ServerName};

const LIST_DRYDOCK: &str = "item|list|--vault|drydock|--format|json";
const DELETE_KEY_BY_ID: &str = "item|delete|key-id|--vault|drydock";
const DELETE_NEW_KEY_BY_ID: &str = "item|delete|new-id|--vault|drydock";

fn server(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

fn words(args: &str) -> Vec<String> {
    args.split('|').map(str::to_owned).collect()
}

fn apps(list: &[&str]) -> Vec<AppName> {
    list.iter()
        .map(|n| AppName::try_from((*n).to_owned()).unwrap())
        .collect()
}

#[test]
fn a_login_key_is_deleted_by_the_id_of_the_item_drydock_tagged_and_by_nothing_else() {
    let key = |id, tags: &str| {
        format!(r#"{{"id":"{id}","title":"login key orchard tally","tags":{tags}}}"#)
    };
    let ssh_key = |id: &str| {
        format!(
            r#"{{"id":"{id}","title":"login key orchard tally","category":"SSH_KEY","tags":["drydock"]}}"#
        )
    };
    let listing = |items: &[String]| format!("[{}]", items.join(","));
    let other = r#"{"id":"o","title":"login key other tally","tags":["drydock"]}"#;
    let two = "vault drydock holds two items titled \"login key orchard tally\": delete one in 1Password, then run this again";
    // case, what the vault lists, what is told, the calls made after the listing
    let rows = [
        (
            "a tagged item is deleted by its id, not its title",
            listing(&[key("key-id", r#"["drydock"]"#), other.to_owned()]),
            Ok(()),
            vec![DELETE_KEY_BY_ID],
        ),
        (
            "an item of that title the owner made stays: it is untagged",
            listing(&[key("owner-id", "null"), other.to_owned()]),
            Ok(()),
            vec![],
        ),
        (
            "an item of another tag stays",
            listing(&[key("owner-id", r#"["mine"]"#)]),
            Ok(()),
            vec![],
        ),
        (
            "none listed is as good as gone",
            "[]".to_owned(),
            Ok(()),
            vec![],
        ),
        (
            "two tagged items of that title are refused and none is deleted",
            listing(&[
                key("key-id", r#"["drydock"]"#),
                key("again", r#"["drydock"]"#),
            ]),
            Err(two.to_owned()),
            vec![],
        ),
        (
            "an SSH Key item and the old note beside it both go, the note first",
            listing(&[ssh_key("new-id"), key("key-id", r#"["drydock"]"#)]),
            Ok(()),
            vec![DELETE_KEY_BY_ID, DELETE_NEW_KEY_BY_ID],
        ),
        (
            "two SSH Key items of that title are refused and none is deleted",
            listing(&[ssh_key("new-id"), ssh_key("again")]),
            Err(two.to_owned()),
            vec![],
        ),
        (
            "an untagged twin does not make a tagged item ambiguous",
            listing(&[key("owner-id", "[]"), key("key-id", r#"["drydock"]"#)]),
            Ok(()),
            vec![DELETE_KEY_BY_ID],
        ),
    ];
    for (case, listed, want, deletes) in rows {
        let op = FakeOp::new(&[(&listed, "", 0), ("", "", 0), ("", "", 0)]);
        let client = op.child();

        let got = client
            .delete_login_key(&server("orchard"), &apps(&["tally"])[0])
            .map_err(|e| e.message);

        assert_eq!(got, want, "{case}");
        assert_eq!(op.calls() as usize, 1 + deletes.len(), "{case}");
        assert_eq!(op.argv(1).unwrap(), words(LIST_DRYDOCK), "{case}");
        for (n, call) in deletes.iter().enumerate() {
            assert_eq!(op.argv(n as u32 + 2).unwrap(), words(call), "{case}");
        }
    }
}

#[test]
fn the_login_keys_of_a_server_are_the_apps_of_the_items_drydock_tagged_for_it_in_one_listing() {
    let listed = r#"[
        {"id":"a","title":"login key orchard tally","tags":["drydock"]},
        {"id":"b","title":"login key orchard lantern","tags":["drydock"]},
        {"id":"c","title":"login key orchard ledger","tags":["mine"]},
        {"id":"d","title":"login key orchard","tags":["drydock"]},
        {"id":"e","title":"login key orchard tally extra","tags":["drydock"]},
        {"id":"f","title":"login key orchard Tally","tags":["drydock"]},
        {"id":"g","title":"login key orchard2 tally","tags":["drydock"]},
        {"id":"h","title":"login key other tally","tags":["drydock"]},
        {"id":"i","title":"login key orchard wiki","tags":null}
    ]"#;
    let op = FakeOp::new(&[(listed, "", 0)]);
    let client = op.child();

    let keys = client.login_keys_of(&server("orchard")).unwrap();

    assert_eq!(
        keys.into_iter().collect::<Vec<_>>(),
        apps(&["lantern", "tally"])
    );
    assert_eq!(op.calls(), 1);
    assert_eq!(op.argv(1).unwrap(), words(LIST_DRYDOCK));
}

#[test]
fn a_vault_that_is_not_there_holds_no_login_key() {
    let not_there = "[ERROR] \"drydock\" isn't a vault in this account.\n";
    let op = FakeOp::new(&[("", not_there, 1)]);

    let keys = op.child().login_keys_of(&server("orchard")).unwrap();

    assert!(keys.is_empty());
}

#[test]
fn a_listing_that_fails_is_an_error_with_the_words_of_op() {
    let op = FakeOp::new(&[("", "[ERROR] the network is down\n", 1)]);

    let refused = op.child().login_keys_of(&server("orchard")).unwrap_err();

    assert!(
        refused.message.contains("the network is down"),
        "{}",
        refused.message
    );
}
