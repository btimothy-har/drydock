//! What running an add does and tells: the order of its effects, its events and notes, and
//! how a server that fails or has no build ends it. Over the stand-in vault and a stand-in
//! `ssh` that is a server.

mod app_rig;
mod common;
mod engine_rig;
mod support;

use std::cell::RefCell;

use app_rig::{Apps, Entry, Fault, Leaves, User, add, held_app, notes, stop_from, story, tally};
use drydock::engine::event::{Ending, Event};
use drydock::model::App;
use engine_rig::what_failed;

const DONE: &str = "prepare, start 0, done 0, start 1, done 1, start 2, done 2, start 3, done 3, start 4, done 4, Done";

const NEXT: &str =
    "To deploy: ssh app-tally@orchard   key: 1Password item \"login key orchard tally\"";

const SAYS_USER_ONLY: &str = r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created"}],"notes":[],"failed":null}"#;

#[test]
fn an_add_stores_its_entry_then_makes_its_key_then_has_the_server_do_its_part() {
    let apps = Apps::new();

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done);
    assert_eq!(story(&went.events), DONE);
    // The load, the login and the server's plan come first; then the entry without its key, the
    // lookup of the key item, its creation, the entry with its key, and the apply.
    assert_eq!(
        went.calls,
        [
            "op list",
            "op get",
            "op other",
            "ssh-add",
            "ssh probe",
            "ssh plan",
            "op edit",
            "op get",
            "op create",
            "op edit",
            "ssh probe",
            "ssh apply"
        ]
    );
    assert_eq!(went.op_calls, 7);
    let fields = apps.key_item("fields");
    let public = fields.trim_end().rsplit('\t').next().unwrap();
    assert!(public.starts_with("ssh-ed25519 ") && public.ends_with(" app-tally"));
    assert!(
        apps.key_item("state")
            .starts_with("-----BEGIN OPENSSH PRIVATE KEY-----")
    );
    let keyed = App {
        login_key: Some(public.to_owned().try_into().unwrap()),
        ..held_app(18080, Some("tally"), false)
    };
    assert_eq!(apps.entry(), Some(keyed));
    assert!(apps.sent("apply").contains(public));
    assert_eq!(apps.creates(), 1);
}

#[test]
fn an_add_changes_nothing_of_the_row_but_its_apps() {
    let apps = Apps::holding(|record| {
        record.apps.insert(
            app_rig::app("lantern"),
            held_app(18081, Some("lantern"), true),
        );
    });
    let before = apps.outside_apps();

    assert_eq!(apps.add(&tally()).ending(), Ending::Done);

    assert_eq!(apps.outside_apps(), before);
}

#[test]
fn the_first_step_starts_before_the_entry_is_written() {
    let apps = Apps::new();
    let plan = apps.engine().plan(&tally()).unwrap();
    let held_at_start = RefCell::new(None);

    let mut hear = |event: Event| {
        if event == (Event::StepStarted { step: 0 }) {
            *held_at_start.borrow_mut() = Some(apps.entry());
        }
    };
    apps.engine()
        .run(&tally(), &plan, &mut hear, &|| false)
        .unwrap();

    assert_eq!(held_at_start.into_inner(), Some(None));
    assert!(apps.entry().is_some());
}

#[test]
fn an_entry_that_cannot_be_written_ends_the_add_before_any_key_is_made() {
    let apps = Apps::new();
    apps.fails(Fault::EntryWrite);

    let went = apps.add(&tally());

    assert_eq!(story(&went.events), "prepare, start 0, failed 0");
    let refused = went.ended.unwrap_err();
    assert!(refused.message.contains("boom"), "{}", refused.message);
    assert_eq!(apps.creates(), 0);
    assert_eq!(
        apps.leaves(),
        Leaves {
            entry: Entry::None,
            items: 0,
            user: User::None
        }
    );
}

