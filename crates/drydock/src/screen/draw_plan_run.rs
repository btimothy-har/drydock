//! What the plan and run pages of an action look like, a server's or this Mac's.

use std::fmt::Display;
use std::time::Duration;

use crate::engine::event::Ending;
use crate::engine::plan::{Account, Plan, Step, Verb};
use crate::engine::{Action, VolumeAction};

use super::draw::{BAR_WIDTH, TEXT_WIDTH, broken, chars, kind_word, right_aligned, rule, wrapped};
use super::plan_run::{Asked, HAND, Mark, Over, Review, Run, Stop, View, action, subject};
use super::{Page, VolumeRow};

// The step rows: a number (on a run, after its mark), the place, the verb, then the target wrapped
// under itself.
pub(super) const LEAD: usize = 26;
pub(super) const TARGET_WIDTH: usize = 50;

// The width of what leads a step row on a plan page, its number, and on a run page, its mark and
// its number.
const PLAN_LABEL: usize = 4;
const RUN_LABEL: usize = 6;

// The width of the place column and of what leads a step row (two spaces, a label of `label` wide,
// the place and the verb), and what is left of the page for the target. The machine's name (a
// server's, or "this Mac") is never cut: a name of 11 letters or more widens the column and the
// target gets that much less.
fn columns(plan: &Plan, server: &dyn Display, label: usize) -> (usize, usize, usize) {
    let longest = plan
        .steps
        .iter()
        .map(|step| step.place(server).chars().count() + 1)
        .max()
        .unwrap_or(0);
    let place = (LEAD - 15).max(longest);
    let lead = 2 + label + place + 9;
    (
        place,
        lead,
        (TARGET_WIDTH + LEAD).saturating_sub(lead).max(20),
    )
}

fn hand_steps(plan: &Plan) -> usize {
    plan.steps
        .iter()
        .filter(|step| step.verb == Verb::ByHand)
        .count()
}

// The steps of a run that are the person's to do: those the plan leaves to them, and those drydock
// tried and could not take.
fn run_hand_steps(run: &Run) -> usize {
    run.plan
        .steps
        .iter()
        .zip(&run.marks)
        .filter(|(step, mark)| step.verb == Verb::ByHand || matches!(mark, Mark::ByHand))
        .count()
}

// Until the engine says anything of it: a step by hand that a failure was reported on keeps its ✗.
fn waits_by_hand(run: &Run, step: usize) -> bool {
    run.plan.steps[step].verb == Verb::ByHand && matches!(run.marks[step], Mark::Waiting)
}

fn mark(run: &Run, step: usize) -> &'static str {
    if waits_by_hand(run, step) {
        HAND
    } else {
        run.marks[step].symbol()
    }
}

// A step's row on a run: its mark, then its number.
fn run_label(run: &Run, step: usize) -> String {
    format!("{} {}.", mark(run, step), step + 1)
}

pub fn review_header(review: &Review) -> String {
    let steps = match &review.shown {
        Some(shown) => match shown.plan.steps.len() {
            1 => ", 1 step".to_owned(),
            count => format!(", {count} steps"),
        },
        None => String::new(),
    };
    let left = format!(" drydock ─ {} ─ plan{steps}", action(&review.asked));
    right_aligned(&left, &subject(&review.asked))
}

pub fn review_bar(review: &Review) -> String {
    match (&review.shown, &review.typed) {
        (None, _) => "Ctrl-c quit".to_owned(),
        (Some(_), Some(typed)) if typed.refused => {
            let ask = "That is not the name; type it again:".to_owned();
            name_bar(&[ask.clone(), ask], &typed.text, purge_key(review))
        }
        (Some(_), Some(typed)) => name_bar(&review.ask(), &typed.text, purge_key(review)),
        (Some(_), None) => match removal_words(&review.asked) {
            Some((_, false)) => "y remove   P delete its data too   n cancel   ? help",
            Some((_, true)) => "y delete its data and key   n cancel   ? help",
            None if matches!(review.asked, Asked::Server(Action::Restart { .. })) => {
                "y restart it   n cancel   ? help"
            }
            None => "y do it   n cancel   ? help",
        }
        .to_owned(),
    }
}

