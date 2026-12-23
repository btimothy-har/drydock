//! Every order of up to three events, checked against the rules that hold in all of them: where
//! a page can lead, when a retry, a create or a plan can happen, that a message from a worker that
//! was left behind is ignored, that the item is made only after every check was ok, that Home is
//! the Home it was when the form left it, and that Ctrl-c quits (on a run that is not over, the
//! first press asks whether to stop after the step and none quits).

use crossterm::event::KeyCode;
use drydock::engine::event::{Ending, Event};
use drydock::screen::{Home, Msg, Screen, ServerRow, Step};
use drydock::vendor::Check;
use drydock_core::error::Error;
use drydock_core::types::Hostname;

use super::new_server::orchard_plan;
use super::*;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ev {
    Waiting,
    Found,
    Missing,
    Failed,
    R,
    Q,
    X,
    CtrlS,
    H,
    // Types a letter into each of the four fields; only on the first-start form.
    Fill,
    // `Fill`, then Ctrl-s: reaches the creating page in one event.
    Create,
    CtrlC,
    // What the creation worker sends: the checks all ok, one failed, the item made, not made.
    CheckedOk,
    CheckedBad,
    Made,
    NotMade,
    N,
    Esc,
    Enter,
    // Types `orchard` on the new-server form.
    Name,
    // What the planning worker sends: a plan, or why there is none.
    PlannedOk,
    PlannedErr,
    // What the run's worker sends: the three steps' events, a step the plan lacks, a note, each
    // ending, and the store read back or not.
    Start,
    Done1,
    Fail2,
    Past,
    Note,
    FinDone,
    FinStopped,
    FinFailed,
    RanOk,
    RanErr,
    Y,
    // What the engine says first: it is getting ready.
    Prepare,
}

const ALL: [Ev; 22] = [
    Ev::Waiting,
    Ev::Found,
    Ev::Missing,
    Ev::Failed,
    Ev::R,
    Ev::Q,
    Ev::X,
    Ev::CtrlS,
    Ev::H,
    Ev::Fill,
    Ev::Create,
    Ev::CtrlC,
    Ev::CheckedOk,
    Ev::CheckedBad,
    Ev::Made,
    Ev::NotMade,
    Ev::N,
    Ev::Esc,
    Ev::Enter,
    Ev::Name,
    Ev::PlannedOk,
    Ev::PlannedErr,
];

#[derive(Debug, PartialEq, Clone, Copy)]
enum Where {
    Unlock,
    First,
    // The page after a Ctrl-s that created: checking, then making.
    Creating,
    Home,
    Form,
    // The page after Enter on the form: waiting for the plan, then showing it.
    Planning,
    Plan,
    // The page after `y`, until the engine's end and the read of the store; then the page that
    // says how it ended.
    Running,
    Ended,
    // The server page, opened with Enter on the server's row.
    Server,
}

// What the store give: one server, which Home shows only once they have been read.
fn orchard() -> Home {
    Home {
        vault: VAULT.to_owned(),
        servers: vec![ServerRow {
            name: "orchard".to_owned(),
            address: "sgp vc2-1c-2gb".to_owned(),
            profiles: profiles(&["base", "private"]),
            state: "not checked".to_owned(),
            apps: Vec::new(),
            ..ServerRow::default()
        }],
        note: None,
        tailnet: Some(Hostname::try_from("example-tailnet.ts.net".to_owned()).unwrap()),
        defaults: None,
        ..Home::default()
    }
}

fn progress(event: Event) -> Msg {
    Msg::Progress(event)
}

fn finished(ending: Ending) -> Msg {
    progress(Event::Finished { ending })
}

// What the store give after a run: the server it made besides the one that was there.
fn ran_home() -> Home {
    let mut home = orchard();
    home.servers.push(ServerRow {
        name: "harbor".to_owned(),
        address: "sgp vc2-1c-2gb".to_owned(),
        profiles: profiles(&["base", "private"]),
        state: "not checked".to_owned(),
        apps: Vec::new(),
        ..ServerRow::default()
    });
    home
}

fn at(screen: &Screen) -> Where {
    place(&rows(screen, 80, 24))
}

