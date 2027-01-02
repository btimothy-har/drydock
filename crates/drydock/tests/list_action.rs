//! The read of a pick list as the screen's worker makes it: with the Vultr key of the operator
//! item, through a stand-in `curl`.

mod common;
mod screen_rig;
mod support;

use common::runner_of;
use drydock::screen::{Wanted, list_action, list_first_action};
use drydock_core::process::Secret;
use screen_rig::{operator_item_of, operator_op};

#[test]
fn the_list_is_read_with_the_vultr_key_of_the_operator_item() {
    let op = operator_op(&[("vultr api key", "vk1")]);
    let curl = op.curl(&[(
        "regions",
        r#"{"regions":[{"id":"sgp","city":"Singapore","country":"SG"}]}"#,
        0,
    )]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);

    let listed = list_action(
        &runner,
        &operator_item_of(&op),
        &Wanted::Regions { network: None },
    );

    assert_eq!(listed.unwrap()[0].id, "sgp");
    assert_eq!(op.curl_run(1).unwrap().1, "Authorization: Bearer vk1\n");
}

#[test]
fn the_sizes_are_those_sold_in_the_wanted_region() {
    let op = operator_op(&[("vultr api key", "vk1")]);
    let curl = op.curl(&[(
        "plans",
        r#"{"plans":[{"id":"vc2-1c-2gb","type":"vc2","vcpu_count":1,"ram":2048,"monthly_cost":10,"locations":["ewr"]}]}"#,
        0,
    )]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);

    let listed = list_action(
        &runner,
        &operator_item_of(&op),
        &Wanted::Sizes {
            region: "ewr".to_owned(),
        },
    );

    assert_eq!(listed.unwrap()[0].id, "vc2-1c-2gb");
}

#[test]
fn an_operator_item_without_the_vultr_key_fails_the_read_and_asks_vultr_nothing() {
    let op = operator_op(&[]);
    let curl = op.curl(&[]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);

    let listed = list_action(
        &runner,
        &operator_item_of(&op),
        &Wanted::Sizes {
            region: "sgp".to_owned(),
        },
    );

    assert_eq!(
        listed.unwrap_err().message,
        "the item has no field \"vultr api key\""
    );
    assert!(op.curl_run(1).is_none());
}

#[test]
fn at_the_first_start_the_regions_are_read_with_the_key_given_on_standard_input() {
    let op = operator_op(&[]);
    let curl = op.curl(&[(
        "regions",
        r#"{"regions":[{"id":"sgp","city":"Singapore","country":"SG"}]}"#,
        0,
    )]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let key = Secret::text("vk1".to_owned()).unwrap();

    let listed = list_first_action(&runner, &key);

    assert_eq!(listed.unwrap()[0].id, "sgp");
    let (args, input) = op.curl_run(1).unwrap();
    assert_eq!(input, "Authorization: Bearer vk1\n");
    assert!(!args.iter().any(|arg| arg.contains("vk1")), "{args:?}");
}

#[test]
fn the_new_server_forms_regions_say_which_have_no_network_and_what_to_make() {
    let op = operator_op(&[("vultr api key", "vk1")]);
    let curl = op.curl(&[
        (
            "regions",
            r#"{"regions":[{"id":"ewr","city":"New Jersey","country":"US"},{"id":"sgp","city":"Singapore","country":"SG"}]}"#,
            0,
        ),
        (
            "vpcs",
            r#"{"vpcs":[{"id":"v1","description":"orchard-net","region":"sgp"}]}"#,
            0,
        ),
    ]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let wanted = Wanted::Regions {
        network: Some("orchard-net".to_owned()),
    };

    let listed = list_action(&runner, &operator_item_of(&op), &wanted).unwrap();

    let warnings: Vec<_> = listed.iter().map(|r| r.warning.as_deref()).collect();
    assert_eq!(
        warnings,
        [
            Some(
                "no network described \"orchard-net\" in region ewr (it is in sgp): make one there at Vultr, with that description and a NAT gateway, or choose sgp"
            ),
            None
        ]
    );
}

#[test]
fn the_regions_are_listed_all_the_same_when_the_networks_cannot_be_read() {
    let op = operator_op(&[("vultr api key", "vk1")]);
    let curl = op.curl(&[
        (
            "regions",
            r#"{"regions":[{"id":"sgp","city":"Singapore","country":"SG"}]}"#,
            0,
        ),
        ("vpcs", "", 22),
    ]);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    let wanted = Wanted::Regions {
        network: Some("orchard-net".to_owned()),
    };

    let listed = list_action(&runner, &operator_item_of(&op), &wanted).unwrap();

    assert_eq!(listed[0].warning, None);
}
