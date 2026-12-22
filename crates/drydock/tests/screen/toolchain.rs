//! `t` on Home: the toolchain plan of the marked server, with no lists given.

use crossterm::event::KeyCode;
use drydock::engine::Action;
use drydock::screen::Step;
use drydock_core::types::ServerName;

use super::home::{app, home, server};
use super::*;

#[test]
fn t_asks_for_the_toolchain_plan_of_a_marked_server_and_does_nothing_elsewhere() {
    let orchard = || {
        home(vec![server(
            "orchard",
            "ok",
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

        let step = screen.key(press('t'));

        match (step, wanted) {
            (Step::PlanServer(asked), Some(wanted)) => {
                assert_eq!(asked, wanted, "{case}");
                assert_eq!(
                    rows(&screen, 80, 24)[0],
                    " drydock ─ toolchain \"orchard\" ─ plan",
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