fn place(rows: &[String]) -> Where {
    if rows[2] == "  Unlocking" {
        Where::Unlock
    } else if rows[2].starts_with("  Checking each credential") {
        Where::Creating
    } else if rows[0] == " drydock ─ first start" {
        Where::First
    } else if rows[0] == " drydock ─ new server" {
        Where::Form
    } else if rows[0].starts_with(" drydock ─ new server ─ ") {
        if rows[0].contains("─ running") {
            Where::Running
        } else if [
            "─ done",
            "─ stopped",
            "─ failed",
            "─ not started",
            "─ ended",
        ]
        .iter()
        .any(|state| rows[0].contains(state))
        {
            Where::Ended
        } else if rows[2].starts_with("  Reading") {
            Where::Planning
        } else {
            Where::Plan
        }
    } else if rows[0].starts_with(" drydock ─ cloud server") {
        Where::Server
    } else {
        assert!(rows[0].contains("vault"), "{rows:?}");
        Where::Home
    }
}

// Whether `n` opens the form on these rows: Home.
fn opens_the_form(rows: &[String]) -> bool {
    place(rows) == Where::Home
}

// What the screen did with an event: `None` when the sequence ended in a quit.
fn apply(screen: &mut Screen, ev: Ev) -> Option<Step> {
    let step = match ev {
        Ev::Waiting => return act(screen, |s| s.on(waiting(5.0))),
        Ev::Found => return act(screen, |s| s.on(Msg::Unlocked(Ok(Some(orchard()))))),
        Ev::Missing => return act(screen, missing),
        Ev::Failed => return act(screen, failed),
        Ev::R => screen.key(press('r')),
        Ev::Q => screen.key(press('q')),
        Ev::X => screen.key(press('x')),
        Ev::CtrlS => screen.key(ctrl('s')),
        Ev::H => screen.key(press('h')),
        Ev::N => screen.key(press('n')),
        Ev::Esc => screen.key(key(KeyCode::Esc)),
        Ev::Enter => screen.key(key(KeyCode::Enter)),
        Ev::Name => {
            if at(screen) == Where::Form {
                type_text(screen, "orchard");
            }
            Step::Stay
        }
        Ev::PlannedOk => {
            return act(screen, |s| s.on(Msg::ServerPlanned(Ok(orchard_plan()))));
        }
        Ev::PlannedErr => {
            return act(screen, |s| {
                s.on(Msg::ServerPlanned(Err(Error::failure("boom"))))
            });
        }
        Ev::Y => screen.key(press('y')),
        Ev::Prepare => return act(screen, |s| s.on(progress(Event::Preparing))),
        Ev::Start => return act(screen, |s| s.on(progress(Event::StepStarted { step: 0 }))),
        Ev::Done1 => return act(screen, |s| s.on(progress(Event::StepDone { step: 1 }))),
        Ev::Fail2 => {
            return act(screen, |s| {
                s.on(progress(Event::StepFailed {
                    step: 2,
                    message: "boom".to_owned(),
                }));
            });
        }
        Ev::Past => return act(screen, |s| s.on(progress(Event::StepDone { step: 7 }))),
        Ev::Note => {
            return act(screen, |s| {
                s.on(progress(Event::Note {
                    message: "look".to_owned(),
                }));
            });
        }
        Ev::FinDone => return act(screen, |s| s.on(finished(Ending::Done))),
        Ev::FinStopped => return act(screen, |s| s.on(finished(Ending::Stopped))),
        Ev::FinFailed => return act(screen, |s| s.on(finished(Ending::Failed))),
        Ev::RanOk => return act(screen, |s| s.on(Msg::Ran(Ok(ran_home())))),
        Ev::RanErr => return act(screen, |s| s.on(Msg::Ran(Err(Error::failure("boom"))))),
        Ev::CheckedOk => return act(screen, |s| s.on(Msg::Checked(checks(true)))),
        Ev::CheckedBad => return act(screen, |s| s.on(Msg::Checked(checks(false)))),
        Ev::Made => return act(screen, |s| s.on(Msg::Created(Ok(Home::default())))),
        Ev::NotMade => return act(screen, |s| s.on(Msg::Created(Err(Error::failure("boom"))))),
        Ev::CtrlC => screen.key(ctrl('c')),
        Ev::Fill | Ev::Create => {
            if at(screen) == Where::First {
                for _ in 0..4 {
                    screen.key(press('x'));
                    screen.key(key(KeyCode::Tab));
                }
            }
            if ev == Ev::Create {
                screen.key(ctrl('s'))
            } else {
                Step::Stay
            }
        }
    };
    Some(step)
}

