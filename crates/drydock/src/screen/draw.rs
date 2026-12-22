//! What each page looks like: rows of text at fixed places in an 80 by 24 area. Row 0 is the
//! header, row 22 a rule, row 23 the key bar; a page fills what lies between.

use drydock_core::types::VolumeKind;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::cloudflare;
use crate::op::SSH_KEY_ITEM;
use crate::operator::{DEFAULT_REGION, DEFAULT_SIZE};
use crate::vendor::Check;

use super::form::{CLOUDFLARE, Form, HINTS, LABELS, MASKED};
use super::{Agent, Home, Page, Screen, Selected, Unlock, VolumeRow, draw_plan_run, draw_server};

const WIDTH: u16 = 80;
const HEIGHT: u16 = 24;
pub(super) const TEXT_WIDTH: usize = 76;
pub(super) const VALUE_WIDTH: usize = 49;
pub(super) const BAR_WIDTH: usize = 78;

pub(super) fn chars(text: &str) -> usize {
    text.chars().count()
}

pub(super) fn rule() -> String {
    "─".repeat(WIDTH.into())
}

// `left`, then `right` ending at column 78.
pub(super) fn right_aligned(left: &str, right: &str) -> String {
    if right.is_empty() {
        return left.to_owned();
    }
    let gap = (usize::from(WIDTH) - 1)
        .saturating_sub(chars(left) + chars(right))
        .max(1);
    format!("{left}{}{right}", " ".repeat(gap))
}

// Words kept whole on rows of at most `width` characters.
pub(super) fn wrapped(text: &str, width: usize) -> Vec<String> {
    let mut rows: Vec<String> = Vec::new();
    for word in text.split_whitespace() {
        match rows.last_mut() {
            Some(row) if chars(row) + 1 + chars(word) <= width => {
                row.push(' ');
                row.push_str(word);
            }
            _ => rows.push(word.to_owned()),
        }
    }
    rows
}

// `text` cut to `width` characters, with `…` where it was cut.
pub(super) fn clipped(text: &str, width: usize) -> String {
    if chars(text) > width {
        let kept: String = text.chars().take(width - 1).collect();
        format!("{kept}…")
    } else {
        text.to_owned()
    }
}

// `text` in a column `width` wide that always keeps a gap before the next one.
fn cell(text: &str, width: usize) -> String {
    format!("{:<width$}", clipped(text, width - 1))
}

