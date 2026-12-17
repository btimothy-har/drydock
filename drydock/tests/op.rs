//! The 1Password module, through a stand-in `op` that writes down what it was given.

mod common;

use std::time::{Duration, Instant};

use common::{FakeOp, NO_WAIT, stepping, wait};
use drydock::op::{Field, OpClient, OpMode, STDIN_TEMPLATE_FLAGS};
use drydock_core::error::Result;
use drydock_core::process::Secret;
use serde_json::json;

const ITEM: &str = r#"{"id":"x","title":"drydock operator","fields":[{"label":"file key","value":"AGE-SECRET-KEY-1ABC"},{"label":"vultr api key","value":"vk123"},{"label":"state passphrase","value":""},{"label":"notes"}]}"#;
const OLD_ITEM: &str = r#"{"id":"x","title":"drydock operator","fields":[{"label":"file key","value":"AGE-SECRET-KEY-1ABC"},{"label":"admin key","value":"OLD-PRIVATE"},{"label":"admin public key","value":"ssh-ed25519 OLDPUB"}]}"#;
const SSH_ITEM: &str = r#"{"id":"s","title":"drydock admin key","fields":[{"id":"private_key","type":"SSHKEY","label":"private key","value":"PKCS8-PRIVATE","ssh_formats":{"openssh":{"value":"OPENSSH-PRIVATE"}}},{"id":"public_key","type":"STRING","label":"public key","value":"ssh-ed25519 NEWPUB"}]}"#;
const SSH_ITEM_PLAIN: &str = r#"{"id":"s","title":"drydock admin key","fields":[{"label":"private key","value":"PLAIN-PRIVATE"},{"label":"public key","value":"ssh-ed25519 NEWPUB"}]}"#;
const SSH_ITEM_NO_PUBLIC: &str = r#"{"id":"s","title":"drydock admin key","fields":[{"label":"private key","value":"PLAIN-PRIVATE"}]}"#;
const NO_SSH_ITEM: &str = "[ERROR] \"drydock admin key\" isn't an item in the \"drydock\" vault.\n";
const NOT_AN_ITEM: &str = "[ERROR] \"drydock operator\" isn't an item in the \"drydock\" vault.\n";
const NOT_A_VAULT: &str = "[ERROR] \"drydock\" isn't a vault in this account.\n";
const TIMEOUT: &str = "[ERROR] authorization timeout\n";
const LIST: &str = r#"[{"id":"a","title":"tally"},{"id":"b","title":"lantern"}]"#;
const KEY: (&str, &str) = ("DRYDOCK_OPERATOR_FILE_KEY", "AGE-SECRET-KEY-1ABC");
const ADMIN: (&str, &str) = ("DRYDOCK_OPERATOR_ADMIN_KEY", "");
const PUBLIC: (&str, &str) = (
    "DRYDOCK_OPERATOR_ADMIN_PUBLIC_KEY",
    "ssh-ed25519 AAAA drydock-admin",
);
const EMPTY: (&str, &str) = ("DRYDOCK_OPERATOR_FILE_KEY", "");
const TS: (&str, &str) = ("DRYDOCK_OPERATOR_TAILSCALE_CLIENT_SECRET", "ts-s3cret");

type Act = fn(&OpClient) -> Result<()>;

// The arguments of a call, written as one string with `|` between them.
fn words(args: &str) -> Vec<String> {
    args.split('|').map(str::to_owned).collect()
}

fn field<'a>(label: &'a str, value: Option<&'a Secret>) -> Field<'a> {
    Field { label, value }
}
fn titles() -> Vec<String> {
    vec!["tally".to_owned(), "lantern".to_owned()]
}