fn checks(ok: bool) -> Vec<Check> {
    let outcome = if ok {
        Ok("fine".to_owned())
    } else {
        Err("not fine".to_owned())
    };
    vec![Check {
        what: "Tailscale",
        outcome,
    }]
}

fn act(screen: &mut Screen, f: impl FnOnce(&mut Screen)) -> Option<Step> {
    f(screen);
    Some(Step::Stay)
}

// What Ctrl-c has done to the run in progress: nothing, asked whether to stop, or the yes.
#[derive(Clone, Copy, Default, PartialEq)]
enum Stopping {
    #[default]
    No,
    Asking,
    Yes,
}

// What the orders know of the run in progress, apart from the screen: the facts the rules are
// stated over.
#[derive(Clone, Default)]
struct RunFacts {
    stop: Stopping,
    ending: Option<Ending>,
    // The store was read back though the engine never said how the run ended.
    unsaid: bool,
    // The marks of the four steps, as drawn.
    marks: Vec<char>,
    // The mark of the prepare row: running from the yes.
    prepare: Option<char>,
    // Home was replaced by the store a run read back (in this run or an earlier one).
    applied: bool,
}

// What `ev` did to the facts, given the page before and after it.
fn track(run: &mut RunFacts, was: Where, now: Where, ev: Ev) {
    if now == Where::Running && was != Where::Running {
        *run = RunFacts {
            marks: vec!['·'; 4],
            prepare: Some('…'),
            applied: run.applied,
            ..RunFacts::default()
        };
    }
    if was != Where::Running {
        return;
    }
    // Whatever else the run says ends the preparation; a refusal is its failure.
    let said_more = matches!(
        ev,
        Ev::Start
            | Ev::Done1
            | Ev::Fail2
            | Ev::Past
            | Ev::FinDone
            | Ev::FinStopped
            | Ev::FinFailed
            | Ev::RanOk
    );
    if run.prepare == Some('…') && said_more {
        run.prepare = Some('✓');
    }
    match ev {
        Ev::RanErr if run.prepare == Some('…') => run.prepare = Some('✗'),
        Ev::CtrlC if run.stop == Stopping::No => run.stop = Stopping::Asking,
        Ev::Y if run.stop == Stopping::Asking => run.stop = Stopping::Yes,
        Ev::N | Ev::Esc if run.stop == Stopping::Asking => run.stop = Stopping::No,
        Ev::Start => run.marks[0] = '…',
        Ev::Done1 => run.marks[1] = '✓',
        Ev::Fail2 => run.marks[2] = '✗',
        Ev::FinDone | Ev::FinFailed | Ev::FinStopped if run.ending.is_none() => {
            run.ending = Some(match ev {
                Ev::FinDone => Ending::Done,
                Ev::FinFailed => Ending::Failed,
                _ => Ending::Stopped,
            });
        }
        Ev::RanOk => {
            run.applied = true;
            run.unsaid = run.ending.is_none();
        }
        _ => {}
    }
}

// The facts after `events`, none of which quit.
fn facts(events: &[Ev]) -> RunFacts {
    let mut screen = unlock();
    let mut run = RunFacts::default();
    let mut was = Where::Unlock;
    for ev in events {
        apply(&mut screen, *ev);
        let now = at(&screen);
        track(&mut run, was, now, *ev);
        was = now;
    }
    run
}

// The screen after `events`, or `None` if one of them quit.
fn replay(events: &[Ev]) -> Option<Screen> {
    let mut screen = unlock();
    for ev in events {
        if matches!(apply(&mut screen, *ev)?, Step::Quit) {
            return None;
        }
    }
    Some(screen)
}

// The rows of the Home the last form was opened from.
fn home_before_the_form(events: &[Ev]) -> Option<String> {
    let opened = (0..events.len()).rev().find(|n| {
        events[*n] == Ev::N
            && replay(&events[..*n]).is_some_and(|s| opens_the_form(&rows(&s, 80, 24)))
    })?;
    replay(&events[..opened]).map(|s| text(&s))
}

