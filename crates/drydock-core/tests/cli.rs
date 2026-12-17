//! The command-line parser, as the two programs call it.

use drydock_core::cli::{Parsed, Spec, parse};

const SPEC: Spec = Spec {
    flags: &["dry-run", "yes"],
    valued: &["stage"],
    positionals: 1..=2,
};

fn parsed(args: &[&str]) -> Parsed {
    parse(&SPEC, args.iter().map(|a| a.to_string())).unwrap()
}

fn strings(parsed: &Parsed) -> Vec<&str> {
    parsed.positionals.iter().map(String::as_str).collect()
}

#[test]
fn flags_values_and_positionals_are_separated_in_any_order() {
    let got = parsed(&["--dry-run", "srv-one", "--stage", "/tmp/s", "--yes", "more"]);

    assert_eq!(strings(&got), ["srv-one", "more"]);
    assert_eq!(
        got.flags.iter().copied().collect::<Vec<_>>(),
        ["dry-run", "yes"]
    );
    assert_eq!(got.values["stage"], "/tmp/s");
}

#[test]
fn after_a_bare_double_dash_everything_is_a_positional() {
    let got = parsed(&["--", "--dry-run", "--"]);

    assert_eq!(strings(&got), ["--dry-run", "--"]);
    assert!(got.flags.is_empty());
}

#[test]
fn a_value_that_looks_like_a_flag_is_the_value() {
    let got = parsed(&["srv-one", "--stage", "--yes"]);

    assert_eq!(got.values["stage"], "--yes");
    assert!(got.flags.is_empty());
}

#[test]
fn a_bad_command_line_is_a_usage_error() {
    let rows: [(&str, &[&str]); 6] = [
        ("an unknown flag", &["srv-one", "--force"]),
        ("a flag that needs a value, last", &["srv-one", "--stage"]),
        ("a repeated flag", &["srv-one", "--yes", "--yes"]),
        (
            "a repeated valued flag",
            &["srv-one", "--stage", "a", "--stage", "b"],
        ),
        ("too few positionals", &["--yes"]),
        ("too many positionals", &["a", "b", "c"]),
    ];
    for (case, args) in rows {
        let error = parse(&SPEC, args.iter().map(|a| a.to_string())).unwrap_err();

        assert_eq!(error.code, 2, "{case}");
    }
}
