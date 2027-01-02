//! The vendor seam: each read-only call to Vultr and Tailscale as `curl` is asked it, what each
//! answer means, and the three checks of the first start together.

mod common;

use common::{FakeOp, first, runner_of};
use drydock::vendor::{Check, Listed, Network, VULTR_OS, Vendors, check_first_start};
use drydock_core::process::{Runner, Secret};
use drydock_core::types::VendorWord;

const FLAGS: [&str; 5] = ["--silent", "--show-error", "--fail", "--max-time", "20"];
const VPCS: &str = "https://api.vultr.com/v2/vpcs?per_page=500";
const OS: &str = "https://api.vultr.com/v2/os?per_page=500";
const REGIONS: &str = "https://api.vultr.com/v2/regions?per_page=500";
const PLANS: &str = "https://api.vultr.com/v2/plans?per_page=500";
const TOKEN: &str = "https://api.tailscale.com/api/v2/oauth/token";
const DEVICES: &str = "https://api.tailscale.com/api/v2/tailnet/-/devices";

const NETWORKS: &str = r#"{"vpcs":[{"id":"a1","description":"other-net","region":"ewr"},{"id":"b2","description":"orchard-net","region":"ewr"}]}"#;
const SYSTEMS: &str =
    r#"{"os":[{"id":1,"name":"Debian 12 x64"},{"id":2,"name":"Ubuntu 26.04 LTS x64"}]}"#;
const REGION_ANSWER: &str = r#"{"regions":[
    {"id":"sgp","city":"Singapore","country":"SG"},
    {"id":"ewr","city":"New Jersey","country":"US"},
    {"id":"bad id","city":"x","country":"y"},
    {"city":"No","country":"Id"},
    {"id":"nocity","country":"Z"},
    {"id":"nocountry","city":"Y"}]}"#;
const PLAN_ANSWER: &str = r#"{"plans":[
    {"id":"voc-c-2c-4gb-50s-amd","type":"voc","vcpu_count":2,"ram":4096,"disk":50,"monthly_cost":60,"locations":["sgp"]},
    {"id":"vhp-1c-1gb-amd","type":"vhp","vcpu_count":1,"ram":1024,"disk":25,"monthly_cost":6,"locations":["sgp"]},
    {"id":"vhf-1c-1gb","type":"vhf","vcpu_count":1,"ram":1024,"disk":32,"monthly_cost":6,"locations":["sgp","ewr"]},
    {"id":"vhf-2c-2gb","type":"vhf","vcpu_count":2,"ram":2048,"disk":64,"monthly_cost":12,"locations":["ewr"]},
    {"id":"vcg-a100-1c-6g-4vram","type":"vcg","vcpu_count":6,"ram":61440,"disk":70,"monthly_cost":90,"locations":["sgp"]},
    {"id":"vdm-1c-1gb","type":"vdm","vcpu_count":1,"ram":1024,"monthly_cost":1,"locations":["sgp"]},
    {"id":"vc2-untyped","vcpu_count":1,"ram":1024,"monthly_cost":1,"locations":["sgp"]},
    {"id":"vc2-1c-2gb","type":"vc2","vcpu_count":1,"ram":2048,"disk":55,"monthly_cost":10,"locations":["sgp","ewr"]},
    {"id":"vc2-4c-8gb","type":"vc2","vcpu_count":4,"ram":8192,"monthly_cost":20,"locations":["sgp"]},
    {"id":"vc2-16c-64gb","type":"vc2","vcpu_count":16,"ram":65536,"disk":1280,"monthly_cost":320,"locations":["sgp"]},
    {"id":"vc2-1c-3gb","type":"vc2","vcpu_count":1,"ram":3072,"monthly_cost":3,"locations":[]},
    {"id":"vc2-1c-1gb","type":"vc2","vcpu_count":1,"ram":1024,"monthly_cost":5,"locations":["ewr"]},
    {"id":"vc2-1c-0.5gb","type":"vc2","vcpu_count":1,"ram":512,"monthly_cost":2.5,"locations":["sgp"]},
    {"id":"vc2-1c-512mb","type":"vc2","vcpu_count":1,"ram":512,"disk":10,"monthly_cost":2.5,"locations":["sgp"]},
    {"id":"vc2-2c-4gb","type":"vc2","vcpu_count":2,"ram":4096,"disk":0,"monthly_cost":20.0},
    {"id":"vc2-9c-9gb","type":"vc2","vcpu_count":9,"ram":9216,"locations":["sgp"]},
    {"id":"vc2-no-cpu","type":"vc2","ram":1024,"monthly_cost":1,"locations":["sgp"]},
    {"id":"vc2-no-ram","type":"vc2","vcpu_count":1,"monthly_cost":1,"locations":["sgp"]}]}"#;