fn check(events: &[Ev], was_run: &RunFacts) -> RunFacts {
    let (last, before_events) = events.split_last().unwrap();
    let Some(mut screen) = replay(before_events) else {
        return RunFacts::default();
    };
    let before_rows = rows(&screen, 80, 24);
    let was = place(&before_rows);
    let before = before_rows.join("\n");
    let was_failed = before.contains("did not approve");
    let was_opening = *last == Ev::N && opens_the_form(&before_rows);

    let step = apply(&mut screen, *last).unwrap();
    let after_rows = rows(&screen, 80, 24);
    let now = place(&after_rows);
    let after = after_rows.join("\n");
    let mut run = was_run.clone();
    track(&mut run, was, now, *last);

    let moved = match (was, now) {
        (a, b) if a == b => true,
        (Where::Unlock, Where::Home) => *last == Ev::Found,
        (Where::Unlock, Where::First) => *last == Ev::Missing,
        (Where::First, Where::Creating) => matches!(last, Ev::CtrlS | Ev::Create),
        (Where::Creating, Where::First) => matches!(last, Ev::CheckedBad | Ev::NotMade),
        (Where::Creating, Where::Home) => *last == Ev::Made,
        (Where::Home, Where::Form) => *last == Ev::N && was_opening,
        (Where::Form, Where::Home) => *last == Ev::Esc,
        (Where::Form, Where::Planning) => *last == Ev::Enter,
        (Where::Planning, Where::Plan) => *last == Ev::PlannedOk,
        (Where::Planning, Where::Form) => *last == Ev::PlannedErr,
        (Where::Plan, Where::Home) => matches!(last, Ev::N | Ev::Esc),
        (Where::Plan, Where::Running) => *last == Ev::Y,
        // The run is over once the worker has answered: the store was read, or it was refused.
        (Where::Running, Where::Ended) => matches!(last, Ev::RanErr | Ev::RanOk),
        (Where::Ended, Where::Planning) => *last == Ev::R && was_run.ending != Some(Ending::Done),
        (Where::Ended, Where::Home) => {
            *last == Ev::Q || (*last == Ev::Enter && was_run.ending == Some(Ending::Done))
        }
        (Where::Home, Where::Server) => *last == Ev::Enter,
        (Where::Server, Where::Home) => *last == Ev::Esc,
        _ => false,
    };
    assert!(moved, "{events:?}: {was:?} to {now:?}");
    // Rows come from the store only: a read shows them, and nothing else brings them.
    let read = (0..events.len()).any(|n| {
        events[n] == Ev::Found && replay(&events[..n]).is_some_and(|s| at(&s) == Where::Unlock)
    });
    let shown = after
        .lines()
        .any(|row| row.get(2..).is_some_and(|row| row.starts_with("orchard ")));
    assert!(!shown || read, "{events:?}");
    // A run brings its own rows to Home once the store was read back, and nothing else does.
    if now == Where::Home {
        let harbor = after
            .lines()
            .any(|row| row.get(2..).is_some_and(|row| row.starts_with("harbor ")));
        assert_eq!(harbor, run.applied, "{events:?}");
    }
    let late = match last {
        Ev::Waiting | Ev::Found | Ev::Missing | Ev::Failed => was != Where::Unlock,
        Ev::CheckedOk | Ev::CheckedBad | Ev::Made | Ev::NotMade => was != Where::Creating,
        Ev::PlannedOk | Ev::PlannedErr => was != Where::Planning,
        Ev::Prepare
        | Ev::Start
        | Ev::Done1
        | Ev::Fail2
        | Ev::Past
        | Ev::Note
        | Ev::FinDone
        | Ev::FinStopped
        | Ev::FinFailed
        | Ev::RanErr => was != Where::Running,
        Ev::Y => {
            !matches!(was, Where::Plan | Where::Form | Where::First)
                && !(was == Where::Running && was_run.stop == Stopping::Asking)
        }
        Ev::RanOk => was != Where::Running,
        _ => false,
    };
    if late {
        assert_eq!(after, before, "{events:?}: a late message changed the page");
    }
    assert_eq!(
        matches!(step, Step::Create(_)),
        was == Where::First && now == Where::Creating,
        "{events:?}"
    );
    assert_eq!(
        matches!(step, Step::PlanServer(_)),
        matches!(was, Where::Form | Where::Ended) && now == Where::Planning,
        "{events:?}"
    );
    assert_eq!(
        matches!(step, Step::Run(..)),
        was == Where::Plan && now == Where::Running,
        "{events:?}"
    );
    assert_eq!(
        matches!(step, Step::Stop),
        was == Where::Running && *last == Ev::Y && was_run.stop == Stopping::Asking,
        "{events:?}"
    );
    assert_eq!(
        matches!(step, Step::ReadServer(_)),
        was != Where::Server && now == Where::Server,
        "{events:?}"
    );
    // Leaving the form, the plan or the run returns to the Home it left, with the rows of the
    // store that a run read back.
    if now == Where::Home && matches!(was, Where::Form | Where::Plan | Where::Ended) && !run.applied
    {
        assert_eq!(
            Some(after.clone()),
            home_before_the_form(events),
            "{events:?}"
        );
    }
    // The marks and the ending a run page shows are what the events said.
    if matches!(now, Where::Running | Where::Ended) {
        let first = 3;
        let marks: Vec<char> = after_rows[first..]
            .iter()
            .filter(|row| !row.starts_with(&" ".repeat(28)))
            .take(4)
            .map(|row| row.chars().nth(2).unwrap())
            .collect();
        assert_eq!(marks, run.marks, "{events:?}");
        let row = after_rows[2]
            .starts_with("  ")
            .then(|| after_rows[2].chars().nth(2));
        let prepare = row
            .flatten()
            .filter(|_| after_rows[2].ends_with(" prepare"));
        assert_eq!(prepare, run.prepare, "{events:?}");
    }
    // The bar speaks of the first step exactly while drydock is getting ready.
    if now == Where::Running {
        let bar = after_rows.last().unwrap().trim_start();
        let before = [
            "Ctrl-c stop before",
            "Stop before",
            "Stopping before",
            "Waiting for the prep",
        ]
        .iter()
        .any(|start| bar.starts_with(start));
        assert_eq!(before, run.prepare == Some('…'), "{events:?}: {bar}");
    }
    if now == Where::Ended {
        let state = match run.ending {
            Some(Ending::Done) => "done",
            Some(Ending::Stopped) => "stopped",
            Some(Ending::Failed) => "failed",
            None if run.unsaid => "ended",
            // The worker's error with a step begun is a failed run; only before any it is a refusal.
            None if run.marks.iter().any(|mark| *mark != '·') => "failed",
            None => "not started",
        };
        assert!(after_rows[0].contains(&format!("─ {state}")), "{events:?}");
    }
    // The item is made only after the checks were all ok.
    assert!(
        !after.contains("Making the operator item") || events.contains(&Ev::CheckedOk),
        "{events:?}"
    );
    if *last == Ev::H && !matches!(was, Where::First | Where::Form) {
        assert!(matches!(step, Step::Stay) && after == before, "{events:?}");
    }
    match &step {
        Step::Retry => {
            assert!(
                was == Where::Unlock && was_failed && *last == Ev::R,
                "{events:?}"
            );
            assert_eq!(
                rows(&screen, 80, 24)[4],
                "  Waiting for 1Password to approve this Mac …"
            );
        }
        Step::Create(first) => {
            assert_eq!(was, Where::First, "{events:?}");
            assert!(!first.vultr_network.is_empty() && !first.tailscale_client_id.is_empty());
        }
        Step::PlanServer(_) => assert!(matches!(last, Ev::Enter | Ev::R), "{events:?}"),
        Step::Run(..) => assert_eq!(*last, Ev::Y, "{events:?}"),
        Step::Stop => assert_eq!(*last, Ev::Y, "{events:?}"),
        Step::Quit => {
            assert!(
                matches!(last, Ev::Q | Ev::CtrlC) || (*last == Ev::Esc && was == Where::First),
                "{events:?}"
            );
            assert_ne!(was, Where::Running, "{events:?}: a run was quit");
        }
        Step::Stay => {}
        Step::List(_) => unreachable!("these orders never press the list key"),
        Step::KeepCloudflare(_) | Step::ReadCloudflare { .. } => {
            unreachable!("these orders never open the Cloudflare page or the add form")
        }
        Step::PlanVolume(_) | Step::RunVolume(..) => {
            unreachable!("these orders never mark a volume")
        }
        Step::ReadMac | Step::PlanMac(_) | Step::RunMac(..) => {
            unreachable!("these orders never open Local")
        }
        Step::ReadServer(_) => {}
    }
    // Ctrl-c quits, except on a run that is not over: there the first press asks whether to stop
    // and no press quits, since a step always finishes.
    if !matches!(step, Step::Quit | Step::Create(_)) {
        let pressed = screen.key(ctrl('c'));
        assert!(
            if now == Where::Running {
                is_stay(pressed)
            } else {
                is_quit(pressed)
            },
            "{events:?}: Ctrl-c"
        );
    }
    run
}

