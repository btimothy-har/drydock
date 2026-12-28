//! The contracts' types, read through the library as a program would read a file.

use drydock_core::paths::Paths;
use drydock_core::state::State;
use drydock_core::types::{
    AdminUser, DiskSerial, Email, Forward, HostAddress, ListenAddress, Package, PersonName,
    Profile, ReleaseVersion, Sha256, SshPort, StageDir, VolumeKind, VolumeName, WorkspaceLabel,
};
use serde_json::{Value, json};

const STATE: &str = include_str!("fixtures/state.json");

type Edit = fn(&mut Value);

fn edited(fixture: &str, edit: Edit) -> String {
    let mut value: Value = serde_json::from_str(fixture).unwrap();
    edit(&mut value);
    value.to_string()
}

fn refusal_of_state(json: &str) -> String {
    State::parse(json).unwrap_err().message
}

#[test]
fn the_good_state_parses_with_its_retired_app() {
    let state = State::parse(STATE).unwrap();

    assert_eq!(state.cloudflare_hash.unwrap().as_str().len(), 71);
    assert_eq!(
        state.tunnel_applied.unwrap(),
        "/nix/store/aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa-cloudflared-2026.1.0/bin/cloudflared\n[Unit]\nDescription=drydock tunnel\n"
    );
    assert_eq!(state.vault.unwrap().as_str(), "srv-orchard");
    assert_eq!(state.apps["alpha"].private[0].name.as_str(), "hearth");
    assert_eq!(state.apps["alpha"].private[0].port.to_string(), "18002");
    assert!(state.apps["old"].retired);
    assert_eq!(state.apps["zulu"].uid.to_string(), "20002");
}

#[test]
fn a_state_with_a_null_cloudflare_hash_parses() {
    let json = edited(STATE, |v| v["cloudflare_hash"] = Value::Null);

    assert_eq!(State::parse(&json).unwrap().cloudflare_hash, None);
}

#[test]
fn a_state_without_the_tunnel_memo_parses_as_none_and_is_written_with_a_null() {
    let json = edited(STATE, |v| {
        v.as_object_mut().unwrap().remove("tunnel_applied");
    });

    let state = State::parse(&json).unwrap();

    assert_eq!(state.tunnel_applied, None);
    let written: Value = serde_json::from_str(&state.to_json().unwrap()).unwrap();
    assert_eq!(written["tunnel_applied"], Value::Null);
}

#[test]
fn the_good_state_is_written_back_byte_for_byte() {
    assert_eq!(State::parse(STATE).unwrap().to_json().unwrap(), STATE);
}

#[test]
fn the_environment_of_an_app_is_written_only_for_the_app_that_has_one() {
    let json = edited(STATE, |v| {
        v["apps"]["alpha"]["environment"] = json!("6ijsqfxvdxlwjcpsx7yrzs3tka");
    });

    let written = State::parse(&json).unwrap().to_json().unwrap();

    let written: Value = serde_json::from_str(&written).unwrap();
    assert_eq!(written, serde_json::from_str::<Value>(&json).unwrap());
    assert_eq!(written["apps"]["zulu"].get("environment"), None);
}

#[test]
fn a_vault_or_item_name_with_a_control_character_is_refused() {
    let cases: [(&str, Edit, &str); 6] = [
        (
            "a newline in the vault",
            |v| v["vault"] = json!("srv\norchard"),
            "vault",
        ),
        (
            "a NUL in the vault",
            |v| v["vault"] = json!("srv\u{0}orchard"),
            "vault",
        ),
        (
            "a delete character in the vault",
            |v| v["vault"] = json!("srv\u{7f}"),
            "vault",
        ),
        (
            "a newline in an item title",
            |v| v["apps"]["alpha"]["secrets_item"] = json!("app\nalpha"),
            "item title",
        ),
        (
            "a tab in an item title",
            |v| v["apps"]["alpha"]["secrets_item"] = json!("app\talpha"),
            "item title",
        ),
        (
            "an empty item title",
            |v| v["apps"]["alpha"]["secrets_item"] = json!(""),
            "item title",
        ),
    ];

    for (case, edit, named) in cases {
        let message = refusal_of_state(&edited(STATE, edit));
        assert!(message.contains(named), "{case}: {message}");
    }
}