const TOKEN_ANSWER: &str =
    r#"{"access_token":"tskey-api-tok123","token_type":"Bearer","expires_in":3600}"#;
const DEVICE_ANSWER: &str =
    r#"{"devices":[{"name":"mac.example-tailnet.ts.net","hostname":"mac"}]}"#;

const NETWORK_FAILED: &str = "Vultr refused the call or did not answer: check the API key and that this Mac's address is allowed in Vultr";
const TOKEN_REFUSED: &str = "Tailscale refused the client id and secret or did not answer: check them in the Tailscale console and that this Mac is online";
const DEVICES_REFUSED: &str = "Tailscale refused the device list or did not answer: add the scope \"devices:core\" to the client in the Tailscale console, and check that this Mac is online";
const NO_DEVICE: &str =
    "Tailscale lists no device to read the tailnet name from: join a machine to the tailnet first";

fn secret(text: &str) -> Secret {
    Secret::text(text.to_owned()).unwrap()
}

// A stand-in curl answering each call as (call, body, exit status) says.
fn world_with(answers: &[(&str, &str, i32)]) -> (FakeOp, Runner) {
    let op = FakeOp::new(&[]);
    let curl = op.curl(answers);
    let runner = runner_of(&[("DRYDOCK_CURL", &curl)]);
    (op, runner)
}

// All four calls answered with exit status 0.
fn world(vpcs: &str, os: &str, token: &str, devices: &str) -> (FakeOp, Runner) {
    world_with(&[
        ("vpcs", vpcs, 0),
        ("os", os, 0),
        ("token", token, 0),
        ("devices", devices, 0),
    ])
}

// The arguments of a call: `--disable` first, so curl reads no ~/.curlrc of the person.
fn args(rest: &[&str], url: &str) -> Vec<String> {
    ["--disable"]
        .iter()
        .chain(&FLAGS)
        .chain(rest)
        .chain(&[url])
        .map(|a| (*a).to_owned())
        .collect()
}

fn mess(error: drydock_core::error::Error) -> (i32, String) {
    (error.code, error.message)
}

#[test]
fn the_networks_are_asked_with_the_key_on_standard_input_and_a_network_is_found_by_its_description()
{
    let (op, runner) = world(NETWORKS, "", "", "");

    let found = Vendors::new(&runner).vultr_network(&secret("vk1"), "orchard-net", "ewr");

    assert_eq!(found.unwrap(), Network::Here);
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--header", "@-"], VPCS),
            "Authorization: Bearer vk1\n".to_owned()
        )
    );
}

#[test]
fn a_network_is_missing_unless_a_description_is_exactly_the_one_asked() {
    for asked in ["orchard", "Orchard-Net", "orchard-net-2"] {
        let (_op, runner) = world(
            r#"{"vpcs":[{"id":"a1"},{"id":"b2","description":"orchard-net","region":"ewr"}]}"#,
            "",
            "",
            "",
        );

        let found = Vendors::new(&runner).vultr_network(&secret("vk1"), asked, "ewr");

        assert_eq!(
            found.unwrap(),
            Network::Missing(format!(
                "no network described \"{asked}\" in region ewr: make one there at Vultr, with that description and a NAT gateway"
            ))
        );
    }
}

#[test]
fn a_network_of_one_description_is_found_in_its_own_region_and_missing_in_another_with_both_named()
{
    let two = r#"{"vpcs":[{"id":"a1","description":"orchard-net","region":"sgp"},{"id":"b2","description":"orchard-net","region":"ams"}]}"#;
    let (_op, runner) = world(two, "", "", "");
    let vendors = Vendors::new(&runner);
    let found = |region| {
        vendors
            .vultr_network(&secret("vk1"), "orchard-net", region)
            .unwrap()
    };

    assert_eq!(found("sgp"), Network::Here);
    assert_eq!(found("ams"), Network::Here);
    assert_eq!(
        found("ewr"),
        Network::Missing("no network described \"orchard-net\" in region ewr (it is in ams, sgp): make one there at Vultr, with that description and a NAT gateway, or choose ams, sgp".to_owned())
    );
}