// `run` is what the events so far did to the run in progress.
fn walk(events: &mut Vec<Ev>, depth: usize, alphabet: &[Ev], run: &RunFacts) {
    for ev in alphabet {
        events.push(*ev);
        let run = check(events, run);
        if depth > 1 {
            walk(events, depth - 1, alphabet, &run);
        }
        events.pop();
    }
}

#[test]
fn in_every_order_of_three_events_pages_lead_only_where_they_should_and_ctrl_c_always_quits() {
    walk(&mut Vec::new(), 3, &ALL, &RunFacts::default());
}

// The planning page is four events from the unlock page (Found, n, Name, Enter) and a late answer
// to the plan page is a sixth, so these are walked from an unlocked Home, with the events that
// matter there.
#[test]
fn in_every_order_of_five_events_from_home_the_new_server_pages_lead_only_where_they_should() {
    let alphabet = [
        Ev::N,
        Ev::Esc,
        Ev::Enter,
        Ev::Name,
        Ev::PlannedOk,
        Ev::PlannedErr,
    ];
    walk(&mut vec![Ev::Found], 5, &alphabet, &RunFacts::default());
}

// The run page is five events from an unlocked Home (n, Name, Enter, PlannedOk, y), so the run's
// orders are walked from there; every one of three events, and four of those that end it.
const RUN: [Ev; 20] = [
    Ev::Prepare,
    Ev::CtrlC,
    Ev::Y,
    Ev::N,
    Ev::Esc,
    Ev::Start,
    Ev::Done1,
    Ev::Fail2,
    Ev::Past,
    Ev::Note,
    Ev::FinDone,
    Ev::FinStopped,
    Ev::FinFailed,
    Ev::RanOk,
    Ev::RanErr,
    Ev::R,
    Ev::Q,
    Ev::Enter,
    Ev::PlannedOk,
    Ev::PlannedErr,
];

