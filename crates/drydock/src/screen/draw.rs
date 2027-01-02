//! What each page looks like: rows of text in an area 80 wide and as high as the terminal, 24 at
//! least. Row 0 is the header, the row above the last a rule, the last the key bar; a page fills
//! what lies between.

use drydock_core::types::VolumeKind;
use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::style::{Modifier, Style};
use ratatui::text::Line;
use ratatui::widgets::Paragraph;

use crate::cloudflare;
use crate::op::SSH_KEY_ITEM;
use crate::operator::DEFAULT_SIZE;
use crate::vendor::Check;

use super::form::{CLOUDFLARE, Form, HINTS, LABELS, MASKED, REGION};
use super::{
    Agent, Cloudflare, Home, Page, Screen, Selected, Tab, Unlock, VolumeRow, draw_plan_run,
    draw_server,
};

const WIDTH: u16 = 80;
const LEAST_HEIGHT: u16 = 24;
pub(super) const TEXT_WIDTH: usize = 76;
pub(super) const VALUE_WIDTH: usize = 49;
pub(super) const BAR_WIDTH: usize = 78;

pub(super) fn chars(text: &str) -> usize {
    text.chars().count()
}

pub(super) fn rule() -> String {
    "─".repeat(WIDTH.into())
}

// `left`, then `right` ending at column 78, clipped on the right where it would not fit.
pub(super) fn right_aligned(left: &str, right: &str) -> String {
    if right.is_empty() {
        return left.to_owned();
    }
    let right = clipped(
        right,
        (usize::from(WIDTH) - 2).saturating_sub(chars(left)).max(1),
    );
    let gap = (usize::from(WIDTH) - 1)
        .saturating_sub(chars(left) + chars(&right))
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
    if area.width < WIDTH || area.height < LEAST_HEIGHT {
        let text = "drydock needs a terminal of at least 80 by 24";
        let shown: String = text.chars().take(area.width.into()).collect();
        frame.render_widget(Paragraph::new(shown), area);
        return;
    }
    let height = area.height;
    // The pick list alone uses a terminal wider than 80: its rows and both rules go to the width.
    let width = if matches!(screen.shown(), Page::Pick(_)) && !screen.help {
        area.width
    } else {
        WIDTH
    };
    let vault = format!("vault {}", screen.home.vault);
    // The header, what lies between it and the bottom rule, and the key bar.
    let (header, body, bar) = match screen.shown() {
        Page::Local => (
            tab_header(Tab::Local, "this Mac"),
            screen.local_rows(),
            screen.local_bar().to_owned(),
        ),
        Page::Profiles(list) => (list.header(), list.rows(), list.bar().to_owned()),
        Page::Address(page) => (page.header(), page.rows(), page.bar().to_owned()),
        Page::AddressList(list) => (list.header(), list.rows(), list.bar().to_owned()),
        Page::Storage(list) => (list.header(), list.rows(), list.bar().to_owned()),
        Page::Unlock(unlock) => (
            tab_header(Tab::Cloud, &vault),
            unlock_rows(unlock),
            "Tab local   r try again   q quit".to_owned(),
        ),
        Page::First(form) => (
            " drydock ─ first start".to_owned(),
            first_start_rows(form, &screen.home.vault, usize::from(height)),
            "Tab next field   Ctrl-s create   Esc quit".to_owned(),
        ),
        Page::Creating(form) => (
            " drydock ─ first start".to_owned(),
            creating_rows(form, &screen.home.vault),
            "Ctrl-c quit".to_owned(),
        ),
        Page::Home => (screen.server_page().or_else(|| screen.app_page())).unwrap_or_else(|| {
            let marked = screen.marked();
            (
                tab_header(Tab::Cloud, &vault),
                home_rows(screen, &marked, usize::from(height)),
                cloud_bar(screen, &marked).to_owned(),
            )
        }),
        Page::New(form) => (
            " drydock ─ new server".to_owned(),
            draw_server::form_rows(form),
            draw_server::form_bar(form).to_owned(),
        ),
        Page::NewApp(form) => (
            right_aligned(" drydock ─ add app", form.server.as_str()),
            {
                let mut rows = vec![rule()];
                rows.extend(draw_server::address_form_rows(
                    &form.fields,
                    form.name_typed(),
                ));
                rows
            },
            draw_server::address_form_bar(&form.fields, "review"),
        ),
        Page::Volume(form) => (
            draw_server::volume_form_header(form),
            draw_server::volume_form_rows(form),
            draw_server::volume_form_bar(form).to_owned(),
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
            draw_plan_run::run_bar(run),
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
            match screen.shown() {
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
    rows.resize(usize::from(height) - 2, Line::raw(""));
    rows.push(Line::raw("─".repeat(width.into())));
    rows.push(Line::styled(
        format!("  {bar}"),
        Style::new().add_modifier(Modifier::DIM),
    ));
    // Whatever a row holds, nothing is drawn right of the width or below the bar.
    frame.render_widget(
        Paragraph::new(rows),
        Rect::new(area.x, area.y, width, height),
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

fn first_start_rows(form: &Form, vault: &str, height: usize) -> Vec<String> {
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
        form.error.clone(),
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
    // The header, the bottom rule and the key bar are not the body's. Where the checks' reasons
    // leave too little room, the blank rows go, and then the line above the fields.
    if rows.len() > height - 3 {
        rows.retain(|row| !row.is_empty());
    }
    if rows.len() > height - 3 {
        rows.remove(1);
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
            "  The settings are recorded with region {} and server size {DEFAULT_SIZE};",
            form.values[REGION]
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

// The tabs, the one shown in brackets, and `right` ending at column 78, cut where the tabs leave
// no room. The tabs' words keep their columns whichever is shown.
fn tab_header(tab: Tab, right: &str) -> String {
    let tabs = match tab {
        Tab::Cloud => " drydock    [Cloud]   Local",
        Tab::Local => " drydock     Cloud   [Local]",
    };
    right_aligned(tabs, right)
}

// The keys of the marked row: each kind of row has its own.
fn cloud_bar(screen: &Screen, marked: &Selected) -> &'static str {
    match marked {
        Selected::Server(_) => {
            "Tab local   Enter open   n new   a add app   u update   D destroy   q quit"
        }
        Selected::App(..) => "Tab local   Enter open   n new   a add app   x remove app   q quit",
        Selected::NoServer => "Tab local   n new   q quit",
        Selected::Volume(name) => {
            let unheld = screen.home.unheld(name).is_some();
            match (unheld, !screen.home.servers_without_volume().is_empty()) {
                (true, true) => "Tab local   n new volume   a attach   g grow   D destroy   q quit",
                (true, false) => "Tab local   n new volume   g grow   D destroy   q quit",
                (false, _) => "Tab local   n new volume   m move   g grow   q quit",
            }
        }
        Selected::NoVolume => "Tab local   n new volume   q quit",
        Selected::Cloudflare if token_kept(screen) => {
            "Tab local   Enter open   r read domains again   q quit"
        }
        Selected::Cloudflare => "Tab local   Enter set token   r read domains again   q quit",
    }
}

// The rows of the Cloud tab besides its three tables: the header, the rule under it, the heads of
// the servers and volumes, the blank row after each of those, the bottom rule and the key bar.
const FIXED_ROWS: usize = 8;

// The volume rows a volumes table keeps however many servers there are, when it has as many.
const VOLUMES_LEAST: usize = 4;

// The sections under each other, then the note. The servers and the volumes share the rows the
// height leaves: the volumes take what the servers do not need, and at least VOLUMES_LEAST.
// A note longer than the rows the tables leave is cut, its last row ending in `…`.
fn home_rows(screen: &Screen, marked: &Selected, height: usize) -> Vec<String> {
    let home = &screen.home;
    let mut note = Vec::new();
    if let Some(text) = &home.note {
        note.push(String::new());
        note.extend(
            wrapped(&broken(text, TEXT_WIDTH), TEXT_WIDTH)
                .iter()
                .map(|row| format!("  {row}")),
        );
    }
    let servers = server_table(home, marked);
    let volumes = volume_table(&home.volumes, marked);
    let cloudflare = cloudflare_table(screen, marked);
    let room = height.saturating_sub(FIXED_ROWS + note.len());
    // The domains take the rows the two tables leave, and at least three: the tables then share
    // the rest as they do without Cloudflare.
    let cloudflare_limit = cloudflare
        .len()
        .min(room.saturating_sub(servers.len() + volumes.len()).max(3));
    let room = room.saturating_sub(cloudflare_limit);
    let volume_limit = volumes
        .len()
        .min(VOLUMES_LEAST.max(room.saturating_sub(servers.len())));
    let server_limit = room.saturating_sub(volume_limit).max(3);
    let note_room = height.saturating_sub(
        FIXED_ROWS + servers.len().min(server_limit) + volume_limit + cloudflare_limit,
    );
    if note.len() > note_room {
        note.truncate(note_room);
        if let Some(last) = note.last_mut() {
            *last = clipped(&format!("{last} …"), BAR_WIDTH);
        }
    }
    let mut rows = vec![rule(), table_row("SERVERS", "ADDRESS", "PORT", "STATE")];
    rows.extend(windowed(servers, server_limit));
    rows.push(String::new());
    rows.push(volume_row("VOLUMES", "SIZE", "KIND", "ATTACHED TO"));
    rows.extend(windowed(volumes, volume_limit));
    rows.push(String::new());
    rows.extend(windowed(cloudflare, cloudflare_limit));
    rows.extend(note);
    rows
}

// Cloudflare as the other sections are drawn: a heading line, which the mark stops on, with
// the token's state where they have their columns, then what the token sees, a line each.
fn cloudflare_table(screen: &Screen, marked: &Selected) -> Vec<String> {
    let kept = token_kept(screen);
    let state = match &screen.cloudflare {
        _ if kept => "token in 1Password",
        Some(Cloudflare::Unreadable(_)) => "no token · 1Password could not be read",
        _ => "no token",
    };
    let heading = format!("  {}{}", cell("CLOUDFLARE", 18), clipped(state, 58));
    let mut table = vec![marked_if(heading, *marked == Selected::Cloudflare)];
    let lines: Vec<String> = if screen.cloudflare_reading {
        vec!["reading the domains from Cloudflare …".to_owned()]
    } else if !kept {
        Vec::new()
    } else {
        match &screen.cloudflare {
            Some(Cloudflare::Domains(domains)) if domains.is_empty() => {
                vec!["No domains.".to_owned()]
            }
            Some(Cloudflare::Domains(domains)) => domains.iter().map(ToString::to_string).collect(),
            Some(Cloudflare::Refused(_)) => vec!["Cloudflare gave no domains".to_owned()],
            Some(Cloudflare::Unreadable(_)) => vec!["the item cannot be used".to_owned()],
            Some(Cloudflare::NotSet) | None => Vec::new(),
        }
    };
    table.extend(lines.iter().map(|line| format!("  {}", clipped(line, 76))));
    table
}

// Whether the Cloudflare row says the vault holds a token: what Cloudflare said last, else
// whether the listing showed the item. An item that could not be read is not one the listing
// showed when the read failed in 1Password itself.
fn token_kept(screen: &Screen) -> bool {
    match &screen.cloudflare {
        Some(Cloudflare::NotSet) => false,
        Some(Cloudflare::Unreadable(_)) | None => screen.home.cloudflare_item,
        Some(Cloudflare::Domains(_) | Cloudflare::Refused(_)) => true,
    }
}

pub(super) fn table_row(name: &str, address: &str, port: &str, state: &str) -> String {
    format!(
        "  {}{}{}{}",
        cell(name, 18),
        cell(address, 38),
        cell(port, 11),
        clipped(state, 11)
    )
}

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
        cell(kind, 14),
        clipped(server, 36)
    )
}

fn volume_table(volumes: &[VolumeRow], marked: &Selected) -> Vec<String> {
    if volumes.is_empty() {
        let row = "  No volumes yet.".to_owned();
        return vec![marked_if(row, *marked == Selected::NoVolume)];
    }
    volumes
        .iter()
        .map(|volume| {
            let server = instance_cut(volume.server.as_deref().unwrap_or("free"));
            let size = format!("{} GB", volume.size_gb);
            let row = volume_row(&volume.name, &size, kind_word(volume.kind), &server);
            let on = matches!(marked, Selected::Volume(name) if name.as_str() == volume.name);
            marked_if(row, on)
        })
        .collect()
}

// A volume on an instance only reads `instance <id>`, and an id is a uuid, longer than the column:
// the start of it names it. A server's name has no space, so it is never taken for one.
fn instance_cut(server: &str) -> String {
    match server.strip_prefix("instance ") {
        Some(id) => match id.char_indices().nth(8) {
            Some((end, _)) => format!("instance {}…", &id[..end]),
            None => server.to_owned(),
        },
        None => server.to_owned(),
    }
}

// `row` with `> ` in its two leading columns when it is the marked one.
fn marked_if(row: String, marked: bool) -> String {
    if marked {
        format!("> {}", &row[2..])
    } else {
        row
    }
}

fn server_table(home: &Home, marked: &Selected) -> Vec<String> {
    if home.servers.is_empty() {
        let row = "  No servers yet.".to_owned();
        return vec![marked_if(row, *marked == Selected::NoServer)];
    }
    let mut table = Vec::new();
    for server in &home.servers {
        let row = table_row(&server.name, &server.address, "", &server.state);
        let on_server = matches!(marked, Selected::Server(name) if name.as_str() == server.name);
        table.push(marked_if(row, on_server));
        table.push(format!(
            "  {}{}",
            " ".repeat(18),
            clipped(&server.profiles_line(), 58)
        ));
        for (i, app) in server.apps.iter().enumerate() {
            let branch = if i + 1 == server.apps.len() {
                '└'
            } else {
                '├'
            };
            let name = format!(" {branch} {}", app.name);
            let row = table_row(&name, &app.address, &app.port.to_string(), "");
            let on_app = matches!(marked, Selected::App(owner, this)
                if owner.as_str() == server.name && this.as_str() == app.name);
            table.push(marked_if(row, on_app));
            let beside = if branch == '└' { ' ' } else { '│' };
            for (i, service) in app.services.iter().enumerate() {
                let last = i + 1 == app.services.len();
                let branch = if last { '└' } else { '├' };
                let name = format!(" {beside}  {branch} {}", service.name);
                let port = service.port.to_string();
                table.push(table_row(&name, &service.address, &port, ""));
            }
        }
    }
    table
}

// `table` in at most `limit` rows: when it has more, the rows drawn run on from the first that
// keeps the marked one in view, and a last row counts the rest. `limit` is at least 3.
fn windowed(table: Vec<String>, limit: usize) -> Vec<String> {
    let marked_at = table.iter().position(|row| row.starts_with("> "));
    windowed_to(table, limit, marked_at)
}

// The same, with the row `last` kept in view.
pub(super) fn windowed_to(
    mut table: Vec<String>,
    limit: usize,
    last: Option<usize>,
) -> Vec<String> {
    if table.len() <= limit {
        return table;
    }
    let kept = limit - 1;
    let first = last.map_or(0, |at| at.saturating_sub(kept - 1));
    let hidden = table.len() - kept;
    let whereabouts = match first {
        0 => String::new(),
        above => format!(" ({above} above, {} below)", hidden - above),
    };
    table = table.split_off(first);
    table.truncate(kept);
    table.push(format!("  … {hidden} more rows{whereabouts}"));
    table
}