#[test]
fn a_network_that_says_no_region_is_neither_found_nor_missing_unless_another_is_in_the_region() {
    let unsaid = r#"{"id":"a1","description":"orchard-net"}"#;
    let here = r#"{"id":"b2","description":"orchard-net","region":"ewr"}"#;
    for (networks, expected) in [
        (unsaid.to_owned(), Network::Unsaid),
        (format!("{unsaid},{here}"), Network::Here),
    ] {
        let body = format!(r#"{{"vpcs":[{networks}]}}"#);
        let (_op, runner) = world(&body, "", "", "");

        let found = Vendors::new(&runner).vultr_network(&secret("vk1"), "orchard-net", "ewr");

        assert_eq!(found.unwrap(), expected, "{networks}");
    }
}

#[test]
fn a_volume_is_looked_up_by_its_id_and_an_answer_that_does_not_say_where_it_is_is_an_error() {
    let id = |id: &str| VendorWord::try_from(id.to_owned()).unwrap();
    let answer = r#"{"blocks":[{"id":"b-1","attached_to_instance":"i-1"},{"id":"b-2","attached_to_instance":""},{"id":"b-3"}]}"#;
    let cases = [
        ("b-1", Ok(Some("i-1".to_owned()))),
        ("b-2", Ok(Some(String::new()))),
        ("b-4", Ok(None)),
        (
            "b-3",
            Err("Vultr's answer does not say what the volume is attached to".to_owned()),
        ),
    ];
    for (asked, expected) in cases {
        let (op, runner) = world_with(&[("blocks", answer, 0)]);

        let on = Vendors::new(&runner).vultr_volume_is_on(&secret("vk1"), &id(asked));

        assert_eq!(on.map_err(|e| e.message), expected, "{asked}");
        assert_eq!(
            op.curl_run(1).unwrap(),
            (
                args(
                    &["--header", "@-"],
                    "https://api.vultr.com/v2/blocks?per_page=500"
                ),
                "Authorization: Bearer vk1\n".to_owned()
            )
        );
    }
}

#[test]
fn a_detach_names_one_volume_and_gives_the_key_on_standard_input_alone() {
    let (op, runner) = world_with(&[("detach", "", 0)]);
    let id = VendorWord::try_from("b-1".to_owned()).unwrap();

    let done = Vendors::new(&runner).vultr_detach(&secret("vk1"), &id);

    assert_eq!(done, Ok(()));
    let own = [
        "--header",
        "@-",
        "--header",
        "Content-Type: application/json",
        "--data",
        r#"{"live":true}"#,
    ];
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&own, "https://api.vultr.com/v2/blocks/b-1/detach"),
            "Authorization: Bearer vk1\n".to_owned()
        )
    );
}

#[test]
fn a_detach_that_vultr_refuses_is_an_error_that_shows_no_key() {
    let (_op, runner) = world_with(&[("detach", "", 22)]);
    let id = VendorWord::try_from("b-1".to_owned()).unwrap();

    let refused = Vendors::new(&runner).vultr_detach(&secret("vk1"), &id);

    assert_eq!(refused.unwrap_err().message, NETWORK_FAILED);
}

#[test]
fn the_systems_are_asked_with_the_key_on_standard_input_and_a_system_is_found_by_its_name() {
    let (op, runner) = world("", SYSTEMS, "", "");

    let found = Vendors::new(&runner).vultr_os(&secret("vk1"), VULTR_OS);

    assert!(found.is_ok(), "{found:?}");
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--header", "@-"], OS),
            "Authorization: Bearer vk1\n".to_owned()
        )
    );
}

#[test]
fn a_system_is_missing_unless_a_name_is_exactly_the_one_asked() {
    for list in [
        r#"{"os":[{"id":1,"name":"Debian 12 x64"}]}"#,
        r#"{"os":[{"id":2,"name":"ubuntu 26.04 lts x64"}]}"#,
    ] {
        let (_op, runner) = world("", list, "", "");

        let error = Vendors::new(&runner)
            .vultr_os(&secret("vk1"), VULTR_OS)
            .unwrap_err();

        assert_eq!(
            mess(error),
            (
                1,
                "Vultr does not list the system \"Ubuntu 26.04 LTS x64\"".to_owned()
            )
        );
    }
}