// The bar of a name being typed: the ask, what is typed and a cursor, then the hints that fit in
// the bar. A name so long that the first words of the ask leave no room for what is typed takes
// the second, shorter words.
fn name_bar(ask: &[String; 2], typed: &str, purge_key: &str) -> String {
    let long = format!("{} {typed}_", ask[0]);
    let line = if chars(&long) <= BAR_WIDTH {
        long
    } else {
        format!("{} {typed}_", ask[1])
    };
    [
        format!("{line}{purge_key}   Esc cancel"),
        format!("{line}   Esc cancel"),
    ]
    .into_iter()
    .find(|bar| chars(bar) <= BAR_WIDTH)
    .unwrap_or(line)
}

// The key that deletes a destroyed server's volume too, or keeps it again, where there is one.
fn purge_key(review: &Review) -> &'static str {
    match (review.offers_purge(), &review.asked) {
        (true, Asked::Server(Action::Destroy { purge: false, .. })) => "   P delete its volume too",
        (true, _) => "   P keep its volume",
        _ => "",
    }
}

// A volume as the notes name it: with its size and kind when Home lists it, else its name alone.
fn volume_words(name: &str, held: Option<&VolumeRow>) -> String {
    match held.filter(|volume| volume.name == name) {
        Some(volume) => format!(
            "volume {} ({} GB, {})",
            volume.name,
            volume.size_gb,
            kind_word(volume.kind)
        ),
        None => format!("volume {name}"),
    }
}

pub fn review_body(review: &Review) -> Vec<String> {
    let mut rows = Vec::new();
    let Some(shown) = &review.shown else {
        let (reading, changes) = match review.asked {
            Asked::Server(_) | Asked::Volume(_) => (
                "Reading 1Password and the accounts",
                "of your servers or accounts",
            ),
            Asked::Mac(_) => ("Reading this Mac", "on this Mac"),
        };
        rows.extend([
            format!("  {reading}, read-only …"),
            String::new(),
            format!("  Planning changes nothing {changes}."),
        ]);
        return rows;
    };
    for line in shown.plan.title.lines() {
        rows.extend(indented(line));
    }
    rows.push(String::new());
    rows.extend(step_rows(
        &shown.plan,
        review.asked.name(),
        PLAN_LABEL,
        |i| format!("{}.", i + 1),
        |_| Vec::new(),
    ));
    rows.extend(footnote_space(&shown.plan));
    let mut undo: Vec<&str> = Vec::new();
    for word in shown
        .plan
        .steps
        .iter()
        .filter_map(|step| step.undo.as_deref())
    {
        if !undo.contains(&word) {
            undo.push(word);
        }
    }
    if !undo.is_empty() {
        rows.push(String::new());
        rows.extend(indented(&format!("Undo: {}", undo.join("; "))));
    }
    if let Some((kept, purge)) = removal_words(&review.asked) {
        rows.push(String::new());
        rows.extend(indented(&if purge {
            format!("{kept}. This cannot be undone.")
        } else {
            format!("{kept}, so adding the app again brings it back.")
        }));
    }
    let held = review.volume.as_ref();
    let note = match (review.deleted_volume(), held) {
        (Some(name), _) => Some(format!(
            "Deleted: {} and all data on it. This cannot be undone.",
            volume_words(name, held)
        )),
        (None, Some(volume)) => Some(format!(
            "Kept: {}, now free. storage attach puts it on another server; storage destroy removes it.",
            volume_words(&volume.name, held)
        )),
        (None, None) => None,
    };
    if let Some(note) = note {
        rows.push(String::new());
        rows.extend(indented(&note));
    }
    rows.push(String::new());
    rows.extend(foot_rows(&shown.plan));
    rows
}

// What a remove of an app leaves or deletes, and whether it deletes.
fn removal_words(asked: &Asked) -> Option<(String, bool)> {
    let Asked::Server(Action::RemoveApp { server, purge, .. }) = asked else {
        return None;
    };
    let what = if *purge { "Deleted" } else { "Kept" };
    let words = format!("{what}: the app's data on {server} and its login key in 1Password");
    Some((words, *purge))
}

pub fn review_rows(review: &Review) -> Vec<String> {
    let mut rows = vec![rule()];
    rows.extend(review.window(review_body(review)));
    rows
}

