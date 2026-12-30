//! The request the server is told to apply, built from a server's entry alone.

use std::collections::BTreeMap;

use drydock::model::{SeenVolume, ServerFile, VolumeFile};
use drydock::server_request::{on_machine, request_of};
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

fn volume(serial: &str, instance: Option<&str>) -> VolumeFile {
    serde_json::from_value(json!({
        "region": "sgp", "size_gb": 40, "kind": "performance",
        "mount_id": serial, "instance": instance,
    }))
    .unwrap()
}

fn name(n: &str) -> VolumeName {
    VolumeName::try_from(n.to_owned()).unwrap()
}

#[test]
fn a_server_is_sent_the_volume_whose_item_names_its_own_instance_and_no_other() {
    let volumes = BTreeMap::from([
        (name("free"), volume("sgp-1", None)),
        (name("held"), volume("sgp-2", Some("i-1"))),
    ]);
    let cases = [
        (Some("i-1"), Some("sgp-2")),
        (Some("i-2"), None),
        (None, None),
    ];

    for (instance, expected) in cases {
        let on = on_machine(instance, &volumes, None).unwrap();

        assert_eq!(
            on.as_ref().map(|on| on.data.serial.as_str()),
            expected,
            "{instance:?}"
        );
        assert!(on.is_none_or(|on| on.beside.is_none()), "{instance:?}");
    }
}

#[test]
fn of_two_volumes_on_a_machine_data_is_the_one_the_servers_record_names_there() {
    let volumes = BTreeMap::from([
        (name("bigger"), volume("sgp-1", Some("i-1"))),
        (name("data"), volume("sgp-2", Some("i-1"))),
    ]);
    let seen = |volume: &str, instance: &str| SeenVolume {
        name: name(volume),
        instance: instance.to_owned().try_into().unwrap(),
    };
    let cases = [
        (Some(seen("data", "i-1")), Some(("data", "bigger"))),
        (Some(seen("bigger", "i-1")), Some(("bigger", "data"))),
        (Some(seen("data", "i-0")), None),
        (Some(seen("logs", "i-1")), None),
        (None, None),
    ];

    for (seen, expected) in cases {
        let on = on_machine(Some("i-1"), &volumes, seen.as_ref());

        match expected {
            Some((data, beside)) => {
                let on = on.unwrap().unwrap();
                assert_eq!(on.data.volume.as_str(), data, "{seen:?}");
                assert_eq!(on.beside.unwrap().volume.as_str(), beside, "{seen:?}");
            }
            None => {
                let said = on.unwrap_err().message;
                assert!(
                    said.starts_with("volumes bigger and data are both on this server's machine"),
                    "{seen:?}: {said}"
                );
            }
        }
    }
}
