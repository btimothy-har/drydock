//! An app action changes the record, the server and, for an add, its own addresses and nothing of
//! the machine: it leaves no folder for the server under the work folder, planned, run or failed.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, SERVICE_TALLY, remove_tally, tally};

struct Doing {
    given: &'static str,
    act: fn(&Apps),
}

#[test]
fn an_app_action_leaves_no_folder_for_the_server_whether_planned_run_or_failed() {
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
        Doing {
            given: "a purge is planned and runs",
            act: |apps| {
                apps.add(&tally());
                apps.plan(&remove_tally(true)).0.unwrap();
                apps.add(&remove_tally(true));
            },
        },
    ];
    for Doing { given, act } in rows {
        let apps = Apps::new();
        apps.finds(&[(SERVICE_TALLY, "create")]);

        act(&apps);

        assert!(!apps.world.server_folder_exists(), "{given}");
    }
}
