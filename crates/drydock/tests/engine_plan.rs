//! What `server new` shows before it does anything: the plan, what reading it costs and holds,
//! and who may ask for it. Stand-ins for `tofu`, `ssh` and `curl`; no account is read.

mod common;
mod engine_rig;
mod support;

use drydock::engine::plan::{Account, Plan, Step, Verb};
use engine_rig::{ONE_CHANGE, World, orchard};

fn step(account: Account, verb: Verb, target: &str, undo: Option<&str>) -> Step {
    Step {
        account,
        verb,
        target: target.to_owned(),
        undo: undo.map(str::to_owned),
        server: None,
        footnote: None,
    }
}

#[test]
fn a_plan_of_a_new_server_creates_it_waits_for_it_logs_in_installs_the_program_and_records_it() {
    let world = World::in_memory();
    let engine = world.engine();

    let plan = engine.plan(&orchard()).unwrap();
    let again = engine.plan(&orchard()).unwrap();

    let expected = Plan {
        title: "New server orchard (sgp, vc2-1c-2gb)".to_owned(),
        steps: vec![
            step(
                Account::Vultr,
                Verb::Create,
                "server: orchard (add 2, change 0, destroy 0)",
                Some("drydock server destroy orchard"),
            ),
            step(
                Account::Tailscale,
                Verb::Wait,
                "orchard joins tailnet",
                None,
            ),
            step(Account::Server, Verb::Check, "admin login", None),
            step(Account::Server, Verb::Install, "drydock-server", None),
            step(
                Account::Server,
                Verb::Install,
                "toolchain: base, private · versions from 17 Dec",
                None,
            ),
            step(Account::OnePassword, Verb::Record, "server: orchard", None),
        ],
    };
    assert_eq!(plan, expected);
    assert_eq!(
        again, plan,
        "a second plan, which only works with nothing held"
    );
}

#[test]
fn a_plan_changes_nothing_and_holds_nothing() {
    let world = World::in_memory();

    world.engine().plan(&orchard()).unwrap();

    assert!(world.workdir.lock().is_ok(), "the lock is free again");
    assert_eq!(world.applies(), 0);
    assert!(world.row().is_none(), "the store holds no row");
}

#[test]
fn a_plan_of_a_server_the_store_holds_reads_the_vault_in_three_calls_one_of_them_for_its_state() {
    let world = World::over_vault();
    world.go_half_way();
    let before = world.op_calls();

    world.engine().plan(&orchard()).unwrap();

    assert_eq!(world.op_calls() - before, 3);
}

#[test]
fn a_server_the_store_holds_is_changed_and_not_undone_by_destroying_it() {
    let world = World::in_memory();
    world.go_half_way();
    world.set("plan-summary", ONE_CHANGE);

    let plan = world.engine().plan(&orchard()).unwrap();

    assert_eq!(
        plan.steps[0],
        step(
            Account::Vultr,
            Verb::Change,
            "server: orchard (add 0, change 1, destroy 0)",
            None
        )
    );
}

#[test]
fn another_drydock_holding_the_lock_refuses_a_plan() {
    let world = World::in_memory();
    let _held = world.workdir.lock().unwrap();

    let refused = world.engine().plan(&orchard()).unwrap_err();

    assert!(
        refused.message.contains("another drydock is working"),
        "{}",
        refused.message
    );
}

#[test]
fn another_drydock_holding_the_lock_refuses_a_run_that_has_done_no_step() {
    let world = World::in_memory();
    let engine = world.engine();
    let plan = engine.plan(&orchard()).unwrap();
    let _held = world.workdir.lock().unwrap();
    let mut events = Vec::new();

    let refused = engine
        .run(&orchard(), &plan, &mut |e| events.push(e), &|| false)
        .unwrap_err();

    assert!(
        refused.message.contains("another drydock is working"),
        "{}",
        refused.message
    );
    assert_eq!(events, [drydock::engine::event::Event::Preparing]);
    assert_eq!(world.applies(), 0);
}
