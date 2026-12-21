//! What an app action says to a person, in its plans, its notes, its failures and its refusals,
//! names no command drydock lacks.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use app_rig::{Apps, Fault, KEY_TITLE, LEFT_ALONE, add, app, held_app, remove_tally, tally};
use drydock::engine::event::Event;

// The commands drydock has that a text may name.
const COMMANDS: [&[&str]; 1] = [&["server", "new"]];

struct Scenario {
    world: fn() -> Apps,
    action: fn() -> drydock::engine::Action,
}

fn scenario(world: fn() -> Apps, action: fn() -> drydock::engine::Action) -> Scenario {
    Scenario { world, action }
}

// A command is named by every `drydock` followed by a word, but the settings message, which
// says "set drydock up" as prose.
fn commands_named(text: &str) -> Vec<Vec<&str>> {
    let words: Vec<&str> = text.split_whitespace().collect();
    (0..words.len())
        .filter(|&at| words[at] == "drydock" && words.get(at + 1).is_some_and(|next| *next != "up"))
        .map(|at| words[at + 1..].iter().take(2).copied().collect())
        .collect()
}

// Every text of the plan an action shows and of what its run tells, or of the refusal of its plan.
fn texts_of(scenario: &Scenario) -> Vec<String> {
    let apps = (scenario.world)();
    let action = (scenario.action)();
    let mut texts = Vec::new();
    if let Err(refused) = apps.plan(&action).0 {
        return vec![refused.message];
    }
    let went = apps.add(&action);
    texts.push(went.plan.title.clone());
    for step in &went.plan.steps {
        texts.push(step.target.clone());
        texts.extend(step.undo.clone());
    }
    for event in &went.events {
        match event {
            Event::Note { message } | Event::StepFailed { message, .. } => {
                texts.push(message.clone());
            }
            Event::Output { line, .. } => texts.push(line.clone()),
            _ => {}
        }
    }
    texts.extend(went.ended.err().map(|error| error.message));
    texts
}

fn held_other(port: u32, private: &str) -> Apps {
    Apps::holding(|record| {
        record
            .apps
            .insert(app("other"), held_app(port, Some(private), false));
    })
}

#[test]
fn what_an_app_action_says_names_no_command_drydock_lacks() {
    let scenarios = [
        scenario(Apps::new, tally),
        scenario(
            || {
                let apps = Apps::new();
                apps.server_never_ran();
                apps.apply_says(r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created"}],"notes":["baseline made"],"failed":null}"#);
                apps
            },
            tally,
        ),
        scenario(
            || {
                let apps = Apps::new();
                apps.server_holds_another_build();
                apps
            },
            tally,
        ),
        scenario(
            || {
                let apps = Apps::new();
                apps.apply_fails_at("user");
                apps
            },
            tally,
        ),
        scenario(
            || {
                let apps = Apps::new();
                apps.world.put_item(KEY_TITLE, "drydock");
                apps
            },
            tally,
        ),
        scenario(
            || {
                let apps = Apps::new();
                apps.server_says(r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"user","app":"tally","message":"no uid left"}}"#);
                apps
            },
            tally,
        ),
        scenario(
            || {
                Apps::holding(|record| {
                    record
                        .apps
                        .insert(app("tally"), held_app(18081, Some("tally"), false));
                })
            },
            tally,
        ),
        scenario(|| held_other(18080, "other"), tally),
        scenario(|| held_other(18081, "tally"), tally),
        scenario(|| Apps::new().without_op(), tally),
        scenario(|| Apps::holding(|record| record.host_key = None), tally),
        scenario(
            || {
                let apps = Apps::new();
                apps.world
                    .by_hand(&["item", "delete", "settings", "--vault", "drydock"]);
                apps
            },
            tally,
        ),
        scenario(Apps::new, || add("tally", Some(18080), None, None)),
        scenario(Apps::added, || remove_tally(false)),
        scenario(
            || {
                let apps = Apps::added();
                apps.world.set("purge-says", LEFT_ALONE);
                apps
            },
            || remove_tally(true),
        ),
        scenario(
            || {
                let apps = Apps::added();
                apps.server_never_ran();
                apps
            },
            || remove_tally(true),
        ),
        scenario(
            || {
                let apps = Apps::added();
                apps.ssh_call_fails("purge", 1, "boom");
                apps
            },
            || remove_tally(true),
        ),
        scenario(
            || {
                let apps = Apps::added();
                apps.fails(Fault::KeyItemDelete);
                apps
            },
            || remove_tally(true),
        ),
        scenario(Apps::holding_only_the_key_item, || remove_tally(true)),
        scenario(Apps::new, || remove_tally(false)),
        scenario(Apps::new, || remove_tally(true)),
        scenario(|| Apps::added().without_op(), || remove_tally(true)),
    ];

    let texts: Vec<String> = scenarios.iter().flat_map(texts_of).collect();

    for expected in [
        "remove app tally from orchard, then purge its account and home",
        "run drydock server new orchard first",
        "Remove app tally from orchard",
        "Finish removing app tally",
        "left alone: app-tally",
        "tally is not on orchard",
        "Next: you deploy as user app-tally",
    ] {
        assert!(
            texts.iter().any(|text| text.contains(expected)),
            "{expected}"
        );
    }
    let named: Vec<Vec<&str>> = texts.iter().flat_map(|text| commands_named(text)).collect();
    assert!(
        named
            .iter()
            .all(|command| COMMANDS.contains(&command.as_slice())),
        "{named:?}"
    );
}