const ENDING: [Ev; 9] = [
    Ev::Prepare,
    Ev::CtrlC,
    Ev::FinDone,
    Ev::FinStopped,
    Ev::RanOk,
    Ev::RanErr,
    Ev::R,
    Ev::PlannedOk,
    Ev::Q,
];

const TO_THE_RUN: [Ev; 6] = [Ev::Found, Ev::N, Ev::Name, Ev::Enter, Ev::PlannedOk, Ev::Y];

#[test]
fn in_every_order_of_three_events_a_run_page_leads_only_where_it_should_and_ctrl_c_asks_once() {
    walk(&mut TO_THE_RUN.to_vec(), 3, &RUN, &facts(&TO_THE_RUN));
}

#[test]
fn in_every_order_of_four_events_that_end_a_run_the_pages_after_it_lead_only_where_they_should() {
    walk(&mut TO_THE_RUN.to_vec(), 4, &ENDING, &facts(&TO_THE_RUN));
}

// A second run, after the first failed and was planned again.
#[test]
fn in_every_order_of_four_events_a_second_run_leads_only_where_the_first_did() {
    let mut events = TO_THE_RUN.to_vec();
    events.extend([Ev::FinFailed, Ev::RanOk, Ev::R, Ev::PlannedOk]);
    let alphabet = [
        Ev::Y,
        Ev::N,
        Ev::CtrlC,
        Ev::Esc,
        Ev::Start,
        Ev::FinDone,
        Ev::RanOk,
        Ev::Enter,
        Ev::Q,
        Ev::R,
    ];
    let run = facts(&events);
    walk(&mut events, 4, &alphabet, &run);
}
