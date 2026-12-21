//! The request the server is told to apply, built from a server's entry alone.

use drydock::model::ServerFile;
use drydock::server_request::request_of;
use drydock_core::types::ServerName;
use serde_json::{Value, json};

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee app-x";

fn entry(account: Option<&str>) -> ServerFile {
    let app = |port: u16, secrets: &[&str], key: Option<&str>| {
        let mut app = json!({"port": port, "secrets": secrets});
        if let Some(key) = key {
            app["login_key"] = key.into();
        }
        app
    };
    serde_json::from_value(json!({
        "region": "sgp", "size": "vc2-1c-1gb", "image": "ubuntu",
        "secret_service_account": account,
        "apps": {
            "tally": app(18080, &["API_KEY", "DATABASE_URL"], Some(KEY)),
            "lantern": app(18081, &["STRIPE_KEY"], Some(KEY)),
            "plain": app(18082, &[], Some(KEY)),
            "new": app(18083, &["TOKEN_X"], None),
        }
    }))
    .unwrap()
}

fn sent(record: &ServerFile) -> Value {
    let server = ServerName::try_from("orchard".to_owned()).unwrap();
    serde_json::to_value(request_of(&server, record, None)).unwrap()
}

#[test]
fn a_server_with_secrets_on_record_is_told_its_vault_and_every_apps_item_whatever_the_action() {
    let request = sent(&entry(Some("srv-orchard-1")));

    assert_eq!(request["vault"], "srv-orchard");
    let apps = request["apps"].as_object().unwrap();
    assert_eq!(
        apps.keys().collect::<Vec<_>>(),
        ["lantern", "plain", "tally"],
        "an app with no login key is left out"
    );
    assert_eq!(apps["tally"]["secrets_item"], "tally");
    assert_eq!(apps["lantern"]["secrets_item"], "lantern");
    assert_eq!(apps["plain"]["secrets_item"], Value::Null);
    assert_eq!(request["tunnel_token"], Value::Null);
    assert_eq!(request["vault_token"], Value::Null);
}

#[test]
fn a_server_with_no_service_account_on_record_is_told_no_vault_and_no_item() {
    let request = sent(&entry(None));

    assert_eq!(request["vault"], Value::Null);
    for app in request["apps"].as_object().unwrap().values() {
        assert_eq!(app["secrets_item"], Value::Null);
    }
}