#[test]
fn an_add_with_no_port_keeps_the_one_it_holds_and_else_takes_the_next_free_one() {
    let apps = Apps::new();
    let first_line = |action| {
        apps.plan(action)
            .0
            .unwrap()
            .title
            .lines()
            .next()
            .unwrap()
            .to_owned()
    };
    let tally = add("tally", None, Some("tally"), None);
    let lantern = add("lantern", None, Some("lantern"), None);

    assert_eq!(
        first_line(&tally),
        "Add app tally to orchard (port 10620, private tally)"
    );
    assert_eq!(apps.add(&tally).ending(), Ending::Done);
    assert_eq!(
        first_line(&tally),
        "Add app tally to orchard (port 10620, private tally)"
    );
    assert_eq!(apps.add(&tally).ending(), Ending::Done);
    assert_eq!(
        first_line(&lantern),
        "Add app lantern to orchard (port 10621, private lantern)"
    );
    assert_eq!(apps.add(&lantern).ending(), Ending::Done);

    let ports: Vec<(String, String)> = apps
        .record()
        .apps
        .iter()
        .map(|(name, app)| (name.to_string(), app.port.to_string()))
        .collect();
    let owned = |name: &str, port: &str| (name.to_owned(), port.to_owned());
    assert_eq!(ports, [owned("lantern", "10621"), owned("tally", "10620")]);
}

struct Told {
    given: &'static str,
    setup: fn(&Apps),
    stop_from: Option<usize>,
}

#[test]
fn only_an_add_that_is_done_says_what_to_do_next_and_as_the_last_thing_before_its_end() {
    let rows = [
        Told {
            given: "it ends done",
            setup: |_| (),
            stop_from: None,
        },
        Told {
            given: "it fails",
            setup: |apps| apps.apply_fails_at("user"),
            stop_from: None,
        },
        Told {
            given: "it is stopped at the second ask",
            setup: |_| (),
            stop_from: Some(1),
        },
    ];
    for Told {
        given,
        setup,
        stop_from: stop_at,
    } in rows
    {
        let apps = Apps::new();
        setup(&apps);
        let stop: Box<dyn Fn() -> bool> = match stop_at {
            Some(ask) => Box::new(stop_from(ask)),
            None => Box::new(|| false),
        };

        let went = apps.go(&tally(), &stop);

        let told = notes(&went.events);
        if went.ending() == Ending::Done {
            assert_eq!(told, [NEXT], "{given}");
            let last_but_one = &went.events[went.events.len() - 2];
            assert_eq!(
                *last_but_one,
                Event::Note {
                    message: NEXT.to_owned()
                },
                "{given}"
            );
        } else {
            assert!(told.is_empty(), "{given}: {told:?}");
        }
    }
}