// What the plan comes to, counted from its steps alone.
fn foot_rows(plan: &Plan) -> Vec<String> {
    let steps = &plan.steps;
    let in_1password = |verbs: &[Verb]| {
        steps
            .iter()
            .filter(|step| step.account == Account::OnePassword && verbs.contains(&step.verb))
            .count()
    };
    let writes = in_1password(&[
        Verb::Create,
        Verb::Change,
        Verb::Replace,
        Verb::Write,
        Verb::Record,
    ]);
    let deletes = in_1password(&[Verb::Remove]);
    let hands = hand_steps(plan);
    let mut rows = if hands > 0 {
        indented(&format!("Hand steps: {hands}"))
    } else {
        Vec::new()
    };
    rows.extend(indented(&format!("Writes to 1Password: {writes}")));
    if deletes > 0 {
        rows.extend(indented(&format!("Deletes from 1Password: {deletes}")));
    }
    rows
}

pub fn indented(text: &str) -> Vec<String> {
    wrapped(&broken(text, TEXT_WIDTH), TEXT_WIDTH)
        .iter()
        .map(|row| format!("  {row}"))
        .collect()
}

// The step rows, each led by `label(i)` and followed by the rows `under(i)` gives, set under its
// target.
fn step_rows(
    plan: &Plan,
    server: &dyn Display,
    label_width: usize,
    label: impl Fn(usize) -> String,
    under: impl Fn(usize) -> Vec<String>,
) -> Vec<String> {
    step_row_groups(plan, server, label_width, label, under).concat()
}

const FOOTNOTE_MARKS: [&str; 3] = ["*", "†", "‡"];

// The marks of the steps that carry a footnote, in the order of the rows: a symbol for each of the
// first three, then the number of the footnote in brackets, so that none is without one.
fn footnote_marks(plan: &Plan) -> Vec<Option<String>> {
    let mut count = 0;
    plan.steps
        .iter()
        .map(|step| {
            step.footnote.as_ref().map(|_| {
                count += 1;
                FOOTNOTE_MARKS
                    .get(count - 1)
                    .map_or_else(|| format!("({count})"), |mark| (*mark).to_owned())
            })
        })
        .collect()
}

// A blank row and a row of words for each footnote, under the rows of the steps: `* step 2: …`.
// Nothing when no step has one.
fn footnote_space(plan: &Plan) -> Vec<String> {
    let marks = footnote_marks(plan);
    let notes: Vec<String> = plan
        .steps
        .iter()
        .enumerate()
        .filter_map(|(i, step)| Some((marks[i].as_ref()?, i, step.footnote.as_ref()?)))
        .flat_map(|(mark, i, note)| indented(&format!("{mark} step {}: {note}", i + 1)))
        .collect();
    if notes.is_empty() {
        return notes;
    }
    [String::new()].into_iter().chain(notes).collect()
}

// The rows of each step of `step_rows`, one group to a step.
fn step_row_groups(
    plan: &Plan,
    server: &dyn Display,
    label_width: usize,
    label: impl Fn(usize) -> String,
    under: impl Fn(usize) -> Vec<String>,
) -> Vec<Vec<String>> {
    let (place, lead, width) = columns(plan, server, label_width);
    let marks = footnote_marks(plan);
    plan.steps
        .iter()
        .enumerate()
        .map(|(i, step)| {
            let words = format!(
                "  {:<label_width$}{:<place$}{:<9}",
                label(i),
                step.place(server),
                step.verb.to_string()
            );
            let target = wrapped(&broken(&step.target, width), width);
            let mut target = target.into_iter();
            let mut rows = vec![format!("{words}{}", target.next().unwrap_or_default())];
            rows.extend(target.map(|row| format!("{}{row}", " ".repeat(lead))));
            if let (Some(mark), Some(last)) = (&marks[i], rows.last_mut()) {
                last.push_str(&format!("  {mark}"));
            }
            rows.extend(
                under(i)
                    .iter()
                    .map(|row| format!("{}{row}", " ".repeat(lead))),
            );
            rows
        })
        .collect()
}