#[test]
fn the_operator_item_is_read_by_its_fixed_name_then_the_ssh_key_item_and_keeps_the_fields_that_have_a_value()
 {
    let op = FakeOp::new(&[(ITEM, "", 0), ("", NO_SSH_ITEM, 1)]);
    let client = op.child();

    let item = client.operator_item(|_| {}).unwrap().unwrap();

    assert_eq!(
        op.argv(1).unwrap(),
        words("item|get|drydock operator|--vault|drydock|--format|json")
    );
    assert_eq!(
        op.argv(2).unwrap(),
        words("item|get|drydock admin key|--vault|drydock|--format|json")
    );
    assert_eq!(op.stdin(1), "");
    assert_eq!(client.calls(), 2);
    assert_eq!(op.reveal(item.file_key().unwrap()), "AGE-SECRET-KEY-1ABC");
    assert_eq!(op.reveal(item.field("vultr api key").unwrap()), "vk123");
    assert!(item.field("state passphrase").is_err());
    assert!(item.field("notes").is_err());
}

#[test]
fn only_a_child_client_over_an_old_item_without_the_ssh_key_item_could_bring_its_key_over() {
    let op = FakeOp::new(&[
        (OLD_ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
        (ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
    ]);
    let child = op.child();
    let old = child.operator_item(|_| {}).unwrap().unwrap();
    let new_style = child.operator_item(|_| {}).unwrap().unwrap();
    let others: Vec<bool> = [OpMode::Run, OpMode::Writes]
        .into_iter()
        .map(|mode| {
            let client = op.client(mode, NO_WAIT, &[KEY, ("DRYDOCK_OPERATOR_ADMIN_KEY", "OLD")]);
            let item = client.operator_item(|_| {}).unwrap().unwrap();
            client.can_bring_over_admin_key(&item)
        })
        .collect();

    assert!(child.can_bring_over_admin_key(&old));
    assert!(!child.can_bring_over_admin_key(&new_style));
    assert_eq!(others, [false, false]);
}

#[test]
fn the_admin_key_pair_comes_from_the_ssh_key_item_in_its_openssh_form_over_an_old_operator_items_own()
 {
    let rows = [
        (
            "an ssh key item with the openssh form",
            OLD_ITEM,
            SSH_ITEM,
            "OPENSSH-PRIVATE",
        ),
        (
            "an ssh key item with only a plain value",
            OLD_ITEM,
            SSH_ITEM_PLAIN,
            "PLAIN-PRIVATE",
        ),
        (
            "an operator item with no admin fields",
            ITEM,
            SSH_ITEM,
            "OPENSSH-PRIVATE",
        ),
    ];
    for (case, operator, ssh, private) in rows {
        let op = FakeOp::new(&[(operator, "", 0), (ssh, "", 0)]);
        let client = op.child();

        let item = client.operator_item(|_| {}).unwrap().unwrap();

        assert_eq!(
            op.reveal(item.field("admin key").unwrap()),
            private,
            "{case}"
        );
        assert_eq!(
            op.reveal(item.field("admin public key").unwrap()),
            "ssh-ed25519 NEWPUB",
            "{case}"
        );
        assert!(!client.can_bring_over_admin_key(&item), "{case}");
    }
}

#[test]
fn an_old_operator_item_without_an_ssh_key_item_keeps_its_own_admin_key() {
    let op = FakeOp::new(&[(OLD_ITEM, "", 0), ("", NO_SSH_ITEM, 1)]);
    let client = op.child();

    let item = client.operator_item(|_| {}).unwrap().unwrap();

    assert_eq!(op.reveal(item.field("admin key").unwrap()), "OLD-PRIVATE");
}

#[test]
fn an_ssh_key_item_without_one_of_its_keys_is_refused_by_name() {
    let op = FakeOp::new(&[(ITEM, "", 0), (SSH_ITEM_NO_PUBLIC, "", 0)]);

    let error = op.child().operator_item(|_| {}).err().unwrap();

    assert_eq!(
        error.message,
        "the item \"drydock admin key\" has no private key and public key"
    );
}

#[test]
fn op_makes_the_ssh_key_item_and_the_program_reads_the_key_back_into_the_item() {
    let op = FakeOp::new(&[
        (OLD_ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
        ("", NO_SSH_ITEM, 1),
        ("", "", 0),
        (SSH_ITEM, "", 0),
    ]);
    let client = op.child();
    let item = client.operator_item(|_| {}).unwrap().unwrap();

    client.make_ssh_key_item(&item).unwrap();

    assert_eq!(
        op.argv(3).unwrap(),
        words("item|get|drydock admin key|--vault|drydock|--format|json"),
        "it looks first"
    );
    assert_eq!(
        op.argv(4).unwrap(),
        words(
            "item|create|--category|ssh|--title|drydock admin key|--vault|drydock|--ssh-generate-key|ed25519"
        )
    );
    assert_eq!(op.stdin(4), "");
    assert_eq!(
        op.reveal(item.field("admin key").unwrap()),
        "OPENSSH-PRIVATE"
    );
    assert!(!client.can_bring_over_admin_key(&item));
}

#[test]
fn an_ssh_key_item_that_op_made_but_cannot_be_read_back_is_said_so() {
    let op = FakeOp::new(&[
        (OLD_ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
        ("", NO_SSH_ITEM, 1),
        ("", "", 0),
        ("", NO_SSH_ITEM, 1),
    ]);
    let client = op.child();
    let item = client.operator_item(|_| {}).unwrap().unwrap();

    let error = client.make_ssh_key_item(&item).unwrap_err();

    assert_eq!(
        error.message,
        "op made the item \"drydock admin key\" but cannot read it back"
    );
}

#[test]
fn a_second_try_after_a_failed_read_back_reads_the_ssh_key_item_and_makes_no_other() {
    let op = FakeOp::new(&[
        (OLD_ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
        ("", NO_SSH_ITEM, 1),
        ("", "", 0),
        ("", NO_SSH_ITEM, 1),
        (SSH_ITEM, "", 0),
    ]);
    let client = op.child();
    let item = client.operator_item(|_| {}).unwrap().unwrap();
    client.make_ssh_key_item(&item).unwrap_err();

    client.make_ssh_key_item(&item).unwrap();

    assert_eq!(
        op.argv(6).unwrap(),
        words("item|get|drydock admin key|--vault|drydock|--format|json")
    );
    assert!(op.argv(7).is_none());
    assert_eq!(
        op.reveal(item.field("admin key").unwrap()),
        "OPENSSH-PRIVATE"
    );
}

#[test]
fn a_failed_ssh_key_item_creation_names_the_call_and_the_line_op_gave() {
    let op = FakeOp::new(&[
        (OLD_ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
        ("", NO_SSH_ITEM, 1),
        ("", "[ERROR] no ssh support\n", 1),
    ]);
    let client = op.child();
    let item = client.operator_item(|_| {}).unwrap().unwrap();

    let error = client.make_ssh_key_item(&item).unwrap_err();

    assert_eq!(
        error.message,
        "op item create failed: [ERROR] no ssh support"
    );
}

#[test]
fn an_operator_item_that_op_says_is_not_there_is_none() {
    for (case, stderr) in [("the item", NOT_AN_ITEM), ("the vault", NOT_A_VAULT)] {
        let op = FakeOp::new(&[("", stderr, 1)]);

        assert!(
            op.child().operator_item(|_| {}).unwrap().is_none(),
            "{case}"
        );
        assert!(op.child().item("tally").unwrap().is_none(), "{case}");
    }
}

#[test]
fn an_item_with_one_label_twice_is_refused_without_naming_a_value() {
    let twice = r#"{"fields":[{"label":"file key","value":"AGE-SECRET-KEY-1OLD"},{"label":"file key","value":"AGE-SECRET-KEY-1NEW"}]}"#;
    let op = FakeOp::new(&[(twice, "", 0)]);

    let error = op.child().operator_item(|_| {}).err().unwrap();

    assert_eq!(error.code, 1);
    assert_eq!(error.message, "the item has two fields named \"file key\"");
}

#[test]
fn any_other_failure_names_the_call_and_the_line_op_gave_and_is_not_asked_again() {
    let rows = [
        ("a line of stderr", "LEAK-123", "[ERROR] no account\n", 1),
        ("no stderr at all", "", "", 3),
    ];
    let messages = [
        "op item get failed: [ERROR] no account",
        "op item get failed with status 3",
    ];
    for ((case, stdout, stderr, status), message) in rows.into_iter().zip(messages) {
        let op = FakeOp::new(&[(stdout, stderr, status)]);
        let client = op.child();

        let error = client.operator_item(|_| {}).err().unwrap();

        assert_eq!((error.code, error.message.as_str()), (1, message), "{case}");
        assert_eq!(client.calls(), 1, "{case}");
    }
}

#[test]
fn a_vault_is_looked_up_with_op_in_every_mode_and_a_missing_one_is_told_from_a_failure() {
    let rows = [
        ("a vault op gets", OpMode::Child, "", 0, "true"),
        (
            "a vault op says is not there",
            OpMode::Child,
            NOT_A_VAULT,
            1,
            "false",
        ),
        (
            "the mode that trusts the files",
            OpMode::Writes,
            "",
            0,
            "true",
        ),
        (
            "another failure",
            OpMode::Child,
            "[ERROR] network down\n",
            1,
            "op vault get failed: [ERROR] network down",
        ),
    ];
    for (case, mode, stderr, status, want) in rows {
        let op = FakeOp::new(&[("{}", stderr, status)]);
        let client = op.client(mode, NO_WAIT, &[]);

        let found = client.vault_exists("drydock");

        let shown = match found {
            Ok(there) => there.to_string(),
            Err(error) => error.message,
        };
        assert_eq!(shown, want, "{case}");
        assert_eq!(
            op.argv(1).unwrap(),
            words("vault|get|drydock|--format|json"),
            "{case}"
        );
        assert_eq!(client.calls(), 1, "{case}");
    }
}

#[test]
fn another_item_of_the_vault_is_read_the_same_way_in_every_mode() {
    for mode in [OpMode::Child, OpMode::Run, OpMode::Writes] {
        let op = FakeOp::new(&[(ITEM, "", 0), ("", NOT_AN_ITEM, 1)]);
        let client = op.client(mode, NO_WAIT, &[]);

        let found = client.item("drydock cloudflare").unwrap();
        let missing = client.item("drydock cloudflare").unwrap();

        let args = words("item|get|drydock cloudflare|--vault|drydock|--format|json");
        assert_eq!(op.argv(1).unwrap(), args, "{mode:?}");
        assert!(found.is_some() && missing.is_none(), "{mode:?}");
    }
}

#[test]
fn launched_under_op_run_the_operator_item_comes_from_the_environment_with_no_call() {
    let rows = [
        ("run", OpMode::Run, &[KEY, ADMIN, TS][..], true),
        ("writes", OpMode::Writes, &[KEY, TS][..], true),
        ("no file key", OpMode::Run, &[][..], false),
        ("empty file key", OpMode::Run, &[EMPTY][..], false),
    ];
    for (case, mode, env, present) in rows {
        let op = FakeOp::new(&[("", "", 0)]);
        let client = op.client(mode, NO_WAIT, env);

        let item = client.operator_item(|_| {}).unwrap();

        let seen = item.map(|i| {
            (
                op.reveal(i.file_key().unwrap()),
                op.reveal(i.field("tailscale client secret").unwrap()),
                i.field("admin key").is_err(),
            )
        });
        let want = present.then(|| {
            (
                "AGE-SECRET-KEY-1ABC".to_owned(),
                "ts-s3cret".to_owned(),
                true,
            )
        });
        assert_eq!((seen, client.calls()), (want, 0), "{case}");
    }
}

const ITEM_MISSING: &str = "the item \"drydock admin key\" in vault drydock is missing: restore it in 1Password (servers made with its key accept only that key), or, when no server was made, make it as an SSH Key item with an ed25519 key; then run this again";

#[test]
fn the_admin_public_key_is_a_field_of_the_item_and_an_item_without_it_says_the_ssh_key_item_is_missing()
 {
    let op = FakeOp::new(&[("", "", 0)]);
    let read = |env: &[(&str, &str)]| {
        let client = op.client(OpMode::Run, NO_WAIT, env);
        client.operator_item(|_| {}).unwrap().unwrap()
    };

    let (with, without) = (read(&[KEY, PUBLIC]), read(&[KEY]));

    let key = with.field("admin public key").unwrap();
    assert_eq!(op.reveal(key), "ssh-ed25519 AAAA drydock-admin");
    let missing = [
        ("admin key", ITEM_MISSING),
        ("admin public key", ITEM_MISSING),
        ("vultr api key", "the item has no field \"vultr api key\""),
    ];
    for (label, said) in missing {
        assert_eq!(without.field(label).err().unwrap().message, said, "{label}");
    }
}

#[test]
fn listing_a_vault_asks_for_titles_unless_the_mode_trusts_the_files() {
    let rows = [
        (OpMode::Child, Some(titles()), 1),
        (OpMode::Run, Some(titles()), 1),
        (OpMode::Writes, None, 0),
    ];
    let args = words("item|list|--vault|orchard|--format|json");
    for (mode, want, calls) in rows {
        let op = FakeOp::new(&[(LIST, "", 0)]);
        let client = op.client(mode, NO_WAIT, &[]);

        assert_eq!(client.items("orchard").unwrap(), want, "{mode:?}");

        assert_eq!(client.calls(), calls, "{mode:?}");
        assert!(op.argv(1).is_none_or(|a| a == args));
    }
}

#[test]
fn a_listing_that_is_not_a_list_of_titles_is_an_error() {
    for answer in ["{\"title\":\"x\"}", "[{\"id\":\"a\"}]"] {
        let op = FakeOp::new(&[(answer, "", 0)]);

        let error = op.child().items("orchard").unwrap_err();

        assert_eq!(error.message, "op item list did not print a list of items");
    }
}

#[test]
fn the_setting_picks_one_of_three_modes_and_refuses_any_other_value() {
    let accepted = [
        (None, OpMode::Child),
        (Some("child"), OpMode::Child),
        (Some("run"), OpMode::Run),
        (Some("writes"), OpMode::Writes),
    ];
    for (setting, mode) in accepted {
        assert_eq!(OpMode::parse(setting).unwrap(), mode, "{setting:?}");
    }
    for setting in ["write", ""] {
        let error = OpMode::parse(Some(setting)).unwrap_err();

        assert_eq!(error.code, 2);
        let want = format!("DRYDOCK_OP_MODE must be child, run or writes, not \"{setting}\"");
        assert_eq!(error.message, want);
    }
}

#[test]
fn an_unanswered_prompt_is_asked_again_after_the_pause_and_the_wait_is_told_the_time_left() {
    let op = FakeOp::new(&[
        ("", TIMEOUT, 1),
        ("", TIMEOUT, 1),
        (ITEM, "", 0),
        ("", NO_SSH_ITEM, 1),
    ]);
    let client = op
        .client(OpMode::Child, wait(60_000, 50), &[])
        .with_clock(stepping(10_000));
    let mut left = Vec::new();
    let started = Instant::now();

    let item = client.operator_item(|time| left.push(time)).unwrap();

    assert!(item.is_some() && started.elapsed() >= Duration::from_millis(100));
    assert_eq!(client.calls(), 4);
    assert_eq!(client.approvals().expected(), 1);
    assert_eq!(left, [Duration::from_secs(50), Duration::from_secs(40)]);
}

#[test]
fn when_the_window_has_passed_the_error_says_no_one_approved_and_names_op_account() {
    let op = FakeOp::new(&[("", TIMEOUT, 1)]);
    let client = op.client(OpMode::Child, wait(0, 0), &[]);
    let mut told = false;

    let error = client.operator_item(|_| told = true).err().unwrap();

    let text = error.message;
    assert!(text.contains("1Password did not approve this Mac in 0 seconds"));
    assert!(text.contains("OP_ACCOUNT"));
    assert_eq!((error.code, client.calls(), told), (1, 1, false));
}

#[test]
fn a_window_that_runs_out_after_repeats_ends_the_waiting() {
    let op = FakeOp::new(&[("", TIMEOUT, 1)]);
    let client = op
        .client(OpMode::Child, wait(300, 0), &[])
        .with_clock(stepping(100));

    let error = client.operator_item(|_| {}).err().unwrap();

    assert!(error.message.contains("did not approve this Mac"));
    assert_eq!(client.calls(), 3);
}

#[test]
fn a_secret_written_to_an_item_goes_on_standard_input_and_in_no_argument() {
    let value = "s3cr3t \"value\" \\ with\nlines";
    let secret = Secret::text(value.to_owned()).unwrap();
    let op = FakeOp::new(&[("", "", 0)]);
    let fields = [field("note", None), field("token", Some(&secret))];

    op.child()
        .create_item("orchard", "srv-token", &fields)
        .unwrap();

    let mut want = words("item|create|--vault|orchard");
    want.extend(STDIN_TEMPLATE_FLAGS.iter().map(|word| (*word).to_owned()));
    assert_eq!(op.argv(1).unwrap(), want);
    let sent: serde_json::Value = serde_json::from_str(&op.stdin(1)).unwrap();
    assert_eq!(
        sent,
        json!({"title": "srv-token", "category": "SECURE_NOTE", "fields": [
            {"label": "note", "type": "CONCEALED", "value": ""},
            {"label": "token", "type": "CONCEALED", "value": value}]})
    );
}

#[test]
fn a_plain_text_field_is_read_as_text_and_still_as_a_value_while_an_untyped_one_is_only_a_value() {
    let item = r#"{"fields":[{"label":"domains","type":"STRING","value":"a.test b.test"},{"label":"token","type":"CONCEALED","value":"tok"},{"label":"untyped","value":"u"}]}"#;
    let op = FakeOp::new(&[(item, "", 0)]);

    let item = op.child().item("drydock cloudflare").unwrap().unwrap();

    assert_eq!(item.text("domains").unwrap(), "a.test b.test");
    assert_eq!(op.reveal(item.field("domains").unwrap()), "a.test b.test");
    assert_eq!(
        item.text("token").unwrap_err().message,
        "the item has no field \"token\""
    );
    assert!(item.text("untyped").is_err());
    assert_eq!(op.reveal(&item.into_field("token").unwrap()), "tok");
}

#[test]
fn plain_text_fields_are_written_after_the_secret_ones_in_the_template_on_standard_input() {
    let secret = Secret::text("tok".to_owned()).unwrap();
    let op = FakeOp::new(&[("", "", 0)]);

    op.child()
        .create_item_with_text(
            "drydock",
            "drydock cloudflare",
            &[field("token", Some(&secret))],
            &[("domains", "a.test b.test"), ("account", "acc1")],
        )
        .unwrap();

    let sent: serde_json::Value = serde_json::from_str(&op.stdin(1)).unwrap();
    assert_eq!(
        sent,
        json!({"title": "drydock cloudflare", "category": "SECURE_NOTE", "fields": [
            {"label": "token", "type": "CONCEALED", "value": "tok"},
            {"label": "domains", "type": "STRING", "value": "a.test b.test"},
            {"label": "account", "type": "STRING", "value": "acc1"}]})
    );
    assert_eq!(op.argv(1).unwrap(), words("item|create|--vault|drydock"));
}

#[test]
fn a_new_service_account_hands_back_its_token_and_says_so_when_there_is_none() {
    let op = FakeOp::new(&[("ops_eyJ.abc-123\n", "", 0), ("\n", "", 0)]);
    let client = op.child();
    let make = || client.create_service_account("srv-orchard-1", "orchard");

    let (token, none) = (make().unwrap(), make().unwrap_err());

    let args = "service-account|create|srv-orchard-1|--vault|orchard:read_items|--raw";
    assert_eq!(op.argv(1).unwrap(), words(args));
    assert_eq!(client.calls(), 2);
    assert_eq!(op.reveal(&token), "ops_eyJ.abc-123");
    assert_eq!(none.message, "op service-account create printed no token");
}

// Each write with its arguments and the name of the call in an error.
fn writes() -> [(Act, String, &'static str); 4] {
    [
        (
            |c| c.create_vault("orchard"),
            "vault|create|orchard".to_owned(),
            "vault create",
        ),
        (
            |c| c.delete_vault("orchard"),
            "vault|delete|orchard".to_owned(),
            "vault delete",
        ),
        (
            |c| c.delete_item("orchard", "t"),
            "item|delete|t|--vault|orchard".to_owned(),
            "item delete",
        ),
        (
            |c| {
                let token = Secret::text("v".to_owned()).unwrap();
                c.create_item("orchard", "t", &[field("k", Some(&token))])
            },
            format!(
                "item|create|--vault|orchard{}",
                STDIN_TEMPLATE_FLAGS
                    .iter()
                    .map(|word| format!("|{word}"))
                    .collect::<String>()
            ),
            "item create",
        ),
    ]
}

#[test]
fn vaults_and_items_are_made_and_removed_by_name() {
    for (act, args, _) in writes() {
        let op = FakeOp::new(&[("", "", 0)]);

        act(&op.child()).unwrap();

        assert_eq!(op.argv(1).unwrap(), words(&args), "{args}");
    }
}

#[test]
fn a_write_that_op_refuses_is_an_error_naming_the_call_and_the_line() {
    for (act, args, name) in writes() {
        let op = FakeOp::new(&[("", "[ERROR] boom\n", 1)]);

        let error = act(&op.child()).unwrap_err();

        assert_eq!(
            error.message,
            format!("op {name} failed: [ERROR] boom"),
            "{args}"
        );
    }
}

#[test]
fn a_write_waiting_for_the_prompt_is_made_again_like_a_read() {
    for (act, args, _) in writes() {
        let op = FakeOp::new(&[("", TIMEOUT, 1), ("", "", 0)]);
        let client = op.child();

        act(&client).unwrap();

        assert_eq!(client.calls(), 2, "{args}");
        assert_eq!(op.stdin(2), op.stdin(1), "{args}");
    }
}

#[test]
fn a_call_after_more_than_ten_idle_minutes_is_a_new_approval_and_one_before_that_is_not() {
    let minutes = 60_000;
    for (gap, approvals) in [(9 * minutes, 1), (10 * minutes, 1), (11 * minutes, 3)] {
        let op = FakeOp::new(&[(ITEM, "", 0)]);
        let client = op.child().with_clock(stepping(gap));

        for _ in 0..3 {
            client.item("tally").unwrap();
        }

        assert_eq!(
            (client.approvals().expected(), client.approvals().calls()),
            (approvals, 3),
            "{gap} ms apart"
        );
    }
}

#[test]
fn clients_sharing_the_tally_add_to_one_line_that_says_it_is_expected() {
    let op = FakeOp::new(&[(ITEM, "", 0)]);
    let first = op.child();
    assert_eq!(first.approvals().line(), None);

    first.item("tally").unwrap();
    let alone = first.approvals().line();
    let second = op.child().with_approvals(first.approvals());
    second.item("tally").unwrap();

    assert_eq!(
        (alone.as_deref(), first.approvals().line().as_deref()),
        (
            Some("1Password approvals expected: 1 (1 op call)"),
            Some("1Password approvals expected: 1 (2 op calls)")
        )
    );
}