#[test]
fn a_server_without_the_build_has_its_steps_told_as_notes_once_it_is_done() {
    let apps = Apps::new();
    apps.server_never_ran();
    apps.apply_says(r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created"},{"step":"login","app":"tally","did":"created"}],"notes":["baseline made"],"failed":null}"#);

    let went = apps.add(&tally());

    assert_eq!(went.ending(), Ending::Done);
    let note = |message: &str| Event::Note {
        message: message.to_owned(),
    };
    assert_eq!(
        went.events[..9],
        [
            Event::Preparing,
            Event::StepStarted { step: 0 },
            Event::StepDone { step: 0 },
            Event::StepStarted { step: 1 },
            Event::StepDone { step: 1 },
            Event::Output {
                step: 1,
                line: "user: tally created".to_owned()
            },
            Event::Output {
                step: 1,
                line: "login: tally created".to_owned()
            },
            note("orchard ran 2 steps"),
            note("baseline made"),
        ]
    );
    assert_eq!(
        story(&went.events[9..]),
        "start 2, done 2, start 3, done 3, Done"
    );
    assert_eq!(
        went.calls,
        [
            "op list",
            "op get",
            "op other",
            "ssh-add",
            "ssh probe",
            "op edit",
            "op get",
            "op create",
            "op edit",
            "ssh probe",
            "ssh stage",
            "ssh build",
            "ssh apply"
        ]
    );
}

#[test]
fn a_server_step_that_fails_ends_the_add_after_its_record_with_the_key_kept() {
    struct Case {
        given: &'static str,
        setup: Box<dyn Fn(&Apps)>,
        story: &'static str,
        message: &'static str,
    }
    fn case(
        given: &'static str,
        setup: Box<dyn Fn(&Apps)>,
        story: &'static str,
        message: &'static str,
    ) -> Case {
        Case {
            given,
            setup,
            story,
            message,
        }
    }
    const FIRST: &str = "prepare, start 0, done 0, start 1, failed 1, start 4, done 4, Failed";
    const LATER: &str =
        "prepare, start 0, done 0, start 1, done 1, start 2, failed 2, start 4, done 4, Failed";
    const INSTALL: &str = "prepare, start 0, done 0, start 1, failed 1, start 3, done 3, Failed";
    let says = |doc: &'static str| move |apps: &Apps| apps.apply_says(doc);
    let cases = vec![
        case(
            "apply fails at user, step and app named",
            Box::new(|a| a.apply_fails_at("user")),
            FIRST,
            "useradd failed",
        ),
        case(
            "the failure names the step baseline and nothing is listed",
            Box::new(says(
                r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"baseline","message":"useradd failed"}}"#,
            )),
            FIRST,
            "useradd failed",
        ),
        case(
            "user is listed and baseline fails",
            Box::new(says(
                r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created"}],"notes":[],"failed":{"step":"baseline","message":"baseline failed"}}"#,
            )),
            LATER,
            "baseline failed",
        ),
        case(
            "both steps are listed and baseline fails",
            Box::new(says(
                r#"{"version":1,"steps":[{"step":"user","app":"tally","did":"created"},{"step":"login","app":"tally","did":"created"}],"notes":[],"failed":{"step":"baseline","message":"baseline failed"}}"#,
            )),
            LATER,
            "baseline failed",
        ),
        case(
            "login fails with its app named and nothing is listed",
            Box::new(says(
                r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"login","app":"tally","message":"login failed"}}"#,
            )),
            LATER,
            "login failed",
        ),
        case(
            "login fails with no app named and nothing is listed",
            Box::new(says(
                r#"{"version":1,"steps":[],"notes":[],"failed":{"step":"login","message":"login failed"}}"#,
            )),
            FIRST,
            "login failed",
        ),
        case(
            "the call fails",
            Box::new(|a| a.ssh_call_fails("apply", 1, "boom")),
            FIRST,
            "server unreachable (status 1): boom",
        ),
        case(
            "without the build, the build fails",
            Box::new(|a| {
                a.server_never_ran();
                a.ssh_call_fails("build", 2, "no space");
            }),
            INSTALL,
            "the build on the server failed (status 2): no space",
        ),
        case(
            "without the build, the apply answers a failure",
            Box::new(|a| {
                a.server_never_ran();
                a.apply_says(r#"{"version":1,"steps":[],"notes":["baseline made"],"failed":{"step":"user","app":"tally","message":"useradd failed"}}"#);
            }),
            INSTALL,
            "useradd failed",
        ),
        case(
            "without the build, the apply call fails",
            Box::new(|a| {
                a.server_never_ran();
                a.ssh_call_fails("apply", 1, "boom");
            }),
            INSTALL,
            "server unreachable (status 1): boom",
        ),
    ];
    for Case {
        given,
        setup,
        story: expected_story,
        message,
    } in cases
    {
        let apps = Apps::new();
        setup(&apps);

        let went = apps.add(&tally());

        assert_eq!(went.ending(), Ending::Failed, "{given}");
        assert_eq!(story(&went.events), expected_story, "{given}");
        assert!(
            what_failed(&went.events).contains(message),
            "{given}: {}",
            what_failed(&went.events)
        );
        assert_eq!(apps.leaves().entry, Entry::Key, "{given}");
    }
}

#[test]
fn what_the_server_says_of_a_failed_apply_without_the_build_is_told_as_notes() {
    let apps = Apps::new();
    apps.server_never_ran();
    apps.apply_says(r#"{"version":1,"steps":[],"notes":["baseline made"],"failed":{"step":"user","app":"tally","message":"useradd failed"}}"#);

    let went = apps.add(&tally());

    assert_eq!(notes(&went.events), ["baseline made"]);
}

#[test]
fn a_step_the_server_neither_lists_nor_fails_is_done() {
    let apps = Apps::new();
    apps.apply_says(SAYS_USER_ONLY);

    let went = apps.add(&tally());

    assert_eq!(story(&went.events), DONE);
}

#[test]
fn the_first_server_step_starts_before_the_server_is_asked_and_the_rest_after() {
    let apps = Apps::new();
    let plan = apps.engine().plan(&tally()).unwrap();
    let applied = RefCell::new(Vec::new());

    let mut hear = |event: Event| {
        if let Event::StepStarted { step } = event {
            let asked = apps.calls().iter().any(|call| call == "ssh apply");
            applied.borrow_mut().push((step, asked));
        }
    };
    apps.engine()
        .run(&tally(), &plan, &mut hear, &|| false)
        .unwrap();

    assert_eq!(
        applied.into_inner(),
        [(0, false), (1, false), (2, true), (3, true), (4, true)]
    );
}