pub fn screen(screen: &Screen, frame: &mut Frame) {
    let area = frame.area();
    if area.width < WIDTH || area.height < HEIGHT {
        let text = "drydock needs a terminal of at least 80 by 24";
        let shown: String = text.chars().take(area.width.into()).collect();
        frame.render_widget(Paragraph::new(shown), area);
        return;
    }
    // The pick list alone uses a terminal wider than 80: its rows and both rules go to the width.
    let width = if matches!(screen.page, Page::Pick(_)) && !screen.help {
        area.width
    } else {
        WIDTH
    };
    // The header, what lies between it and the bottom rule, and the key bar.
    let (header, body, bar) = match &screen.page {
        Page::Unlock(unlock) => (
            vault_header(&screen.home),
            unlock_rows(unlock),
            "r try again   q quit".to_owned(),
        ),
        Page::First(form) => (
            " drydock ─ first start".to_owned(),
            first_start_rows(form, &screen.home.vault),
            "Tab next field   Ctrl-s create   Esc quit".to_owned(),
        ),
        Page::Creating(form) => (
            " drydock ─ first start".to_owned(),
            creating_rows(form, &screen.home.vault),
            "Ctrl-c quit".to_owned(),
        ),
        Page::Home => {
            let marked = screen.selected();
            let bar = match &marked {
                Some(Selected::Server(_)) => {
                    "Up/Down select   a add app   t toolchain   D destroy   c Cloudflare   q quit"
                }
                Some(_) => {
                    "Up/Down select   n new server   a add app   x remove   c Cloudflare   q quit"
                }
                None => "n new server   c Cloudflare   q quit",
            };
            (
                vault_header(&screen.home),
                home_rows(&screen.home, marked.as_ref()),
                bar.to_owned(),
            )
        }
        Page::New(form) => (
            " drydock ─ new server".to_owned(),
            draw_server::form_rows(form),
            draw_server::form_bar(form).to_owned(),
        ),
        Page::NewApp(form) => (
            format!(" drydock ─ add app to \"{}\"", form.server),
            draw_server::app_form_rows(form),
            draw_server::app_form_bar(form).to_owned(),
        ),
        Page::Pick(pick) => (
            draw_server::pick_header(pick),
            draw_server::pick_rows(pick, usize::from(width)),
            draw_server::pick_bar(pick).to_owned(),
        ),
        Page::Review(review) => (
            draw_plan_run::review_header(review),
            draw_plan_run::review_rows(review),
            draw_plan_run::review_bar(review),
        ),
        Page::Run(run) => (
            draw_plan_run::run_header(run),
            draw_plan_run::run_rows(run),
            draw_plan_run::run_bar(run).to_owned(),
        ),
        Page::Agent(agent) => (agent.header(), agent.rows(), Agent::BAR.to_owned()),
        Page::Cloudflare(page) => (
            page.header(),
            page.rows(&screen.home.vault),
            page.bar().to_owned(),
        ),
    };
    let (body, bar) = if screen.help {
        (
            match &screen.page {
                Page::Agent(_) => Agent::help_rows(),
                page => draw_plan_run::help_rows(page),
            },
            "Any key closes this page".to_owned(),
        )
    } else {
        (body, bar)
    };
    let mut rows = vec![Line::styled(
        header,
        Style::new().add_modifier(Modifier::BOLD),
    )];
    rows.extend(body.into_iter().map(Line::raw));
    rows.resize(usize::from(HEIGHT) - 2, Line::raw(""));
    rows.push(Line::raw("─".repeat(width.into())));
    rows.push(Line::styled(
        format!("  {bar}"),
        Style::new().add_modifier(Modifier::DIM),
    ));
    // Whatever a row holds, nothing is drawn right of the width or below row 23.
    frame.render_widget(
        Paragraph::new(rows),
        Rect::new(area.x, area.y, width, HEIGHT),
    );
}

fn unlock_rows(unlock: &Unlock) -> Vec<String> {
    let mut rows = vec![rule(), "  Unlocking".to_owned(), String::new()];
    match unlock {
        Unlock::Waiting(left) => {
            let waiting = "  Waiting for 1Password to approve this Mac …";
            rows.push(match left {
                Some(seconds) => right_aligned(waiting, &format!("({seconds} s left)")),
                None => waiting.to_owned(),
            });
        }
        Unlock::Failed(message) => {
            rows.extend(
                wrapped(message, TEXT_WIDTH)
                    .iter()
                    .map(|row| format!("  {row}")),
            );
        }
    }
    rows.push(String::new());
    rows.extend([
        "  One approval: drydock reads the operator item, your vendor credentials.".to_owned(),
        "  After that: reads of the vault, checks and writes.".to_owned(),
    ]);
    rows
}

fn first_start_rows(form: &Form, vault: &str) -> Vec<String> {
    let mut rows = vec![rule()];
    rows.extend([
        format!("  Not set up in vault \"{vault}\". Paste the values below."),
        String::new(),
    ]);
    for (i, label) in LABELS.iter().enumerate() {
        let value = &form.values[i];
        let typed: String = if MASKED.contains(&i) {
            "•".repeat(chars(value))
        } else {
            value.clone()
        };
        let skip = chars(&typed).saturating_sub(VALUE_WIDTH);
        let mut shown: String = typed.chars().skip(skip).collect();
        if i == form.focus {
            shown.push('_');
        } else if value.is_empty() {
            shown = HINTS[i].to_owned();
        }
        rows.push(format!("  {label:<26}{shown}"));
    }
    if !form.checks.is_empty() {
        rows.push(String::new());
        rows.extend(check_rows(&form.checks));
        rows.push(String::new());
        rows.push(
            "  Nothing was written to 1Password. Fix what failed, then press Ctrl-s.".to_owned(),
        );
    }
    for note in [
        (!form.missing.is_empty()).then(|| format!("Still empty: {}", form.missing.join(", "))),
        form.failure
            .as_ref()
            .map(|why| format!("The first start stopped: {why}")),
    ]
    .into_iter()
    .flatten()
    {
        rows.push(String::new());
        rows.extend(
            wrapped(&note, TEXT_WIDTH)
                .iter()
                .map(|row| format!("  {row}")),
        );
    }
    rows
}