#[test]
fn a_state_breaking_a_rule_is_refused() {
    let cases: [(&str, Edit, &str); 7] = [
        (
            "a version other than 1",
            |v| v["version"] = json!(2),
            "version 2: only 1 is known",
        ),
        (
            "a missing cloudflare hash",
            |v| {
                v.as_object_mut().unwrap().remove("cloudflare_hash");
            },
            "missing field `cloudflare_hash`",
        ),
        (
            "a missing vault",
            |v| {
                v.as_object_mut().unwrap().remove("vault");
            },
            "missing field `vault`",
        ),
        (
            "a missing secrets item",
            |v| {
                v["apps"]["alpha"]
                    .as_object_mut()
                    .unwrap()
                    .remove("secrets_item");
            },
            "missing field `secrets_item`",
        ),
        (
            "a user id below the app range",
            |v| v["apps"]["alpha"]["uid"] = json!(19999),
            "uid 19999 must be 20000-59999",
        ),
        (
            "an unknown key in a route",
            |v| v["apps"]["alpha"]["private"][0]["z"] = json!(1),
            "unknown field `z`",
        ),
        (
            "a commit in capitals",
            |v| v["drydock_commit"] = json!("3F2A9C1000000000000000000000000000000000"),
            r#"commit "3F2A9C1000000000000000000000000000000000""#,
        ),
    ];

    for (case, edit, refusal) in cases {
        let message = refusal_of_state(&edited(STATE, edit));
        assert!(message.contains(refusal), "{case}: {message}");
    }
}

#[test]
fn a_stage_folder_must_be_an_absolute_path_without_parent_parts() {
    let cases = [
        ("/var/lib/drydock/stage", true),
        ("/var/lib/drydock/stage/1.2_a-b", true),
        ("/", false),
        ("var/lib/drydock", false),
        ("/var/../etc", false),
        ("/var/lib drydock", false),
        ("/var/lib/drydock\n", false),
    ];

    for (dir, accepted) in cases {
        assert_eq!(
            StageDir::try_from(dir.to_string()).is_ok(),
            accepted,
            "{dir:?}"
        );
    }
}