#[test]
fn a_vultr_call_that_fails_or_is_not_answered_with_a_list_says_what_to_check_and_nothing_of_the_answer()
 {
    // (what curl did, its body, its status, what each call says)
    let rows = [
        (
            "an http error",
            r#"{"error":"leak"}"#,
            22,
            NETWORK_FAILED,
            NETWORK_FAILED,
        ),
        (
            "not json",
            "leak",
            0,
            "Vultr's answer was not a list of networks",
            "Vultr's answer was not a list of systems",
        ),
        (
            "not a list",
            r#"{"vpcs":"leak","os":"leak"}"#,
            0,
            "Vultr's answer was not a list of networks",
            "Vultr's answer was not a list of systems",
        ),
        (
            "no list",
            r#"{"other":[]}"#,
            0,
            "Vultr's answer was not a list of networks",
            "Vultr's answer was not a list of systems",
        ),
    ];
    for (case, body, status, networks, systems) in rows {
        let (_op, runner) = world_with(&[("vpcs", body, status), ("os", body, status)]);
        let vendors = Vendors::new(&runner);

        let network = vendors
            .vultr_network(&secret("vk1"), "orchard-net", "ewr")
            .unwrap_err();
        let system = vendors.vultr_os(&secret("vk1"), VULTR_OS).unwrap_err();

        assert_eq!(mess(network), (1, networks.to_owned()), "{case}");
        assert_eq!(mess(system), (1, systems.to_owned()), "{case}");
    }
}

#[test]
fn without_curl_every_call_says_it_cannot_run_curl() {
    let runner = runner_of(&[("DRYDOCK_CURL", std::path::Path::new("/nonexistent/curl"))]);
    let (vendors, key) = (Vendors::new(&runner), secret("vk1"));

    let said: Vec<String> = [
        vendors
            .vultr_network(&key, "orchard-net", "ewr")
            .map(|_| ()),
        vendors.vultr_os(&key, VULTR_OS),
        vendors.tailnet("tsid", &key).map(|_| ()),
    ]
    .into_iter()
    .map(|result| result.unwrap_err().message)
    .collect();

    assert_eq!(said, ["cannot run curl"; 3]);
}

