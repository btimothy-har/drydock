//! A replace of the machine of a server that holds a volume: the release on the server, the new
//! machine, the wait for Vultr to free the volume and its attach to the new machine before the
//! join, and the mount after the install; and what finishes each run that ends part way.
//! Over the stand-ins of `server new` and of the volume's stack; the store is in memory.

mod common;
mod engine_rig;
mod support;

use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::{Account, Verb};
use engine_rig::volume::{attach_data_to, new_data, with_orchard};
use engine_rig::{REPLACE_MACHINE, Ran, World, story, what_failed};

/// orchard holding the volume `data` on `inst-orchard`.
fn holding_data() -> World {
    let world = with_orchard().tailscale_removes_devices();
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();
    // The attach's own mount: the tests count only the ones their runs send.
    world.unset("server-requests");
    world.set("attached-at-vultr", "");
    world
}

/// orchard holding `data`, its machine to be replaced by `inst-new`, which joins the tailnet as
/// n2; Vultr shows the volume free once the old machine is gone.
fn replacing() -> World {
    const JOINED_AS_N2: &str =
        r#"{"devices":[{"nodeId":"n2","hostname":"orchard","tags":["tag:drydock-server"]}]}"#;
    let world = holding_data();
    world.set("plan-summary", REPLACE_MACHINE);
    world.set("devices-after-removal", JOINED_AS_N2);
    world.set("instance-id", "inst-new");
    world
}

fn instance_of_data(world: &World) -> Option<String> {
    let record = world.data_row().unwrap().record;
    record.instance.map(|i| i.as_str().to_owned())
}

fn rows(ran: &Ran) -> Vec<(Account, Verb, &str)> {
    ran.plan
        .steps
        .iter()
        .map(|s| (s.account, s.verb, s.target.as_str()))
        .collect()
}

fn notes(ran: &Ran) -> Vec<&str> {
    ran.events
        .iter()
        .filter_map(|e| match e {
            Event::Note { message } => Some(message.as_str()),
            _ => None,
        })
        .collect()
}

// The requests the server's apply was sent, each a mount of `data` here.
fn mounts(world: &World) -> usize {
    let sent = world.recorded("server-requests");
    sent.lines().filter(|l| l.contains("\"data\"")).count()
}