#[test]
fn a_volume_has_a_server_style_name_a_virtio_serial_and_one_of_two_kinds() {
    let names = [
        ("pgdata", true),
        ("a", true),
        ("Pgdata", false),
        ("", false),
    ];
    let serials = [
        ("sgp-0123456789abcd", true),
        ("A_b-1", true),
        ("a b", false),
    ];

    for (name, accepted) in names {
        assert_eq!(
            VolumeName::try_from(name.to_owned()).is_ok(),
            accepted,
            "{name:?}"
        );
    }
    for (serial, accepted) in serials {
        assert_eq!(
            DiskSerial::try_from(serial.to_owned()).is_ok(),
            accepted,
            "{serial:?}"
        );
    }
    assert!(VolumeName::try_from("a".repeat(32)).is_ok());
    assert!(VolumeName::try_from("a".repeat(33)).is_err());
    assert!(DiskSerial::try_from("a".repeat(20)).is_ok());
    let kinds: Vec<VolumeKind> = serde_json::from_str(r#"["performance","standard"]"#).unwrap();
    assert_eq!(kinds, [VolumeKind::Performance, VolumeKind::Standard]);
    assert!(serde_json::from_str::<VolumeKind>(r#""fast""#).is_err());
}

#[test]
fn every_server_path_sits_under_the_root() {
    let paths = Paths::new("/scratch/root");

    assert_eq!(
        paths.state_file().to_str(),
        Some("/scratch/root/var/lib/drydock/state.json")
    );
    assert_eq!(
        paths
            .app_token(&"tally".to_owned().try_into().unwrap())
            .to_str(),
        Some("/scratch/root/home/drydock/.config/drydock/app-tokens/tally")
    );
    assert_eq!(
        paths.journal().to_str(),
        Some("/scratch/root/var/lib/drydock/journal")
    );
    assert_eq!(
        paths.nix_bin().to_str(),
        Some("/scratch/root/nix/var/nix/profiles/default/bin/nix")
    );
}

#[test]
fn a_workspace_label_is_a_short_lowercase_folder_name() {
    let long = "a".repeat(32);
    for ok in ["s1", "0a", "a-b", &long[..31]] {
        assert!(WorkspaceLabel::try_from(ok.to_owned()).is_ok(), "{ok}");
    }
    for bad in ["S1", "-a", "", "a b", "a/b", "..", long.as_str()] {
        let error = WorkspaceLabel::try_from(bad.to_owned()).unwrap_err();
        assert_eq!(
            error,
            format!("workspace label {bad:?} must match [a-z0-9][a-z0-9-]{{0,30}}"),
            "{bad}"
        );
    }
}

#[test]
fn a_host_ssh_would_misread_and_an_admin_in_capitals_are_refused() {
    let host = |text: &str| serde_json::from_value::<HostAddress>(json!(text)).unwrap_err();
    let admin = |text: &str| serde_json::from_value::<AdminUser>(json!(text)).unwrap_err();

    assert!(host("-v").to_string().contains(r#"server host "-v""#));
    assert!(
        host("srv one")
            .to_string()
            .contains(r#"server host "srv one""#)
    );
    assert!(admin("Admin").to_string().contains(r#"admin user "Admin""#));
}

#[test]
fn a_sha256_and_a_release_version_accept_only_their_own_characters() {
    let a64 = "a".repeat(64);
    let ones = "1".repeat(64);
    assert!(Sha256::try_from(a64.clone()).is_ok());
    for bad in [
        &a64[..63],
        &"a".repeat(65),
        &"A".repeat(64),
        "",
        &"g".repeat(64),
    ] {
        let error = Sha256::try_from(bad.to_owned()).unwrap_err();
        assert_eq!(
            error,
            format!("sha-256 {bad:?} must be 64 lowercase hex digits"),
            "{bad}"
        );
    }
    for ok in ["1.2.3", "0.1.0-rc.1+b5", ones.as_str()] {
        assert!(ReleaseVersion::try_from(ok.to_owned()).is_ok(), "{ok}");
    }
    for bad in ["", &"1".repeat(65), "1 2", "1'2", "1/2"] {
        let error = ReleaseVersion::try_from(bad.to_owned()).unwrap_err();
        assert_eq!(
            error,
            format!("release version {bad:?} must match [0-9A-Za-z.+-]{{1,64}}"),
            "{bad}"
        );
    }
}

#[test]
fn a_toolchain_value_breaking_its_rule_is_refused_quoting_it() {
    let check = |result: Result<(), String>| result.err();
    let long = "a".repeat(101);
    let long_refused = format!("package {long:?} must be nixpkgs attribute names joined by dots");
    let cases = [
        (
            "an unknown profile",
            check(Profile::try_from("Desk".to_owned()).map(drop)),
            Some(
                r#"profile "Desk" must be one of base, identity, development, desk, private, runtime, agents"#,
            ),
        ),
        (
            "a package with a space",
            check(Package::try_from("two words".to_owned()).map(drop)),
            Some(r#"package "two words" must be nixpkgs attribute names joined by dots"#),
        ),
        (
            "a package with an empty part",
            check(Package::try_from("a..b".to_owned()).map(drop)),
            Some(r#"package "a..b" must be nixpkgs attribute names joined by dots"#),
        ),
        (
            "a package starting with a digit",
            check(Package::try_from("7zz".to_owned()).map(drop)),
            Some(r#"package "7zz" must be nixpkgs attribute names joined by dots"#),
        ),
        (
            "a package over 100 characters",
            check(Package::try_from(long.clone()).map(drop)),
            Some(long_refused.as_str()),
        ),
        (
            "an email without @",
            check(Email::try_from("test1.example.com".to_owned()).map(drop)),
            Some(r#"email "test1.example.com" must be one @ with text on both sides and no space"#),
        ),
        (
            "an email with two @",
            check(Email::try_from("a@b@c".to_owned()).map(drop)),
            Some(r#"email "a@b@c" must be one @ with text on both sides and no space"#),
        ),
        (
            "an email with a space",
            check(Email::try_from("a b@c".to_owned()).map(drop)),
            Some(r#"email "a b@c" must be one @ with text on both sides and no space"#),
        ),
        (
            "a name with a newline",
            check(PersonName::try_from("Test\nOne".to_owned()).map(drop)),
            Some(r#"name "Test\nOne" must not be empty or hold a control character"#),
        ),
        (
            "a forward without a port",
            check(Forward::try_from("localhost".to_owned()).map(drop)),
            Some(r#"forward "localhost" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward without a host",
            check(Forward::try_from(":8080".to_owned()).map(drop)),
            Some(r#"forward ":8080" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward whose host has a space",
            check(Forward::try_from("a b:80".to_owned()).map(drop)),
            Some(r#"forward "a b:80" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward whose host has a control character",
            check(Forward::try_from("a\u{7f}b:80".to_owned()).map(drop)),
            Some(r#"forward "a\u{7f}b:80" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward whose port has a sign",
            check(Forward::try_from("localhost:+80".to_owned()).map(drop)),
            Some(r#"forward "localhost:+80" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward to any host",
            check(Forward::try_from("*:8080".to_owned()).map(drop)),
            Some(r#"forward "*:8080" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward to port 0",
            check(Forward::try_from("localhost:0".to_owned()).map(drop)),
            Some(r#"forward "localhost:0" must be host:port or host:*, with a literal host"#),
        ),
        (
            "a forward to any port of one host",
            check(Forward::try_from("localhost:*".to_owned()).map(drop)),
            None,
        ),
        (
            "a forward to one port",
            check(Forward::try_from("127.0.0.1:5432".to_owned()).map(drop)),
            None,
        ),
        (
            "an sshd port over 65535",
            check(SshPort::try_from(70000).map(drop)),
            Some("port 70000 must be a whole number from 1 to 65535"),
        ),
        (
            "an sshd port of 0",
            check(SshPort::try_from(0).map(drop)),
            Some("port 0 must be a whole number from 1 to 65535"),
        ),
        (
            "an sshd address that is a name",
            check(ListenAddress::try_from("mac.example.com".to_owned()).map(drop)),
            Some(r#"address "mac.example.com" must be an IPv4 or IPv6 address"#),
        ),
        (
            "an sshd address of every interface",
            check(ListenAddress::try_from("::".to_owned()).map(drop)),
            Some(r#"address "::" must be one specific address, not 0.0.0.0 or ::"#),
        ),
        (
            "an sshd address IPv4-mapped",
            check(ListenAddress::try_from("::ffff:192.0.2.1".to_owned()).map(drop)),
            Some(
                r#"address "::ffff:192.0.2.1" must not be an IPv4-mapped IPv6 address: give the IPv4 address"#,
            ),
        ),
        (
            "an sshd address in IPv6",
            check(ListenAddress::try_from("2001:db8::1".to_owned()).map(drop)),
            None,
        ),
        (
            "an sshd address in IPv4",
            check(ListenAddress::try_from("192.0.2.1".to_owned()).map(drop)),
            None,
        ),
    ];

    for (case, refused, expected) in cases {
        assert_eq!(refused.as_deref(), expected, "{case}");
    }
}
