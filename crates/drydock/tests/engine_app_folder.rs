//! An add changes the record and the server and nothing of the machine: it makes no folder for
//! the server under the work folder and never runs OpenTofu.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, tally};

struct Doing {
    given: &'static str,
    act: fn(&Apps),
}

#[test]
fn an_add_makes_no_folder_for_the_server_and_runs_no_tofu() {
    let rows = [
        Doing {
            given: "it is planned",
            act: |apps| {
                apps.plan(&tally()).0.unwrap();
            },
        },
        Doing {
            given: "it runs to its end",
            act: |apps| {
                apps.add(&tally()).ending();
            },
        },
        Doing {
            given: "it fails",
            act: |apps| {
                apps.apply_fails_at("user");
                apps.add(&tally()).ending();
            },
        },
    ];
    for Doing { given, act } in rows {
        let apps = Apps::new();

        act(&apps);

        assert!(!apps.world.server_folder_exists(), "{given}");
        assert_eq!(apps.world.recorded("tofu-args"), "", "{given}");
    }
}
