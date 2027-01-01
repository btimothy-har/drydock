//! The settings and a server's record, as a program reads and checks them.

mod support;

use drydock::model::{ServerFile, Settings};
use serde_json::json;
use support::{Edit, SERVER, SETTINGS, edited};

#[test]
fn both_parts_read_and_write_back_as_their_fixtures() {
    let settings = Settings::parse(SETTINGS).unwrap();
    let file = ServerFile::parse(SERVER).unwrap();

    assert_eq!(settings.to_json(), SETTINGS);
    assert_eq!(file.to_json(), SERVER);
    assert_eq!(file.apps["tally"].public, None);
    assert_eq!(file.apps["tally"].login_key, None);
}

#[test]
fn a_record_names_a_public_host_under_any_domain() {
    let file = ServerFile::parse(&edited(SERVER, |v| {
        v["apps"]["lantern"]["public"] = json!("a.b.example.test");
    }))
    .unwrap();

    file.check().unwrap();
}

#[test]
fn an_app_secret_listed_twice_is_one_secret_and_the_list_is_sorted() {
    let text = edited(SERVER, |v| {
        v["apps"]["tally"]["secrets"] = json!(["DATABASE_URL", "API_KEY", "DATABASE_URL"]);
    });

    let file = ServerFile::parse(&text).unwrap();

    let secrets: Vec<&str> = file.apps["tally"]
        .secrets
        .iter()
        .map(|s| s.as_str())
        .collect();
    assert_eq!(secrets, ["API_KEY", "DATABASE_URL"]);
}

#[test]
fn an_unknown_key_is_refused_and_named() {
    let server_rows: [(&str, Edit, &str); 2] = [
        ("a top-level key", |v| v["colour"] = json!("red"), "colour"),
        (
            "a key in an app",
            |v| v["apps"]["tally"]["colour"] = json!("red"),
            "colour",
        ),
    ];
    let settings_rows: [(&str, Edit, &str); 2] = [
        ("a top-level key", |v| v["extra"] = json!(1), "extra"),
        ("a key in tags", |v| v["tags"]["extra"] = json!(1), "extra"),
    ];

    for (case, edit, named) in server_rows {
        let error = ServerFile::parse(&edited(SERVER, edit)).unwrap_err();
        assert!(
            error.message.contains(named),
            "server, {case}: {}",
            error.message
        );
    }
    for (case, edit, named) in settings_rows {
        let error = Settings::parse(&edited(SETTINGS, edit)).unwrap_err();
        assert!(
            error.message.contains(named),
            "settings, {case}: {}",
            error.message
        );
    }
}

#[test]
fn an_app_listed_twice_is_refused_and_named() {
    let text = r#"{"region":"sgp","size":"vc2-1c-2gb","image":"x","apps":{
        "tally":{"port":18080,"private":"tally","secrets":[]},
        "tally":{"port":18081,"private":"other","secrets":[]}}}"#;

    let error = ServerFile::parse(text).unwrap_err();

    assert!(
        error.message.contains("app tally is listed twice"),
        "{}",
        error.message
    );
}

#[test]
fn a_value_breaking_the_rule_of_its_type_is_refused_at_parse() {
    let server_rows: [(&str, Edit, &str); 15] = [
        (
            "app name",
            |v| {
                let tally = v["apps"]["tally"].take();
                v["apps"]["Tally"] = tally;
            },
            "Tally",
        ),
        (
            "a low port",
            |v| v["apps"]["tally"]["port"] = json!(9999),
            "9999",
        ),
        (
            "a high port",
            |v| v["apps"]["tally"]["port"] = json!(20000),
            "20000",
        ),
        (
            "secret name",
            |v| v["apps"]["tally"]["secrets"] = json!(["database_url"]),
            "database_url",
        ),
        (
            "secret name starting with a digit",
            |v| v["apps"]["tally"]["secrets"] = json!(["1KEY"]),
            "must match [A-Z][A-Z0-9_]{0,63}",
        ),
        (
            "secret name of 65 characters",
            |v| v["apps"]["tally"]["secrets"] = json!(["A".repeat(65)]),
            "must match [A-Z][A-Z0-9_]{0,63}",
        ),
        (
            "private name",
            |v| v["apps"]["tally"]["private"] = json!("Tally"),
            "Tally",
        ),
        (
            "public name",
            |v| v["apps"]["lantern"]["public"] = json!("Lantern.example.test"),
            "Lantern.example.test",
        ),
        (
            "login key",
            |v| v["apps"]["lantern"]["login_key"] = json!("not a key"),
            "not a key",
        ),
        (
            "host key",
            |v| v["host_key"] = json!("ssh-rsa AAAA x"),
            "ssh-rsa AAAA x",
        ),
        (
            "an upper-case region",
            |v| v["region"] = json!("SGP"),
            "SGP",
        ),
        (
            "an empty size",
            |v| v["size"] = json!(""),
            "must be lowercase",
        ),
        (
            "an empty image",
            |v| v["image"] = json!(""),
            "must not be empty",
        ),
        (
            "an empty service account",
            |v| v["secret_service_account"] = json!(""),
            "must not be empty",
        ),
        (
            "a size with a space",
            |v| v["size"] = json!("vc2 1c"),
            "vc2 1c",
        ),
    ];
    let settings_rows: [(&str, Edit, &str); 7] = [
        (
            "a tag without its prefix",
            |v| v["tags"]["server"] = json!("drydock-server"),
            "drydock-server",
        ),
        (
            "an app tag with capitals",
            |v| v["tags"]["app"] = json!("tag:Drydock"),
            "tag:Drydock",
        ),
        (
            "a tag of only the prefix",
            |v| v["tags"]["server"] = json!("tag:"),
            "tag:",
        ),
        (
            "an upper-case region",
            |v| v["defaults"]["region"] = json!("Sgp"),
            "Sgp",
        ),
        (
            "an empty size",
            |v| v["defaults"]["size"] = json!(""),
            "must be lowercase",
        ),
        (
            "an empty network",
            |v| v["vultr"]["network"] = json!(""),
            "must not be empty",
        ),
        (
            "an empty os",
            |v| v["vultr"]["os"] = json!(""),
            "must not be empty",
        ),
    ];

    for (case, edit, named) in server_rows {
        let error = ServerFile::parse(&edited(SERVER, edit)).unwrap_err();
        assert!(
            error.message.contains(named),
            "server, {case}: {}",
            error.message
        );
    }
    for (case, edit, named) in settings_rows {
        let error = Settings::parse(&edited(SETTINGS, edit)).unwrap_err();
        assert!(
            error.message.contains(named),
            "settings, {case}: {}",
            error.message
        );
    }
}

