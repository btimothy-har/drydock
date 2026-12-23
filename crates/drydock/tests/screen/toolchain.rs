//! `u` on Home: the toolchain plan of the marked server, with no lists given, and its run.

use crossterm::event::KeyCode;
use drydock::engine::Action;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::screen::{Msg, Step};
use drydock_core::types::ServerName;

use super::home::{app, home, server};
use super::new_run::{done, failed, finished, heard, started, with_orchard};
use super::new_server::plan_step;
use super::*;

#[test]
fn u_asks_for_the_toolchain_plan_of_a_marked_server_and_t_and_others_do_nothing() {
    let orchard = || {
        home(vec![server(
            "orchard",
            vec![app("tally", "private", 18080)],
        )])
    };
    let on_app = || {
        let mut screen = orchard();
        screen.key(key(KeyCode::Down));
        screen
    };
    let plan = Some(Action::Toolchain {
        server: ServerName::try_from("orchard".to_owned()).unwrap(),
        profiles: None,
        packages: None,
    });
    let cases: [(&str, Screen, Option<Action>); 3] = [
        ("a marked server", orchard(), plan),
        ("a marked app", on_app(), None),
        ("no rows", home(Vec::new()), None),
    ];

    for (case, mut screen, wanted) in cases {
        let before = text(&screen);

        assert!(is_stay(screen.key(press('t'))), "{case}: t");
        assert_eq!(text(&screen), before, "{case}: t");
        let step = screen.key(press('u'));

        match (step, wanted) {
            (Step::PlanServer(asked), Some(wanted)) => {
                assert_eq!(asked, wanted, "{case}");
                assert_eq!(
                    rows(&screen, 80, 24)[0],
                    header(" drydock ─ update toolchain ─ plan", "orchard"),
                    "{case}"
                );
            }
            (step, None) => {
                assert!(is_stay(step), "{case}");
                assert_eq!(text(&screen), before, "{case}");
            }
            (step, wanted) => panic!("{case}: {step:?}, wanted {wanted:?}"),
        }
    }
}

// The lists row writes what a run again starts from; git's row writes nothing drydock reads back.
#[test]
fn a_toolchain_run_whose_switch_failed_says_it_saved_so_far_after_its_lists_row_only() {
    for (first, saved) in [
        ("lists: ~/.config/drydock/toolchain.json", true),
        ("git: Test One <test1@example.test>", false),
    ] {
        let mut screen = home(vec![server("orchard", Vec::new())]);
        screen.key(press('u'));
        screen.on(Msg::ServerPlanned(Ok(Plan {
            title: "Toolchain of server orchard".to_owned(),
            steps: vec![
                plan_step(Account::Server, Verb::Record, first, None),
                plan_step(
                    Account::Server,
                    Verb::Change,
                    "toolchain: base, private, desk · versions from 17 Dec",
                    None,
                ),
            ],
        })));
        screen.key(press('y'));

        heard(
            &mut screen,
            [
                started(0),
                done(0),
                started(1),
                failed(1, "the toolchain switch on the server failed"),
                finished(Ending::Failed),
            ],
        );
        screen.on(Msg::Ran(Ok(with_orchard())));

        assert_eq!(
            text(&screen).contains("  Saved so far. Run again for the rest."),
            saved,
            "{first}: {}",
            text(&screen)
        );
    }
}