pub fn run_header(run: &Run) -> String {
    let state = match &run.over {
        None => "running",
        Some(Over::Refused(_)) => "not started",
        Some(Over::Silent) => "ended",
        Some(Over::Ended { ending, .. }) => match ending {
            Ending::Done => "done",
            Ending::Stopped => "stopped",
            Ending::Failed => "failed",
        },
    };
    let left = format!(" drydock ─ {} ─ {state}", action(&run.asked));
    right_aligned(&left, &subject(&run.asked))
}

pub fn run_bar(run: &Run) -> String {
    let tab = run.asked.tab();
    let bar = match (&run.over, run.view) {
        (None, _) if preparing(run) && run.stop == Stop::Asking => {
            "Stop before the first step?   y stop   n or Esc go on"
        }
        (None, _) if preparing(run) && run.stop == Stop::Asked => {
            "Stopping before the first step …   nothing has been changed"
        }
        (None, _) if preparing(run) && run.stop == Stop::AskedAgain => {
            "Waiting for the preparation to finish: nothing has been changed"
        }
        (None, _) if run.stop == Stop::Asking => "Stop after this step?   y stop   n or Esc go on",
        (None, _) if run.stop == Stop::Asked => {
            "Stopping after this step …   drydock never cuts a step halfway"
        }
        (None, _) if run.stop == Stop::AskedAgain => {
            "Waiting for this step to finish: drydock never cuts a step halfway"
        }
        (_, View::Details) => "d or Esc back to the run   Up/Down j/k scroll   ? help",
        (_, View::Output) => "l or Esc back to the run   Up/Down j/k scroll   ? help",
        (None, View::Steps) if preparing(run) => {
            "Ctrl-c stop before the first step   d details   l output   ? help"
        }
        (None, _) => "Ctrl-c stop after this step   d details   l output   ? help",
        (Some(Over::Refused(_)), _) => {
            return format!("r plan again   q back to {tab}   d details   l output   ? help");
        }
        (
            Some(Over::Ended {
                ending: Ending::Done,
                ..
            }),
            _,
        ) => return format!("Enter or q back to {tab}   d details   l output   ? help"),
        (Some(Over::Silent | Over::Ended { .. }), _) => {
            return format!("r run again   q back to {tab}   d details   l output   ? help");
        }
    };
    bar.to_owned()
}

// No step has started yet and drydock is still getting ready, with nothing recorded. A run with no
// preparation row (an app's) is getting ready until its first step starts.
fn preparing(run: &Run) -> bool {
    match run.prepare {
        Some(Mark::Started) => !run.leads_before_preparing(),
        None => run.marks.iter().all(|m| matches!(m, Mark::Waiting)),
        _ => false,
    }
}

pub fn run_rows(run: &Run) -> Vec<String> {
    let mut rows = vec![rule()];
    rows.extend(run.window(run_body(run)));
    rows
}

pub fn run_body(run: &Run) -> Vec<String> {
    if run.view == View::Output {
        return output_rows(run);
    }
    if run.view == View::Details {
        let mut rows = step_rows(
            &run.plan,
            run.asked.name(),
            RUN_LABEL,
            |i| run_label(run, i),
            |i| state_rows(run, i),
        );
        rows.extend(footnote_space(&run.plan));
        return rows;
    }
    // The preparation is no step of the plan: its mark is in the marks' column, and it has no number.
    let prepare: Vec<String> = run
        .prepare
        .iter()
        .map(|mark| format!("  {} prepare", mark.symbol()))
        .collect();
    let mut groups = step_row_groups(
        &run.plan,
        run.asked.name(),
        RUN_LABEL,
        |i| run_label(run, i),
        |i| match (&run.marks[i], &run.over) {
            (Mark::Started, None) => running_rows(run, i),
            _ => Vec::new(),
        },
    );
    // A step done before the preparation is drawn above its row.
    groups.insert(usize::from(run.leads_before_preparing()), prepare);
    let mut rows = groups.concat();
    rows.extend(footnote_space(&run.plan));
    let outcome = outcome_rows(run);
    if !outcome.is_empty() {
        rows.push(String::new());
        rows.extend(outcome);
    }
    if !run.notes.is_empty() {
        rows.push(String::new());
        let counts = format!("{} ran ", run.asked.name());
        for note in &run.notes {
            // The machine's count is the one note whose lines the output page lists.
            if note.starts_with(&counts) && (note.ends_with(" steps") || note.ends_with(" 1 step"))
            {
                rows.push(format!("  {note}   l lists them"));
            } else {
                rows.extend(indented(note));
            }
        }
    }
    rows
}