#[test]
fn an_app_and_its_services_may_share_a_port_and_a_record_without_services_names_none() {
    let plain = ServerFile::parse(SERVER).unwrap();
    assert!(!plain.to_json().contains("services"));
    let with = edited(SERVER, |v| {
        v["apps"]["tally"]["services"] = json!({
            "docs": {"port": v["apps"]["tally"]["port"], "public": "tally-docs.example.test"},
            "ui": {"port": 18099, "private": "tally-ui"},
        });
    });

    let record = ServerFile::parse(&with).unwrap();

    record.check().unwrap();
    assert_eq!(ServerFile::parse(&record.to_json()).unwrap(), record);
    let shown: Vec<_> = (record.apps["tally"].addresses())
        .map(|a| (a.service.map(|s| s.as_str()), a.private.map(|p| p.as_str())))
        .collect();
    assert_eq!(
        shown,
        [
            (None, Some("tally")),
            (Some("docs"), None),
            (Some("ui"), Some("tally-ui"))
        ]
    );
}

#[test]
fn a_record_breaking_a_save_time_check_is_refused_and_named() {
    let rows: [(&str, Edit, &str); 10] = [
        (
            "a port of a service that another app has",
            |v| {
                v["apps"]["tally"]["services"] =
                    json!({"ui": {"port": 18081, "private": "tally-ui"}})
            },
            "port 18081 is used by apps lantern and tally",
        ),
        (
            "a service with no address",
            |v| v["apps"]["tally"]["services"] = json!({"ui": {"port": 18099}}),
            "service tally-ui has neither a private nor a public name",
        ),
        (
            "a service whose name is longer than a private name may be",
            |v| {
                v["apps"]["tally"]["services"] =
                    json!({"abcdefghijklmnopqrstuvwxyz": {"port": 18099, "private": "tally-ui"}})
            },
            "the name tally-abcdefghijklmnopqrstuvwxyz has 32 characters, and a name has at most 31",
        ),
        (
            "a private name that is not the service's",
            |v| v["apps"]["tally"]["services"] = json!({"ui": {"port": 18099, "private": "other"}}),
            "service ui of app tally is called other, which is not its name",
        ),
        (
            "a public host that is not the service's",
            |v| {
                v["apps"]["tally"]["services"] =
                    json!({"ui": {"port": 18099, "public": "other.example.test"}})
            },
            "service ui of app tally is called other, which is not its name",
        ),
        (
            "a service called as another app is",
            |v| {
                v["apps"]["lantern-ui"] = v["apps"]["lantern"].clone();
                v["apps"]["lantern-ui"]["port"] = json!(18099);
                v["apps"]["lantern-ui"]["public"] = json!("lantern-ui.example.test");
                v["apps"]["lantern"]["services"] =
                    json!({"ui": {"port": 18081, "private": "lantern-ui"}});
            },
            "service ui of app lantern and app lantern-ui are both called lantern-ui",
        ),
        (
            "a port used twice",
            |v| v["apps"]["tally"]["port"] = json!(18081),
            "18081",
        ),
        (
            "a private name used twice",
            |v| v["apps"]["lantern"]["private"] = json!("tally"),
            "tally",
        ),
        (
            "a public name used twice",
            |v| v["apps"]["tally"]["public"] = json!("lantern.example.test"),
            "lantern.example.test",
        ),
        (
            "an app with no route",
            |v| {
                v["apps"]["tally"]
                    .as_object_mut()
                    .unwrap()
                    .remove("private");
            },
            "tally",
        ),
    ];

    for (case, edit, named) in rows {
        let file = ServerFile::parse(&edited(SERVER, edit)).unwrap();
        let error = file.check().unwrap_err();
        assert!(error.message.contains(named), "{case}: {}", error.message);
    }
}
