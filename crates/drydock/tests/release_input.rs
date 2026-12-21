//! The rule for the hashes a release build carries: both or neither, 64 lowercase hex digits.

use drydock::release_input::parse;

type Row<'a> = (
    &'a str,
    Option<&'a str>,
    Option<&'a str>,
    Result<Option<(String, String)>, String>,
);

#[test]
fn both_hashes_make_a_release_neither_makes_none_and_any_other_state_names_the_variable() {
    let (a, b) = ("a".repeat(64), "b".repeat(64));
    let rows: [Row; 7] = [
        ("neither is set", None, None, Ok(None)),
        ("both are empty", Some(""), Some(""), Ok(None)),
        (
            "both are set",
            Some(&a),
            Some(&b),
            Ok(Some((a.clone(), b.clone()))),
        ),
        (
            "only x86_64 is set",
            Some(&a),
            None,
            Err(
                "DRYDOCK_SERVER_SHA256_AARCH64 is not set: set both server hashes or neither"
                    .into(),
            ),
        ),
        (
            "only aarch64 is set",
            None,
            Some(&b),
            Err(
                "DRYDOCK_SERVER_SHA256_X86_64 is not set: set both server hashes or neither".into(),
            ),
        ),
        (
            "x86_64 is too short",
            Some(&a[..63]),
            Some(&b),
            Err("DRYDOCK_SERVER_SHA256_X86_64 is not 64 lowercase hex digits".into()),
        ),
        (
            "aarch64 is in capitals",
            Some(&a),
            Some(&"B".repeat(64)),
            Err("DRYDOCK_SERVER_SHA256_AARCH64 is not 64 lowercase hex digits".into()),
        ),
    ];

    for (case, x86_64, aarch64, expected) in rows {
        assert_eq!(parse(x86_64, aarch64), expected, "{case}");
    }
}