// The keys of the plan page or the run page, one to a row.
pub fn help_rows(page: &Page) -> Vec<String> {
    let views = [
        (
            "d",
            "details: each step's state and time; d or Esc goes back",
        ),
        (
            "l",
            "output: what each step's program said; l or Esc goes back",
        ),
    ];
    // A page that asks for a typed name takes the letters as text (all but `P` of a destroy with a
    // volume), so j and k do not scroll.
    let asks_name = matches!(page, Page::Review(review) if review.asks_name());
    let scroll = [
        (
            if asks_name { "Up/Down" } else { "Up/Down j/k" },
            "scroll a row",
        ),
        ("PgUp/PgDn", "scroll a page"),
        ("?", "this page; any key closes it"),
    ];
    // The tab the page was asked from, which it goes back to.
    let (back, run_back) = match page {
        Page::Review(review) => back_words(&review.asked),
        Page::Run(run) => back_words(&run.asked),
        _ => Default::default(),
    };
    let (keys, after): (Vec<(&str, &str)>, &str) = match page {
        Page::Review(review) if asks_name => {
            let enter = match review.names().as_slice() {
                [_, _] => "do the plan: the server's name, then the volume's name",
                [(_, true)] => "do the plan: the volume's name",
                _ => "do the plan: the server's name",
            };
            let mut keys = vec![("Enter", enter), ("Esc", back.as_str())];
            if let (true, Asked::Server(Action::Destroy { purge, .. })) =
                (review.offers_purge(), &review.asked)
            {
                keys.insert(
                    1,
                    (
                        "P",
                        if *purge {
                            "plan the destroy that keeps its volume again"
                        } else {
                            "plan the destroy that deletes its volume and all data on it too"
                        },
                    ),
                );
            }
            (
                keys,
                "Nothing is changed before the yes, which counts once the last row of the plan was on screen.",
            )
        }
        Page::Review(review) => {
            let mut keys = vec![(
                "y",
                "do the plan: the one yes (after the last row was on screen)",
            )];
            if review.offers_full_removal() {
                keys.push((
                    "P",
                    "plan the full removal, which deletes its data and login key too",
                ));
            }
            keys.push(("n or Esc", back.as_str()));
            (keys, "Nothing is changed before the yes.")
        }
        Page::Run(run) if run.over.is_none() => (
            vec![(
                "Ctrl-c",
                if preparing(run) {
                    "ask to stop before the first step; y stops, n or Esc goes on"
                } else {
                    "ask whether to stop after this step; y stops, n or Esc goes on"
                },
            )],
            "A step is never cut halfway: drydock waits for it to finish.",
        ),
        Page::Run(_) => (
            vec![
                (
                    "r",
                    "plan again, for a new plan and a new yes (not when done)",
                ),
                ("Enter or q", run_back.as_str()),
            ],
            "",
        ),
        _ => (Vec::new(), ""),
    };
    let on_a_run = matches!(page, Page::Run(_));
    let by_hand = matches!(page, Page::Run(run) if run_hand_steps(run) > 0);
    let mut rows = vec![rule(), "  Keys on this page".to_owned(), String::new()];
    rows.extend(
        keys.iter()
            .chain(views.iter().filter(|_| on_a_run))
            .chain(&scroll)
            .map(|(key, what)| format!("  {key:<13}{what}")),
    );
    if !after.is_empty() {
        rows.push(String::new());
        rows.extend(indented(after));
    }
    if by_hand {
        rows.push(String::new());
        rows.extend(indented(&format!(
            "{HAND} marks a step that is yours to do by hand: drydock does not run it."
        )));
    }
    let plan = match page {
        Page::Review(review) => review.shown.as_ref().map(|shown| &shown.plan),
        Page::Run(run) => Some(&run.plan),
        _ => None,
    };
    for line in plan.map(left_out_of_the_rows).unwrap_or_default() {
        rows.push(String::new());
        rows.extend(indented(line));
    }
    rows
}