fn creating_rows(form: &Form, vault: &str) -> Vec<String> {
    let mut rows = vec![rule()];
    if form.checks.is_empty() {
        rows.push("  Checking each credential, read-only …".to_owned());
        rows.push(String::new());
        rows.push("  Nothing is written until every check is ok.".to_owned());
        return rows;
    }
    rows.extend(check_rows(&form.checks));
    rows.extend([
        String::new(),
        "  Making the operator item …".to_owned(),
        String::new(),
        if !form.values[CLOUDFLARE].is_empty() {
            format!(
                "  The settings, \"{SSH_KEY_ITEM}\", \"{}\", then the operator item,",
                cloudflare::ITEM
            )
        } else {
            format!("  The settings, the SSH Key item \"{SSH_KEY_ITEM}\", then the operator item,")
        },
        format!("  in vault \"{vault}\"."),
        "  1Password may ask once more.".to_owned(),
        String::new(),
        format!(
            "  The settings are recorded with region {DEFAULT_REGION} and server size {DEFAULT_SIZE};"
        ),
        "  change them in the settings item in 1Password.".to_owned(),
    ]);
    rows
}

// `text` with every word wider than `width` cut into words of `width`: `wrapped` keeps words
// whole, and a typed name can be longer than a row.
pub(super) fn broken(text: &str, width: usize) -> String {
    let words = text.split(' ').flat_map(|word| {
        let letters: Vec<char> = word.chars().collect();
        letters
            .chunks(width)
            .map(|chunk| chunk.iter().collect::<String>())
            .collect::<Vec<_>>()
    });
    words.collect::<Vec<_>>().join(" ")
}

// A heading and a row per check: `ok` and its note, or `✗` and the reason wrapped under itself.
pub(super) fn check_rows(lines: &[Check]) -> Vec<String> {
    let mut rows = vec!["  Checking each credential, read-only:".to_owned()];
    for Check { what, outcome } in lines {
        let (mark, text) = match outcome {
            Ok(note) => ("ok   ", note),
            Err(reason) => ("✗ ", reason),
        };
        let lead = format!("   {what:<15}{mark}");
        let indent = " ".repeat(chars(&lead));
        let width = TEXT_WIDTH - chars(&lead);
        for (i, row) in wrapped(&broken(text, width), width).iter().enumerate() {
            rows.push(format!("{}{row}", if i == 0 { &lead } else { &indent }));
        }
    }
    rows
}

fn vault_header(home: &Home) -> String {
    right_aligned(" drydock", &format!("vault {}", home.vault))
}

fn home_rows(home: &Home, marked: Option<&Selected>) -> Vec<String> {
    let mut rows = vec![rule()];
    let volumes = volume_rows(&home.volumes);
    let mut note = Vec::new();
    if let Some(text) = &home.note {
        note.push(String::new());
        note.extend(
            wrapped(&broken(text, TEXT_WIDTH), TEXT_WIDTH)
                .iter()
                .map(|row| format!("  {row}")),
        );
    }
    // The volumes and the note come out of the servers' room, so that neither is cut off the
    // page; with no volume the table has all its rows, as it always had.
    let taken = if volumes.is_empty() {
        0
    } else {
        volumes.len() + note.len()
    };
    rows.extend(server_rows(
        home,
        marked,
        TABLE_ROWS.saturating_sub(taken).max(3),
    ));
    rows.extend(volumes);
    rows.extend(note);
    rows
}

