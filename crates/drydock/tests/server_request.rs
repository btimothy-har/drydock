//! The request the server is told to apply, built from a server's entry alone.

use std::collections::BTreeMap;

use drydock::model::{ServerFile, VolumeFile};
use drydock::server_request::{request_of, storage_of};
use drydock_core::types::VolumeName;
use serde_json::{Value, json};

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee app-x";

#[test]
fn a_server_is_told_every_app_that_has_a_login_key_with_its_port_and_no_environment() {
    let app = |port: u16| json!({"port": port, "secrets": []});
    let mut record = json!({
        "region": "sgp", "size": "vc2-1c-1gb", "image": "ubuntu",
        "secret_service_account": null,
        "apps": {"tally": app(18080), "lantern": app(18081), "new": app(18082)},
    });
    record["apps"]["tally"]["login_key"] = KEY.into();
    record["apps"]["lantern"]["login_key"] = KEY.into();
    let record: ServerFile = serde_json::from_value(record).unwrap();

    let request = serde_json::to_value(request_of(&record, None)).unwrap();

    let wanted = |port: u16| json!({"login_key": KEY, "port": port, "private": null, "environment": null, "environment_token": null});
    assert_eq!(
        request["apps"],
        json!({"lantern": wanted(18081), "tally": wanted(18080)})
    );
    assert_eq!(request["tunnel_token"], Value::Null);
}

#[test]
fn a_server_is_sent_the_volume_whose_item_names_its_own_instance_and_no_other() {
    let volume = |instance: Option<&str>| -> VolumeFile {
        serde_json::from_value(json!({
            "region": "sgp", "size_gb": 40, "kind": "performance",
            "mount_id": "sgp-0123456789abcd", "instance": instance,
        }))
        .unwrap()
    };
    let name = |n: &str| VolumeName::try_from(n.to_owned()).unwrap();
    let volumes = BTreeMap::from([
        (name("free"), volume(None)),
        (name("held"), volume(Some("i-1"))),
    ]);
    let cases = [
        (Some("i-1"), Some("held")),
        (Some("i-2"), None),
        (None, None),
    ];

    for (instance, expected) in cases {
        let storage = storage_of(instance, &volumes);

        assert_eq!(
            storage.as_ref().map(|s| s.volume.as_str()),
            expected,
            "{instance:?}"
        );
        if let Some(storage) = storage {
            assert_eq!(storage.serial.as_str(), "sgp-0123456789abcd");
        }
    }
}