// What the rows of this plan leave out: what drydock does with them that a row does not say.
fn left_out_of_the_rows(plan: &Plan) -> Vec<&'static str> {
    let mut lines = Vec::new();
    if plan.steps.iter().any(Step::learns_the_host_key) {
        lines.push("At the first login drydock learns the server's host key and records it.");
    }
    lines
}

// What each step's program said, under the step's own row; the steps that said nothing are left
// out.
fn output_rows(run: &Run) -> Vec<String> {
    let mut rows = Vec::new();
    for (i, lines) in run.output.iter().enumerate().filter(|(_, l)| !l.is_empty()) {
        let step = &run.plan.steps[i];
        let place = step.place(run.asked.name());
        let heading = format!("{place} {} {}", step.verb, step.target);
        let heading = wrapped(&broken(&heading, TEXT_WIDTH - 4), TEXT_WIDTH - 4);
        for (n, row) in heading.iter().enumerate() {
            rows.push(if n == 0 {
                format!("  {}  {row}", i + 1)
            } else {
                format!("     {row}")
            });
        }
        for line in lines {
            rows.extend(
                wrapped(&broken(line, TEXT_WIDTH - 4), TEXT_WIDTH - 4)
                    .iter()
                    .map(|row| format!("    {row}")),
            );
        }
    }
    if rows.is_empty() {
        rows.push("  No step has said anything yet.".to_owned());
    }
    rows
}

// The state of the step that runs, and for a move, which can take hours, the last that was said of
// how far it is.
fn running_rows(run: &Run, step: usize) -> Vec<String> {
    let mut rows = state_rows(run, step);
    if let (Asked::Volume(VolumeAction::Move { .. }), Some(said)) =
        (&run.asked, run.output[step].last())
    {
        let (.., width) = columns(&run.plan, run.asked.name(), RUN_LABEL);
        rows.extend(wrapped(&broken(said, width), width));
    }
    rows
}

// What a step's mark means, with the seconds it took, or has taken so far.
fn state_rows(run: &Run, step: usize) -> Vec<String> {
    if waits_by_hand(run, step) {
        return vec!["yours, by hand".to_owned()];
    }
    let span = run.spans[step];
    let over = run.over.is_some();
    let took = match (span.from, span.to) {
        (Some(from), Some(to)) => Some(to.saturating_sub(from)),
        _ => None,
    };
    let state = match (&run.marks[step], took) {
        (Mark::Waiting, _) if over => "not reached".to_owned(),
        (Mark::Waiting, _) => "waiting".to_owned(),
        (Mark::Started, _) if over => "was running when the run ended".to_owned(),
        (Mark::Started, _) => format!(
            "running, {} so far",
            seconds(run.clock.saturating_sub(span.from.unwrap_or(run.clock)))
        ),
        (Mark::Done, Some(took)) => format!("took {}", seconds(took)),
        (Mark::Done, None) => "done".to_owned(),
        (Mark::ByHand, _) => "yours, by hand".to_owned(),
        (Mark::Failed(message), took) => {
            let after = took.map_or(String::new(), |took| format!(" after {}", seconds(took)));
            format!("failed{after}: {message}")
        }
    };
    let (.., width) = columns(&run.plan, run.asked.name(), RUN_LABEL);
    wrapped(&broken(&state, width), width)
}

fn seconds(time: Duration) -> String {
    match time.as_secs() {
        s if s < 60 => format!("{s} s"),
        s => format!("{} min {} s", s / 60, s % 60),
    }
}

