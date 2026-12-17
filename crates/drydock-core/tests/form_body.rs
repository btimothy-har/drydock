//! A form body of secrets: what reaches a program on standard input as `name=value&…`.

mod common;

use common::Standins;
use drydock_core::process::Secret;

fn secret(text: &str) -> Secret {
    Secret::text(text.to_owned()).unwrap()
}

// The text of a secret, through a private file: the only way out of a `Secret`.
fn revealed(secret: &Secret) -> String {
    let standins = Standins::new();
    let path = standins.dir.join("revealed");
    secret.write_private(&path).unwrap();
    std::fs::read_to_string(path).unwrap()
}

#[test]
fn the_fields_are_joined_as_name_equals_value_with_ampersands() {
    let body = Secret::form_body(&[
        ("client_id", &secret("ts.id-1_x")),
        ("grant", &secret("A9")),
    ]);

    assert_eq!(revealed(&body.unwrap()), "client_id=ts.id-1_x&grant=A9");
}

#[test]
fn a_value_that_needs_encoding_is_refused_and_never_repeated() {
    for value in ["a b", "a&b", "a=b", "a+b", "a/b", "a%b", "ä"] {
        let error = Secret::form_body(&[("x", &secret(value))]).unwrap_err();

        assert_eq!(error.code, 1, "{value}");
        assert!(!error.message.contains(value), "{value}: {error}");
    }
}