#[test]
fn a_replace_attaches_the_volume_to_the_new_machine_before_the_join_and_mounts_it() {
    let world = replacing();

    let ran = world.go(&|| false);

    assert_eq!(
        rows(&ran),
        [
            (Account::Server, Verb::Release, "volume: data"),
            (
                Account::Vultr,
                Verb::Replace,
                "server: orchard (add 1, change 0, destroy 1)"
            ),
            (Account::Vultr, Verb::Wait, "volume: data to be free"),
            (Account::OnePassword, Verb::Record, "volume: data"),
            (
                Account::Vultr,
                Verb::Change,
                "volume: data (attach to orchard)"
            ),
            (Account::OnePassword, Verb::Record, "volume: data"),
            (Account::Tailscale, Verb::Wait, "orchard joins tailnet"),
            (Account::Server, Verb::Check, "admin login"),
            (Account::Server, Verb::Install, "drydock-server"),
            (Account::Server, Verb::Mount, "volume: data"),
            (
                Account::Server,
                Verb::Install,
                "toolchain: base, private · versions from 17 Dec"
            ),
            (Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert_eq!(instance_of_data(&world).as_deref(), Some("inst-new"));
    assert!(world.recorded("calls").contains("ssh storage-release"));
    assert_eq!(mounts(&world), 1);
    assert!(
        !notes(&ran).iter().any(|n| n.starts_with("Kept: volume")),
        "the volume is attached again, not kept free"
    );
}

// L2: a replace that failed after its attach is finished by its rerun, which mounts the volume.
#[test]
fn a_replace_whose_install_failed_is_finished_by_its_rerun_with_the_volume_mounted() {
    let world = replacing();
    world.set("apply-settles", "");
    world.set("build-fails", "cc: out of memory");
    world.unset("built");
    let failed = world.go(&|| false);
    world.unset("build-fails");

    let rerun = world.go(&|| false);

    assert_eq!(failed.ending, Ending::Failed);
    assert_eq!(instance_of_data(&world).as_deref(), Some("inst-new"));
    assert_eq!(rerun.ending, Ending::Done, "{}", story(&rerun.events));
    assert!(rows(&rerun).contains(&(Account::Server, Verb::Mount, "volume: data")));
    assert_eq!(mounts(&world), 1, "the failed run never reached its mount");
}

// L2: a replace that ended before its attach attaches nothing and says so, its rerun says it
// again (the server's record keeps the volume it was seen with), and storage attach then puts
// the volume on the new machine.
#[test]
fn a_replace_that_ended_before_its_attach_is_finished_by_storage_attach() {
    type Setup = fn(&World);
    // (how the replace ends, what it says, the instance the item is left on)
    let rows: [(&str, Setup, &str, Option<&str>); 2] = [
        (
            "the wait gives up",
            |w| w.set("attached-at-vultr", "inst-orchard"),
            "volume data is still attached to the old instance: run storage attach data orchard later",
            Some("inst-orchard"),
        ),
        (
            "a stop answered after the wait's record",
            |_| {},
            "volume data is not attached to the new machine of orchard: storage attach data orchard puts it on",
            None,
        ),
    ];
    let stray = "volume data was on an earlier machine of orchard and is not attached to this one: storage attach data orchard puts it back";
    for (case, setup, said, left_on) in rows {
        let world = replacing();
        world.set("apply-settles", "");
        setup(&world);
        let recorded_free = || world.data_row().unwrap().record.instance.is_none();
        let ended = world.go(&recorded_free);
        let attach = ended.plan.steps.iter().position(|s| s.verb == Verb::Change);
        let attach_started = ended
            .events
            .iter()
            .any(|e| matches!(e, Event::StepStarted { step } if Some(*step) == attach));
        let after_end = (instance_of_data(&world), attach_started);
        world.set("attached-at-vultr", "");

        let rerun = world.go(&|| false);
        let attached = world.volume(&attach_data_to("orchard")).unwrap();

        let told = format!("{} {}", what_failed(&ended.events), notes(&ended).join(" "));
        assert!(told.contains(said), "{case}: {told}");
        assert_eq!(
            after_end,
            (left_on.map(str::to_owned), false),
            "{case}: the attach never started"
        );
        assert_eq!(rerun.ending, Ending::Done, "{case}");
        assert!(notes(&rerun).contains(&stray), "{case}");
        assert_eq!(attached.ending, Ending::Done, "{case}");
        assert_eq!(
            instance_of_data(&world).as_deref(),
            Some("inst-new"),
            "{case}"
        );
    }
}

// The volume was deleted in Vultr's console before the replace: nothing is attached, the attach
// and the mount have nothing to do, and the server's own rows finish.
#[test]
fn a_replace_whose_wait_finds_vultr_no_longer_lists_the_volume_attaches_and_mounts_nothing() {
    let world = replacing();
    world.set("vultr-lost-it", "");
    let applies = world.volume_applies();

    let ran = world.go(&|| false);

    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    let every: Vec<usize> = (0..ran.plan.steps.len()).collect();
    assert_eq!(steps_done(&ran), every, "{}", story(&ran.events));
    let about_data: Vec<_> = notes(&ran)
        .into_iter()
        .filter(|n| n.contains("volume data"))
        .collect();
    assert_eq!(
        about_data,
        ["Vultr no longer has volume data: its item in 1Password is stale, and was left as it was"]
    );
    assert_eq!(world.volume_applies(), applies, "nothing was attached");
    assert_eq!(mounts(&world), 0, "no mount for a volume that is not there");
    assert_eq!(instance_of_data(&world).as_deref(), Some("inst-orchard"));
}

// A stop answered after the wait found the volume gone ends the replace there: the attach rows
// are not shown done.
#[test]
fn a_replace_stopped_after_its_wait_found_the_volume_gone_shows_no_attach_row_done() {
    let world = replacing();
    world.set("vultr-lost-it", "");
    let refreshes = || {
        world
            .recorded("volume-calls")
            .matches("-refresh-only")
            .count()
    };
    let before = refreshes();

    let ran = world.go(&|| refreshes() > before);

    assert_eq!(ran.ending, Ending::Stopped, "{}", story(&ran.events));
    let row = |verb| ran.plan.steps.iter().position(|s| s.verb == verb).unwrap();
    let done = steps_done(&ran);
    assert!(done.contains(&row(Verb::Wait)), "{}", story(&ran.events));
    assert!(!done.contains(&row(Verb::Change)), "{}", story(&ran.events));
}

fn steps_done(ran: &Ran) -> Vec<usize> {
    let mut done: Vec<usize> = ran
        .events
        .iter()
        .filter_map(|e| match e {
            Event::StepDone { step } => Some(*step),
            _ => None,
        })
        .collect();
    done.sort();
    done
}

#[test]
fn a_replace_whose_machine_apply_fails_says_where_the_volume_is() {
    type Setup = fn(&World);
    // (what the failed apply did, what the failure ends with)
    let rows: [(&str, Setup, &str); 2] = [
        (
            "the old machine is untouched",
            |w| w.set("apply-writes-nothing", ""),
            "; the apps stay stopped and /data unmounted until the next apply",
        ),
        (
            "the old machine is gone",
            |_| {},
            "; the old machine is gone: once orchard is up, storage attach data orchard puts the volume on it",
        ),
    ];
    for (case, setup, ending) in rows {
        let world = replacing();
        world.set("apply-fails", "quota exceeded");
        setup(&world);

        let ran = world.go(&|| false);

        let said = what_failed(&ran.events);
        assert!(said.ends_with(ending), "{case}: {said}");
    }
}

#[test]
fn a_mount_the_server_does_not_report_fails_its_row() {
    let world = replacing();
    world.set(
        "server-says",
        r#"{"version":1,"steps":[],"notes":[],"failed":null}"#,
    );

    let ran = world.go(&|| false);

    assert_eq!(
        what_failed(&ran.events),
        "orchard did not say volume data is mounted: its answer has no storage-mount step"
    );
    assert_eq!(instance_of_data(&world).as_deref(), Some("inst-new"));
}

// A `server new` that keeps the machine neither releases nor waits for the volume: it mounts it
// after the install, which the server answers as unchanged when it is.
#[test]
fn a_server_new_that_keeps_the_machine_only_mounts_its_volume() {
    let world = holding_data();
    let volume_calls = world.recorded("volume-calls");

    let ran = world.go(&|| false);

    assert_eq!(
        rows(&ran),
        [
            (Account::Tailscale, Verb::Wait, "orchard joins tailnet"),
            (Account::Server, Verb::Check, "admin login (host key known)"),
            (Account::Server, Verb::Install, "drydock-server"),
            (Account::Server, Verb::Mount, "volume: data"),
            (
                Account::Server,
                Verb::Install,
                "toolchain: base, private · versions from 17 Dec (left as it is if the server holds one: drydock toolchain orchard changes it)",
            ),
            (Account::OnePassword, Verb::Record, "server: orchard"),
        ]
    );
    assert_eq!(ran.ending, Ending::Done, "{}", story(&ran.events));
    assert!(!world.recorded("calls").contains("storage-release"));
    assert_eq!(world.recorded("volume-calls"), volume_calls);
}