// What the run came to, in words; none while it is running.
fn outcome_rows(run: &Run) -> Vec<String> {
    let mut rows = match &run.over {
        None => return Vec::new(),
        Some(Over::Refused(message)) => indented(message),
        Some(Over::Silent) => unfinished(run, indented("The run ended without saying how.")),
        Some(Over::Ended { ending, .. }) => match ending {
            Ending::Done => {
                let ran = run.marks.iter().filter(|m| matches!(m, Mark::Done)).count();
                let by_hand = match run_hand_steps(run) {
                    0 => String::new(),
                    n => format!(" {n} by hand, marked {HAND}."),
                };
                vec![format!(
                    "  Done: {ran} of {} steps ran.{by_hand}",
                    run.marks.len()
                )]
            }
            Ending::Stopped => {
                let before = &run.marks[..run.marks.len().saturating_sub(1)];
                let when = match before.iter().rposition(|mark| matches!(mark, Mark::Done)) {
                    Some(i) => format!("after step {}", i + 1),
                    None => "before the first step".to_owned(),
                };
                let asked = if matches!(run.stop, Stop::Asked | Stop::AskedAgain) {
                    " at your word"
                } else {
                    ""
                };
                unfinished(run, indented(&format!("Stopped {when}{asked}.")))
            }
            Ending::Failed => {
                let failures = run
                    .marks
                    .iter()
                    .enumerate()
                    .flat_map(|(i, mark)| match mark {
                        Mark::Failed(message) => {
                            let mut lines = message.lines();
                            let first = lines.next().unwrap_or_default();
                            let mut rows = indented(&format!("Step {} failed: {first}", i + 1));
                            rows.extend(lines.flat_map(indented));
                            rows
                        }
                        _ => Vec::new(),
                    });
                unfinished(run, failures.collect())
            }
        },
    };
    if let (
        Some(Over::Ended {
            ending: Ending::Done,
            ..
        }),
        Some((words, _)),
    ) = (&run.over, removal_words(&run.asked))
    {
        rows.extend(indented(&format!("{words}.")));
    }
    if let Some(Over::Ended {
        read_back: Some(why),
        ..
    }) = &run.over
    {
        rows.extend(indented(&format!(
            "{} could not be read back: {why}",
            read_from(&run.asked)
        )));
    }
    rows
}

// Where the page of `asked` reads again what its run changed.
fn read_from(asked: &Asked) -> &'static str {
    match asked {
        Asked::Server(_) | Asked::Volume(_) => "1Password",
        Asked::Mac(_) => "this Mac",
    }
}

// What the keys that leave the plan or run page of `asked` say: the cancel, and the leave after a
// run.
fn back_words(asked: &Asked) -> (String, String) {
    let tab = asked.tab();
    (
        format!("cancel and go back to {tab}"),
        format!(
            "back to {tab}, read again from {} (Enter: when done)",
            read_from(asked)
        ),
    )
}

// What the marks say each step came to, as `1-2 done, 3 failed, 4-5 not reached`.
fn left_as_it_is(marks: &[Mark]) -> String {
    let kind = |mark: &Mark| match mark {
        Mark::Done => "done",
        Mark::ByHand => "left to you by hand",
        Mark::Failed(_) => "failed",
        Mark::Started => "running",
        Mark::Waiting => "not reached",
    };
    let mut groups: Vec<(usize, usize, &str)> = Vec::new();
    for (i, mark) in marks.iter().enumerate() {
        match groups.last_mut() {
            Some((_, last, said)) if *said == kind(mark) => *last = i + 1,
            _ => groups.push((i + 1, i + 1, kind(mark))),
        }
    }
    let groups: Vec<String> = groups
        .into_iter()
        .map(|(first, last, said)| {
            if first == last {
                format!("step {first} {said}")
            } else {
                format!("steps {first}-{last} {said}")
            }
        })
        .collect();
    groups.join(", ")
}

// A run that stopped, failed or ended without saying how: why, what is left as it is, whether a
// record was made (a record row done, such as a toolchain's lists; git's is no record), and what a
// run again does.
fn unfinished(run: &Run, mut rows: Vec<String>) -> Vec<String> {
    rows.extend(indented(&left_as_it_is(&run.marks)));
    let recorded = matches!(run.marks.last(), Some(Mark::Done))
        || (run.records_what_was_left() && matches!(run.marks.first(), Some(Mark::Done)))
        || run.plan.steps.iter().zip(&run.marks).any(|(step, mark)| {
            matches!(step.account, Account::OnePassword | Account::Server)
                && step.verb == Verb::Record
                && !step.records_git()
                && matches!(mark, Mark::Done)
        });
    rows.push(
        if recorded {
            "  Saved so far. Run again for the rest."
        } else {
            "  Run again for the rest."
        }
        .to_owned(),
    );
    rows
}