#[test]
fn the_tailnet_is_read_with_a_token_made_from_the_client_and_the_device_list_it_may_read() {
    let (op, runner) = world("", "", TOKEN_ANSWER, DEVICE_ANSWER);

    let tailnet = Vendors::new(&runner)
        .tailnet("tsid", &secret("tss"))
        .unwrap();

    assert_eq!(tailnet.as_str(), "example-tailnet.ts.net");
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--data", "@-"], TOKEN),
            "client_id=tsid&client_secret=tss&grant_type=client_credentials\n".to_owned()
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

#[test]
fn the_tailnet_is_what_follows_the_first_dot_of_the_first_name_that_has_one() {
    let (_op, runner) = world(
        "",
        "",
        TOKEN_ANSWER,
        r#"{"devices":[{"name":"nodot"},{"name":"a.b.ts.net"},{"name":"c.d.ts.net"}]}"#,
    );

    let tailnet = Vendors::new(&runner)
        .tailnet("tsid", &secret("tss"))
        .unwrap();

    assert_eq!(tailnet.as_str(), "b.ts.net");
}

#[test]
fn a_device_shared_in_from_another_tailnet_does_not_name_the_tailnet() {
    let (_op, runner) = world(
        "",
        "",
        TOKEN_ANSWER,
        r#"{"devices":[{"name":"x.other.ts.net","isExternal":true},{"name":"a.b.ts.net","isExternal":false}]}"#,
    );

    let tailnet = Vendors::new(&runner)
        .tailnet("tsid", &secret("tss"))
        .unwrap();

    assert_eq!(tailnet.as_str(), "b.ts.net");
}

#[test]
fn no_usable_device_name_leaves_no_tailnet_to_read() {
    let rows = [
        ("no device", r#"{"devices":[]}"#, NO_DEVICE),
        ("no dot", r#"{"devices":[{"name":"nodot"}]}"#, NO_DEVICE),
        ("no name", r#"{"devices":[{"hostname":"mac"}]}"#, NO_DEVICE),
        (
            "a name that is not a tailnet",
            r#"{"devices":[{"name":"a.Bad Name"}]}"#,
            "Tailscale's device name is not a tailnet name",
        ),
    ];
    for (case, devices, said) in rows {
        let (_op, runner) = world("", "", TOKEN_ANSWER, devices);

        let error = Vendors::new(&runner)
            .tailnet("tsid", &secret("tss"))
            .unwrap_err();

        assert_eq!(mess(error), (1, said.to_owned()), "{case}");
    }
}

#[test]
fn a_token_that_is_not_made_says_so_and_the_devices_are_not_asked() {
    let rows = [
        ("an http error", r#"{"error":"leak"}"#, 22),
        ("not json", "leak", 0),
        ("no token", r#"{"other":"leak"}"#, 0),
        ("a token with a space", r#"{"access_token":"le ak"}"#, 0),
    ];
    for (case, body, status) in rows {
        let (op, runner) = world_with(&[("token", body, status), ("devices", DEVICE_ANSWER, 0)]);

        let error = Vendors::new(&runner)
            .tailnet("tsid", &secret("tss"))
            .unwrap_err();

        assert_eq!(mess(error), (1, TOKEN_REFUSED.to_owned()), "{case}");
        assert!(op.curl_run(2).is_none(), "{case}");
    }
}

#[test]
fn a_device_list_that_is_refused_names_the_scope_and_one_that_is_no_list_says_so() {
    let rows = [
        (
            "an http error",
            r#"{"message":"leak"}"#,
            22,
            DEVICES_REFUSED,
        ),
        (
            "not json",
            "leak",
            0,
            "Tailscale's answer was not a list of devices",
        ),
        (
            "not a list",
            r#"{"devices":"leak"}"#,
            0,
            "Tailscale's answer was not a list of devices",
        ),
        (
            "no list",
            r#"{"other":[]}"#,
            0,
            "Tailscale's answer was not a list of devices",
        ),
    ];
    for (case, body, status, said) in rows {
        let (_op, runner) = world_with(&[("token", TOKEN_ANSWER, 0), ("devices", body, status)]);

        let error = Vendors::new(&runner)
            .tailnet("tsid", &secret("tss"))
            .unwrap_err();

        assert_eq!(mess(error), (1, said.to_owned()), "{case}");
    }
}

#[test]
fn a_client_id_or_secret_that_cannot_go_in_a_form_body_is_refused_before_any_call() {
    for (id, client_secret) in [
        ("ts id", "tss"),
        ("tsid", "a&b"),
        ("tsid", "a=b"),
        ("tsid", "a+b"),
    ] {
        let (op, runner) = world("", "", TOKEN_ANSWER, DEVICE_ANSWER);

        let error = Vendors::new(&runner)
            .tailnet(id, &secret(client_secret))
            .unwrap_err();

        assert_eq!(
            mess(error),
            (
                1,
                "the client id or secret has a character the check cannot send".to_owned()
            )
        );
        assert!(op.curl_run(1).is_none());
    }
}

#[test]
fn the_checks_make_four_curl_runs_and_three_lines_in_a_fixed_order_each_run_with_its_own_credential()
 {
    let (op, runner) = world(NETWORKS, SYSTEMS, TOKEN_ANSWER, DEVICE_ANSWER);

    let checked = check_first_start(&runner, &first());

    let line = |what, note: &str| Check {
        what,
        outcome: Ok(note.to_owned()),
    };
    assert_eq!(
        checked.lines,
        [
            line("Vultr network", "found in region ewr"),
            line("Vultr OS", "\"Ubuntu 26.04 LTS x64\" is listed"),
            line("Tailscale", "tailnet example-tailnet.ts.net"),
        ]
    );
    assert_eq!(checked.tailnet.unwrap().as_str(), "example-tailnet.ts.net");
    let urls: Vec<String> = (1..=4)
        .map(|n| op.curl_run(n).unwrap().0.last().unwrap().clone())
        .collect();
    assert_eq!(urls, [VPCS, OS, TOKEN, DEVICES]);
    assert!(op.curl_run(5).is_none());
    let sent: Vec<String> = (1..=4).map(|n| op.curl_run(n).unwrap().1).collect();
    assert_eq!(
        sent,
        [
            "Authorization: Bearer vk1\n",
            "Authorization: Bearer vk1\n",
            "client_id=tsid&client_secret=tss&grant_type=client_credentials\n",
            "Authorization: Bearer tskey-api-tok123\n",
        ]
    );
}

#[test]
fn a_failed_check_leaves_the_others_to_run_and_only_the_device_list_waits_for_the_token() {
    let missing = r#"{"vpcs":[{"id":"a1","description":"other-net"}]}"#;
    let line = |what, note: &str| Check {
        what,
        outcome: Ok(note.to_owned()),
    };
    let bad = |what, why: &str| Check {
        what,
        outcome: Err(why.to_owned()),
    };
    let network_ok = line("Vultr network", "found in region ewr");
    let os_ok = line("Vultr OS", "\"Ubuntu 26.04 LTS x64\" is listed");
    let tailnet_ok = line("Tailscale", "tailnet example-tailnet.ts.net");
    // (case, the four answers, the three lines, curl runs, whether a tailnet was read)
    let rows = [
        (
            "no network",
            [missing, SYSTEMS, TOKEN_ANSWER, DEVICE_ANSWER],
            [
                bad(
                    "Vultr network",
                    "no network described \"orchard-net\" in region ewr: make one there at Vultr, with that description and a NAT gateway",
                ),
                os_ok.clone(),
                tailnet_ok,
            ],
            4,
            true,
        ),
        (
            "no token",
            [NETWORKS, SYSTEMS, "leak", DEVICE_ANSWER],
            [network_ok, os_ok, bad("Tailscale", TOKEN_REFUSED)],
            3,
            false,
        ),
    ];
    for (case, answers, lines, runs, tailnet) in rows {
        let (op, runner) = world(answers[0], answers[1], answers[2], answers[3]);

        let checked = check_first_start(&runner, &first());

        assert_eq!(checked.lines, lines, "{case}");
        assert!(op.curl_run(runs).is_some(), "{case}");
        assert!(op.curl_run(runs + 1).is_none(), "{case}");
        assert_eq!(checked.tailnet.is_some(), tailnet, "{case}");
        assert!(!checked.all_ok(), "{case}");
    }
}

#[test]
fn no_line_error_or_debug_text_repeats_a_credential_or_an_answer() {
    let rows = [
        ("every call fails with a body", 22, ["leak"; 4]),
        ("every answer is wrong", 0, ["leak"; 4]),
        (
            "the token is good and the list is not",
            0,
            ["leak", "leak", TOKEN_ANSWER, r#"{"devices":"leak"}"#],
        ),
    ];
    for (case, status, bodies) in rows {
        let calls = ["vpcs", "os", "token", "devices"];
        let answers: Vec<_> = (0..4).map(|i| (calls[i], bodies[i], status)).collect();
        let (_op, runner) = world_with(&answers);

        let checked = check_first_start(&runner, &first());

        let shown = format!("{checked:?}");
        for credential in ["vk1", "tss", "tskey-api-tok123", "leak"] {
            assert!(!shown.contains(credential), "{case}: {shown}");
        }
    }
}

fn listed(rows: &[(&str, &str)]) -> Vec<Listed> {
    rows.iter()
        .map(|(id, note)| Listed {
            id: (*id).to_owned(),
            note: (*note).to_owned(),
            group: None,
            warning: None,
        })
        .collect()
}

// Rows of sizes: (group, id, note).
fn grouped(rows: &[(&'static str, &str, &str)]) -> Vec<Listed> {
    rows.iter()
        .map(|(group, id, note)| Listed {
            id: (*id).to_owned(),
            note: (*note).to_owned(),
            group: Some(*group),
            warning: None,
        })
        .collect()
}

#[test]
fn the_regions_are_asked_with_the_key_on_standard_input_and_listed_by_id_with_their_city_and_country()
 {
    let (op, runner) = world_with(&[("regions", REGION_ANSWER, 0)]);

    let regions = Vendors::new(&runner).vultr_regions(&secret("vk1"));

    assert_eq!(
        regions.unwrap(),
        listed(&[("ewr", "New Jersey, US"), ("sgp", "Singapore, SG")])
    );
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--header", "@-"], REGIONS),
            "Authorization: Bearer vk1\n".to_owned()
        )
    );
}

#[test]
fn the_sizes_of_a_region_are_grouped_by_kind_each_by_price_with_cpu_memory_disk_and_cost() {
    let (op, runner) = world_with(&[("plans", PLAN_ANSWER, 0)]);

    let sizes = Vendors::new(&runner).vultr_sizes(&secret("vk1"), "sgp");

    // The groups go Regular, High frequency, High performance, Dedicated CPU, whatever the order
    // of the answer. Not listed: a GPU plan (vcg, vdm), a plan with no type, a dot in the id,
    // another region, no region at all (`locations` empty), a missing price, CPU count or memory.
    // No `locations`: every region. A disk of 0 (vc2-2c-4gb) or none (vc2-4c-8gb) leaves that
    // part out. Two of one price go by id, though the later id comes first.
    assert_eq!(
        sizes.unwrap(),
        grouped(&[
            (
                "Regular",
                "vc2-1c-512mb",
                "1 CPU, 512 MB, 10 GB disk, $2.50/month"
            ),
            (
                "Regular",
                "vc2-1c-2gb",
                "1 CPU, 2 GB, 55 GB disk, $10/month"
            ),
            ("Regular", "vc2-2c-4gb", "2 CPU, 4 GB, $20/month"),
            ("Regular", "vc2-4c-8gb", "4 CPU, 8 GB, $20/month"),
            (
                "Regular",
                "vc2-16c-64gb",
                "16 CPU, 64 GB, 1280 GB disk, $320/month"
            ),
            (
                "High frequency",
                "vhf-1c-1gb",
                "1 CPU, 1 GB, 32 GB disk, $6/month"
            ),
            (
                "High performance",
                "vhp-1c-1gb-amd",
                "1 CPU, 1 GB, 25 GB disk, $6/month"
            ),
            (
                "Dedicated CPU",
                "voc-c-2c-4gb-50s-amd",
                "2 CPU, 4 GB, 50 GB disk, $60/month"
            ),
        ])
    );
    assert_eq!(
        op.curl_run(1).unwrap(),
        (
            args(&["--header", "@-"], PLANS),
            "Authorization: Bearer vk1\n".to_owned()
        )
    );
}

#[test]
fn a_region_no_plan_is_listed_in_has_no_sizes() {
    let located = r#"{"plans":[{"id":"vc2-1c-2gb","type":"vc2","vcpu_count":1,"ram":2048,"monthly_cost":10,"locations":["sgp"]}]}"#;
    let (_op, runner) = world_with(&[("plans", located, 0)]);

    let sizes = Vendors::new(&runner).vultr_sizes(&secret("vk1"), "zzz");

    assert_eq!(sizes.unwrap(), Vec::new());
}

#[test]
fn a_failed_read_of_regions_or_sizes_says_what_to_check_and_nothing_of_the_answer() {
    // (what curl did, its body, its status, what each read says)
    let rows = [
        (
            "an http error",
            r#"{"error":"leak"}"#,
            22,
            NETWORK_FAILED,
            NETWORK_FAILED,
        ),
        (
            "not a list",
            r#"{"oops":1}"#,
            0,
            "Vultr's answer was not a list of regions",
            "Vultr's answer was not a list of sizes",
        ),
    ];
    for (case, body, status, regions, sizes) in rows {
        let (_op, runner) = world_with(&[("regions", body, status), ("plans", body, status)]);
        let vendors = Vendors::new(&runner);

        let region = vendors.vultr_regions(&secret("vk1")).unwrap_err();
        let size = vendors.vultr_sizes(&secret("vk1"), "sgp").unwrap_err();

        assert_eq!(mess(region), (1, regions.to_owned()), "{case}");
        assert_eq!(mess(size), (1, sizes.to_owned()), "{case}");
    }
}

#[test]
fn the_first_start_refuses_a_network_that_says_no_region() {
    let (_op, runner) = world(
        r#"{"vpcs":[{"id":"a1","description":"orchard-net"}]}"#,
        SYSTEMS,
        TOKEN_ANSWER,
        DEVICE_ANSWER,
    );

    let checked = check_first_start(&runner, &first());

    assert_eq!(
        checked.lines[0].outcome,
        Err("Vultr's answer does not say which region the network is in".to_owned())
    );
}
