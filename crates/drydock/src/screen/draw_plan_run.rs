//! What the plan page of a server action looks like.

use drydock_core::types::ServerName;

use crate::engine::plan::{Account, Plan, Step, Verb};

use super::Page;
use super::draw::{TEXT_WIDTH, broken, right_aligned, rule, wrapped};
use super::plan_run::{Review, heading};

// The step rows: a mark or number, the place, the verb, then the target wrapped under itself.
pub(super) const LEAD: usize = 26;
pub(super) const TARGET_WIDTH: usize = 50;

// The width of the place column and of what leads a step row, and what is left of the page for
// the target. A server's name is never cut: a name of 11 letters or more widens the column and the
// target gets that much less.
fn columns(plan: &Plan, server: &ServerName) -> (usize, usize, usize) {
    let longest = plan
        .steps
        .iter()
        .map(|step| step.account.place(server).chars().count() + 1)
        .max()
        .unwrap_or(0);
    let place = (LEAD - 15).max(longest);
    let lead = LEAD - 11 + place;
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

pub fn review_header(review: &Review) -> String {
    let left = format!(" drydock ─ {} ─ plan", heading(&review.action));
    match &review.shown {
        Some(shown) => match shown.plan.steps.len() {
            1 => right_aligned(&left, "1 step"),
            count => right_aligned(&left, &format!("{count} steps")),
        },
        None => left,
    }
}

pub fn review_bar(review: &Review) -> String {
    match &review.shown {
        None => "Ctrl-c quit".to_owned(),
        Some(_) => "n cancel   ? help".to_owned(),
    }
}

pub fn review_body(review: &Review) -> Vec<String> {
    let mut rows = Vec::new();
    let Some(shown) = &review.shown else {
        rows.extend([
            "  Reading 1Password and the accounts, read-only …".to_owned(),
            String::new(),
            "  Planning changes nothing of your servers or accounts.".to_owned(),
        ]);
        return rows;
    };
    for line in shown.plan.title.lines() {
        rows.extend(indented(line));
    }
    rows.push(String::new());
    rows.extend(step_rows(
        &shown.plan,
        review.action.name(),
        |i| format!("{}.", i + 1),
        |_| Vec::new(),
    ));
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
    rows.push(String::new());
    rows.extend(foot_rows(&shown.plan));
    rows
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
    let mut rows = indented(&format!("Hand steps: {}", hand_steps(plan)));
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
    server: &ServerName,
    label: impl Fn(usize) -> String,
    under: impl Fn(usize) -> Vec<String>,
) -> Vec<String> {
    step_row_groups(plan, server, label, under).concat()
}

// The rows of each step of `step_rows`, one group to a step.
fn step_row_groups(
    plan: &Plan,
    server: &ServerName,
    label: impl Fn(usize) -> String,
    under: impl Fn(usize) -> Vec<String>,
) -> Vec<Vec<String>> {
    let (place, lead, width) = columns(plan, server);
    plan.steps
        .iter()
        .enumerate()
        .map(|(i, step)| {
            let words = format!(
                "  {:<4}{:<place$}{:<9}",
                label(i),
                step.account.place(server),
                step.verb.to_string()
            );
            let target = wrapped(&broken(&step.target, width), width);
            let mut target = target.into_iter();
            let mut rows = vec![format!("{words}{}", target.next().unwrap_or_default())];
            rows.extend(target.map(|row| format!("{}{row}", " ".repeat(lead))));
            rows.extend(
                under(i)
                    .iter()
                    .map(|row| format!("{}{row}", " ".repeat(lead))),
            );
            rows
        })
        .collect()
}

// The keys of the plan page, one to a row.
pub fn help_rows(page: &Page) -> Vec<String> {
    let scroll = [
        ("Up/Down j/k", "scroll a row"),
        ("PgUp/PgDn", "scroll a page"),
        ("?", "this page; any key closes it"),
    ];
    let mut rows = vec![rule(), "  Keys on this page".to_owned(), String::new()];
    rows.push(format!(
        "  {:<13}{}",
        "n or Esc", "cancel and go back to Home"
    ));
    rows.extend(
        scroll
            .iter()
            .map(|(key, what)| format!("  {key:<13}{what}")),
    );
    rows.push(String::new());
    rows.extend(indented("Nothing is changed by this page."));
    let plan = match page {
        Page::Review(review) => review.shown.as_ref().map(|shown| &shown.plan),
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
