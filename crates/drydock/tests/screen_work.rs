//! The plan and run workers of the new-server screen, over the engine's stand-ins and the vault
//! stand-in: what they send the screen when the plan can be made and when it cannot, and how a
//! run ends.

mod common;
mod engine_rig;
mod screen_rig;
mod support;

use std::cell::Cell;

use drydock::engine::event::Event;
use drydock::engine::plan::Plan;
use drydock::screen::{Home, Msg, plan_action, run_action};
use drydock::store::Store;
use drydock_core::error::Result;
use engine_rig::volume::{new_data, with_orchard};
use engine_rig::{NEW_DONE as DONE, World, orchard, story};
use screen_rig::CountingStore;

fn planned(world: &World) -> Vec<Msg> {
    let mut sent = Vec::new();
    plan_action(&world.engine(), &orchard(), &mut |msg| sent.push(msg));
    sent
}

// What a run sent: each event as it happened, and the `Ran` that must have come once and last.
fn run(
    world: &World,
    store: &dyn Store,
    plan: &Plan,
    asked_to_stop_at: Option<usize>,
) -> (Vec<Event>, Result<Home>) {
    let asked = Cell::new(false);
    let mut sent = Vec::new();
    run_action(
        &world.engine(),
        store,
        "drydock",
        &orchard(),
        plan,
        &|| asked.get(),
        &mut |msg| {
            if let Msg::Progress(Event::StepStarted { step }) = &msg {
                asked.set(asked.get() || Some(*step) == asked_to_stop_at);
            }
            sent.push(msg);
        },
    );
    let Some(Msg::Ran(ran)) = sent.pop() else {
        panic!("the last message of a run is not its end");
    };
    let events = sent
        .into_iter()
        .map(|msg| match msg {
            Msg::Progress(event) => event,
            _ => panic!("a message other than an event came before the end of the run"),
        })
        .collect();
    (events, ran)
}

#[test]
fn a_plan_that_can_be_made_is_sent_once_as_the_engines_plan_at_the_engines_cost_in_op_calls() {
    let world = World::over_vault();
    let before = world.op_calls();

    let sent = planned(&world);
    let new_server_calls = world.op_calls() - before;

    let [Msg::ServerPlanned(Ok(plan))] = &sent[..] else {
        panic!("expected one plan, got {} messages", sent.len());
    };
    assert_eq!(plan, &world.engine().plan(&orchard()).unwrap());
    world.go_half_way();
    let before = world.op_calls();
    planned(&world);
    // The state is fetched only of a server the store holds.
    assert_eq!((new_server_calls, world.op_calls() - before), (2, 3));
}

#[test]
fn a_plan_the_engine_refuses_is_sent_once_as_its_error() {
    let world = World::in_memory();
    let _held = world.workdir.lock().unwrap();

    let sent = planned(&world);

    let [Msg::ServerPlanned(Err(refused))] = &sent[..] else {
        panic!("expected one refusal, got {} messages", sent.len());
    };
    assert!(
        refused.message.contains("another drydock is working"),
        "{}",
        refused.message
    );
}

#[test]
fn a_plan_over_a_made_server_is_sent_as_the_engines_refusal_of_it() {
    let world = World::in_memory();
    world.go(&|| false);

    let sent = planned(&world);

    let [Msg::ServerPlanned(Err(refused))] = &sent[..] else {
        panic!("expected one refusal, got {} messages", sent.len());
    };
    let engines = world.engine().plan(&orchard()).unwrap_err();
    assert!(
        engines.message.contains("already exists"),
        "{}",
        engines.message
    );
    assert_eq!(refused.message, engines.message);
}

#[test]
fn a_run_sends_each_event_in_order_and_then_the_home_read_back_from_the_store() {
    let world = World::over_vault();
    let plan = world.engine().plan(&orchard()).unwrap();
    let before = world.op_calls();

    let (events, ran) = run(&world, world.store(), &plan, None);
    // The run's six calls and the two of the read back.
    let calls = world.op_calls() - before;

    let home = ran.unwrap();
    let row = world.row().unwrap().record;
    assert_eq!(story(&events), DONE);
    assert_eq!(calls, 8);
    assert_eq!(home.vault, "drydock");
    assert_eq!(home.note, None);
    let [server] = &home.servers[..] else {
        panic!("expected one server, got {}", home.servers.len());
    };
    assert_eq!(server.name, "orchard");
    assert_eq!(
        server.address,
        format!("region {}, size {}", row.region, row.size)
    );
}

#[test]
fn a_stopped_run_is_still_followed_by_the_home_read_after_it() {
    let world = World::in_memory();
    let plan = world.engine().plan(&orchard()).unwrap();

    let (events, ran) = run(&world, world.store(), &plan, Some(0));

    assert_eq!(story(&events), "start 0, done 0, start 5, done 5, Stopped");
    assert_eq!(ran.unwrap().servers.len(), 1);
}

#[test]
fn a_plan_that_differs_from_what_would_be_done_ends_the_run_with_the_engines_error_and_no_read() {
    let world = World::in_memory();
    let (refused, _) = world.run_a_changed_plan();
    let mut plan = world.engine().plan(&orchard()).unwrap();
    plan.steps[0].target.push_str(" and more");
    let store = CountingStore::over(world.store());

    let (events, ran) = run(&world, &store, &plan, None);

    assert_eq!(events, [Event::Preparing]);
    assert_eq!(ran.err().unwrap().message, refused.message);
    assert_eq!(store.calls(), Vec::<&str>::new());
}

#[test]
fn a_run_that_ended_well_but_whose_read_back_fails_ends_in_that_error_after_every_event() {
    let world = World::in_memory();
    let plan = world.engine().plan(&orchard()).unwrap();
    let store = CountingStore::over(world.store()).failing_loads_after(0);

    let (events, ran) = run(&world, &store, &plan, None);

    assert_eq!(story(&events), DONE);
    assert_eq!(ran.err().unwrap().message, "boom");
}

#[test]
fn the_plan_of_a_volume_is_the_one_its_command_makes_and_is_sent_once() {
    let world = with_orchard();
    let mut sent = Vec::new();

    plan_action(&world.engine(), &new_data(40), &mut |msg| sent.push(msg));

    let wanted = world.engine().plan_volume(&new_data(40)).unwrap();
    assert!(matches!(sent.as_slice(), [Msg::ServerPlanned(Ok(plan))] if *plan == wanted));
}
