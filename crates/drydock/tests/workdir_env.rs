//! Where drydock keeps its state on this machine: `$XDG_STATE_HOME/drydock`, else
//! `$HOME/.local/state/drydock`.

use drydock::workdir::Workdir;

const UNSET: &str =
    "drydock cannot tell where to keep its state: set XDG_STATE_HOME or HOME to an absolute path";

// (case, XDG_STATE_HOME, HOME, the folder or the error)
type Case = (
    &'static str,
    Option<&'static str>,
    Option<&'static str>,
    Result<&'static str, &'static str>,
);

#[test]
fn the_state_folder_is_under_xdg_state_home_else_under_home_and_a_relative_or_empty_value_is_unset()
{
    let rows: [Case; 8] = [
        (
            "both set",
            Some("/state"),
            Some("/home/orchard"),
            Ok("/state/drydock"),
        ),
        (
            "only XDG_STATE_HOME",
            Some("/state"),
            None,
            Ok("/state/drydock"),
        ),
        (
            "only HOME",
            None,
            Some("/home/orchard"),
            Ok("/home/orchard/.local/state/drydock"),
        ),
        (
            "a relative XDG_STATE_HOME",
            Some("state"),
            Some("/home/orchard"),
            Ok("/home/orchard/.local/state/drydock"),
        ),
        (
            "an empty XDG_STATE_HOME",
            Some(""),
            Some("/home/orchard"),
            Ok("/home/orchard/.local/state/drydock"),
        ),
        ("a relative HOME", None, Some("orchard"), Err(UNSET)),
        ("neither", None, None, Err(UNSET)),
        ("both unusable", Some("state"), Some(""), Err(UNSET)),
    ];
    for (case, xdg, home, want) in rows {
        let found = Workdir::from_lookup(|name| {
            match name {
                "XDG_STATE_HOME" => xdg,
                "HOME" => home,
                _ => None,
            }
            .map(Into::into)
        });

        assert_eq!(
            found.map_err(|e| e.message),
            want.map(Workdir::new).map_err(str::to_owned),
            "{case}"
        );
    }
}