fn table_row(name: &str, address: &str, port: &str, state: &str) -> String {
    format!(
        "  {}{}{}{}",
        cell(name, 18),
        cell(address, 38),
        cell(port, 11),
        clipped(state, 11)
    )
}

// The rows that fit between Home's head row and the rule, shared by the servers table and the
// volumes table under it.
const TABLE_ROWS: usize = 19;

// The volumes shown before a row says how many more there are.
const VOLUMES_SHOWN: usize = 4;

// A volume's kind in the only words it is shown in.
pub(super) fn kind_word(kind: VolumeKind) -> &'static str {
    match kind {
        VolumeKind::Performance => "performance",
        VolumeKind::Standard => "standard",
    }
}

fn volume_row(name: &str, size: &str, kind: &str, server: &str) -> String {
    format!(
        "  {}{}{}{}",
        cell(name, 18),
        cell(size, 10),
        cell(kind, 13),
        clipped(server, 37)
    )
}

// A blank row, the head, a row for each of the first VOLUMES_SHOWN volumes and a row counting the
// rest; none of them when there is no volume.
fn volume_rows(volumes: &[VolumeRow]) -> Vec<String> {
    if volumes.is_empty() {
        return Vec::new();
    }
    let mut rows = vec![
        String::new(),
        volume_row("VOLUME", "SIZE", "KIND", "SERVER"),
    ];
    for volume in volumes.iter().take(VOLUMES_SHOWN) {
        let server = volume.server.as_deref().unwrap_or("free");
        let size = format!("{} GB", volume.size_gb);
        rows.push(volume_row(
            &volume.name,
            &size,
            kind_word(volume.kind),
            server,
        ));
    }
    if volumes.len() > VOLUMES_SHOWN {
        rows.push(format!(
            "  … {} more volumes",
            volumes.len() - VOLUMES_SHOWN
        ));
    }
    rows
}

// The row with `> ` in its two leading columns.
fn arrowed(row: String) -> String {
    format!("> {}", &row[2..])
}

fn server_rows(home: &Home, marked: Option<&Selected>, limit: usize) -> Vec<String> {
    let mut table = Vec::new();
    for server in &home.servers {
        let row = table_row(&server.name, &server.address, "", &server.state);
        let on_server =
            matches!(marked, Some(Selected::Server(name)) if name.as_str() == server.name);
        table.push(if on_server { arrowed(row) } else { row });
        table.push(format!(
            "  {}{}",
            " ".repeat(18),
            clipped(&format!("profiles: {}", server.profiles), 58)
        ));
        for (i, app) in server.apps.iter().enumerate() {
            let branch = if i + 1 == server.apps.len() {
                '└'
            } else {
                '├'
            };
            let name = format!(" {branch} {}", app.name);
            let row = table_row(&name, &app.address, &app.port.to_string(), &app.state);
            let on_app = matches!(marked, Some(Selected::App(owner, this))
                if owner.as_str() == server.name && this.as_str() == app.name);
            table.push(if on_app { arrowed(row) } else { row });
        }
    }
    if table.is_empty() {
        table.push("  No servers yet.".to_owned());
    }
    if table.len() > limit {
        // The lines drawn run on from the first that keeps the marked one in view.
        let kept = limit - 1;
        let marked_at = table.iter().position(|row| row.starts_with("> "));
        let first = marked_at.map_or(0, |at| at.saturating_sub(kept - 1));
        let hidden = table.len() - kept;
        let whereabouts = match first {
            0 => String::new(),
            above => format!(" ({above} above, {} below)", hidden - above),
        };
        table = table.split_off(first);
        table.truncate(kept);
        table.push(format!("  … {hidden} more rows{whereabouts}"));
    }
    let mut rows = vec![table_row("SERVER / APP", "ADDRESS", "PORT", "STATE")];
    rows.extend(table);
    rows
}
