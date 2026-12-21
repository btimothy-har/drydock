//! The login key of an app, deleted from 1Password by id, through a stand-in `op` that writes
//! down what it was given.

mod common;

use common::FakeOp;
use drydock_core::types::{AppName, ServerName};

const LIST_DRYDOCK: &str = "item|list|--vault|drydock|--format|json";
const DELETE_KEY_BY_ID: &str = "item|delete|key-id|--vault|drydock";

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
            "an untagged twin does not make a tagged item ambiguous",
            listing(&[key("owner-id", "[]"), key("key-id", r#"["drydock"]"#)]),
            Ok(()),
            vec![DELETE_KEY_BY_ID],
        ),
    ];
    for (case, listed, want, deletes) in rows {
        let op = FakeOp::new(&[(&listed, "", 0), ("", "", 0)]);
        let client = op.child();

        let got = client
            .delete_login_key(&server("orchard"), &apps(&["tally"])[0])
            .map_err(|e| e.message);

        assert_eq!(got, want, "{case}");
        assert_eq!(client.calls() as usize, 1 + deletes.len(), "{case}");
        assert_eq!(op.argv(1).unwrap(), words(LIST_DRYDOCK), "{case}");
        for (n, call) in deletes.iter().enumerate() {
            assert_eq!(op.argv(n as u32 + 2).unwrap(), words(call), "{case}");
        }
    }
}
