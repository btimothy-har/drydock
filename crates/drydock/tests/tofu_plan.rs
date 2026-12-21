//! What a plan says back about the objects of the addresses: each object it creates, changes or
//! deletes, and each one found changed outside drydock. A stand-in `tofu` answers what the test
//! scripted.

mod common;
mod tofu_rig;

use drydock::tofu::Mode;
use tofu_rig::{SUMMARY_LINE, change, drifted, planned, world};

#[test]
fn a_plan_lists_each_object_it_creates_changes_or_deletes_and_each_one_found_changed_outside() {
    let world = world();
    let out = format!(
        "{}\n{}\n{}\n{}\n{}\n{}\n{SUMMARY_LINE}\n",
        planned("tailscale_service.private[\"tally\"]", "create"),
        change(
            "planned_change",
            "data.cloudflare_zone.public[\"example.test\"]",
            "read"
        ),
        planned("tailscale_tailnet_key.join", "noop"),
        planned("vultr_instance.server", "update"),
        drifted("tailscale_service.private[\"wiki\"]", "update"),
        drifted("vultr_instance.server", "delete"),
    );
    world.reply("last", &out, "", 0);

    let summary = world.tofu("").plan(Mode::Apply).unwrap();

    let seen = |list: &[drydock::tofu::address::Resource]| {
        list.iter()
            .map(|r| format!("{} {:?}", r.addr, r.action))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        seen(&summary.resources),
        [
            "tailscale_service.private[\"tally\"] Create",
            "vultr_instance.server Update"
        ]
    );
    assert_eq!(
        seen(&summary.drift),
        [
            "tailscale_service.private[\"wiki\"] Update",
            "vultr_instance.server Delete"
        ]
    );
    assert_eq!((summary.add, summary.change), (1, 1));
}
