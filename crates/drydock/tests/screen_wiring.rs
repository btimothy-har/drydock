//! What the unlock worker and the plan and run workers add to the pieces they call: the operator
//! item kept for the plans after it, the agent file offered for the vault in use, and one message
//! of their own kind when the engine cannot be made.

mod common;
mod screen_rig;
mod support;

use common::{FakeOp, NO_WAIT};
use drydock::screen::{Cloudflare, HeldItem, Msg, plan_server, run_server, unlock_action};
use drydock_core::error::Error;
use drydock_core::types::Zone;
use screen_rig::{CountingStore, memory_store, op_calls, operator_op, operator_op_then};
use support::Scratch;

const NOT_AN_ITEM: &str = "[ERROR] \"operator\" isn't an item in the \"drydock\" vault.\n";

// What a message is, by its kind alone.
fn kind(msg: &Msg) -> &'static str {
    match msg {
        Msg::Unlocked(Ok(Some(_))) => "unlocked",
        Msg::Unlocked(Ok(None)) => "first start",
        Msg::Unlocked(Err(_)) => "unlock failed",
        Msg::AgentFile(Ok(Some(_))) => "agent file offered",
        Msg::ServerPlanned(Err(_)) => "plan refused",
        Msg::Ran(Err(_)) => "run refused",
        _ => "other",
    }
}

fn kinds(sent: &[Msg]) -> Vec<&'static str> {
    sent.iter().map(kind).collect()
}

#[test]
fn an_unlock_keeps_the_item_it_read_so_a_plan_after_it_reads_none() {
    let fake = operator_op(&[("vultr api key", "vk1")]);
    let store = memory_store(&[]);
    let held = HeldItem::default();
    unlock_action(&fake.child(), &store, &held, None, &mut |_| {});
    let mut sent = Vec::new();
    let mut key = None;

    plan_server(
        &held,
        &fake.child(),
        &mut |msg| sent.push(msg),
        |item, _| {
            key = Some(item.field("vultr api key").is_ok());
            Ok(())
        },
    );

    assert!(sent.is_empty());
    assert_eq!(key, Some(true));
    // The operator item, the SSH Key item and the Cloudflare item are read by the unlock.
    assert_eq!(op_calls(&fake), 3);
}

#[test]
#[rustfmt::skip]
fn an_unlock_reads_the_cloudflare_item_into_home_and_an_item_that_cannot_be_used_does_not_stop_it() {
    let whole = r#"{"title":"cloudflare","fields":[{"label":"cloudflare api token","type":"CONCEALED","value":"cf_TOKEN-0123.abc"},{"label":"domains","type":"STRING","value":"other.test example.test"},{"label":"account","type":"STRING","value":"acc123"}]}"#;
    let no_domains = r#"{"title":"cloudflare","fields":[]}"#;
    let none = "[ERROR] \"cloudflare\" isn't an item in the \"ops\" vault.\n";
    let unusable = r#"the item "cloudflare" has no field "domains": edit it in the 1Password app, or delete it there and set Cloudflare up again with c on Home"#;
    let zones = ["example.test", "other.test"].map(|name| Zone::try_from(name.to_owned()).unwrap());
    let table = [
        ("an item", (whole, "", 0), Cloudflare::Domains(zones.to_vec())),
        ("no item", ("", none, 1), Cloudflare::NotSet),
        ("an item with no domains", (no_domains, "", 0), Cloudflare::Unreadable(unusable.to_owned())),
    ];
    for (case, reply, want) in table {
        let fake = operator_op_then(0, &[], &[reply]);
        let mut sent = Vec::new();

        unlock_action(&fake.child(), &memory_store(&[]), &HeldItem::default(), None, &mut |msg| sent.push(msg));

        let Some(Msg::Unlocked(Ok(Some(home)))) = sent.into_iter().next() else {
            panic!("{case}: no Home");
        };
        assert_eq!(home.cloudflare, want, "{case}");
    }
}

#[test]
fn the_agent_file_is_offered_after_an_unlock_for_the_vault_in_use_and_only_where_there_is_a_home() {
    let fake = operator_op(&[]);
    let op = fake.client(NO_WAIT, &[("DRYDOCK_VAULT", "ops")]);
    let store = memory_store(&[]);
    let home = Scratch::new();

    let offered = {
        let mut sent = Vec::new();
        unlock_action(
            &op,
            &store,
            &HeldItem::default(),
            Some(&home.0),
            &mut |msg| sent.push(msg),
        );
        sent
    };
    let none = {
        let mut sent = Vec::new();
        unlock_action(&op, &store, &HeldItem::default(), None, &mut |msg| {
            sent.push(msg)
        });
        sent
    };

    assert_eq!(kinds(&offered), ["unlocked", "agent file offered"]);
    let Some(Msg::AgentFile(Ok(Some(change)))) = offered.last() else {
        unreachable!()
    };
    assert_eq!(change.vault, "ops");
    assert_eq!(kinds(&none), ["unlocked"]);
}

#[test]
fn a_refused_or_failed_unlock_offers_no_agent_file() {
    let home = Scratch::new();
    // (case, whether the operator item is there, loads of the store that work, what is sent)
    let cases = [
        ("no operator item", false, 100, "first start"),
        ("a store that cannot be read", true, 0, "unlock failed"),
    ];

    for (case, has_item, loads, expected) in cases {
        let fake = if has_item {
            operator_op(&[])
        } else {
            FakeOp::new(&[("", NOT_AN_ITEM, 1)])
        };
        let held = memory_store(&[]);
        let store = CountingStore::over(&held).failing_loads_after(loads);
        let mut sent = Vec::new();

        unlock_action(
            &fake.child(),
            &store,
            &HeldItem::default(),
            Some(&home.0),
            &mut |msg| sent.push(msg),
        );

        assert_eq!(kinds(&sent), [expected], "{case}");
    }
}

#[test]
fn a_server_worker_that_cannot_make_the_engine_answers_once_with_the_message_of_its_kind() {
    type Worker = fn(&HeldItem, &drydock::op::OpClient, &mut dyn FnMut(Msg));
    let plan: Worker =
        |held, op, send| plan_server(held, op, send, |_, _| Err(Error::failure("no work folder")));
    let run: Worker =
        |held, op, send| run_server(held, op, send, |_, _| Err(Error::failure("no work folder")));
    // (case, worker, whether the operator item is there, what is sent)
    let cases = [
        ("plan, no item", plan, false, "plan refused"),
        ("run, no item", run, false, "run refused"),
        ("plan, no engine", plan, true, "plan refused"),
        ("run, no engine", run, true, "run refused"),
    ];

    for (case, worker, has_item, expected) in cases {
        let fake = if has_item {
            operator_op(&[])
        } else {
            FakeOp::new(&[("", NOT_AN_ITEM, 1)])
        };
        let mut sent = Vec::new();

        worker(&HeldItem::default(), &fake.child(), &mut |msg| {
            sent.push(msg)
        });

        assert_eq!(kinds(&sent), [expected], "{case}");
    }
}
