//! What the new-server, add-app and volume forms and the pick list look like.

use super::addresses::LABEL_WIDTH;
use super::draw::{VALUE_WIDTH, chars, clipped, right_aligned, rule};
use super::draw_plan_run::indented;
use super::form::LABELS as FIRST_LABELS;
use super::new_app::{self, Fields};
use super::new_server::{LABELS, NewServer, PROFILES, STORAGE};
use super::pick::{Behind, Pick};
use super::volume_form::{KIND, SIZE, Shape, VolumeForm};

pub fn form_rows(form: &NewServer) -> Vec<String> {
    let mut rows = vec![rule()];
    for (i, label) in LABELS.iter().enumerate() {
        let shown = match i {
            STORAGE => form.storage_shown(),
            PROFILES => form.profiles_shown(),
            _ => {
                let value = &form.values[i];
                let skip = chars(value).saturating_sub(VALUE_WIDTH);
                let mut shown: String = value.chars().skip(skip).collect();
                if i == form.focus {
                    shown.push('_');
                } else if value.is_empty() {
                    shown = "(empty: the settings' default)".to_owned();
                }
                shown
            }
        };
        let lead = if i == form.focus { ">" } else { " " };
        rows.push(format!("{lead} {label:<10}{shown}"));
    }
    for note in [form.warning(), form.error.as_deref()]
        .into_iter()
        .flatten()
    {
        rows.push(String::new());
        rows.extend(indented(note));
    }
    rows
}

// The key that opens Vultr's list is named where it works: in Region and Size; the keys of the
// Storage row where it is, the digits of a size only with a new volume chosen.
pub fn form_bar(form: &NewServer) -> &'static str {
    match (form.focus, form.sizing()) {
        (0, _) => "Tab next field   Enter review   Esc cancel",
        (STORAGE, false) => "Tab next field   Space list   Enter review   Esc cancel",
        (STORAGE, true) => {
            "Tab next field   Space list   0-9 size in GB   Enter review   Esc cancel"
        }
        _ => "Tab next field   Space list   Enter review   Esc cancel",
    }
}

/// The rows of a form for an address that is called `name`.
pub fn address_form_rows(form: &Fields, name: &str) -> Vec<String> {
    let mut rows = Vec::new();
    for (i, label) in [form.name_label].iter().chain(&new_app::LABELS).enumerate() {
        let shown = match i {
            new_app::PRIVATE => form.addresses.private_shown(name),
            new_app::PUBLIC => form.addresses.public_shown(name),
            _ => {
                let value = &form.values[i];
                let skip = chars(value).saturating_sub(VALUE_WIDTH);
                let mut shown: String = value.chars().skip(skip).collect();
                if i == form.focus {
                    shown.push('_');
                }
                shown
            }
        };
        rows.push(format!("  {label:<LABEL_WIDTH$}{shown}"));
    }
    // What Enter was refused for, then why Public has no domains.
    for text in form
        .error
        .as_deref()
        .into_iter()
        .chain(form.addresses.why_no_domains())
    {
        rows.push(String::new());
        rows.extend(indented(text));
    }
    rows
}

// Space and the arrows are named only where they do something.
/// `enter` is what Enter does.
pub fn address_form_bar(form: &Fields, enter: &str) -> String {
    let keys = match form.keys_named() {
        (false, _) => "",
        (true, false) => "Space on/off   ",
        (true, true) => "Space on/off   ←/→ domain   ",
    };
    format!("Tab next field   {keys}Enter {enter}   Esc cancel")
}

pub fn volume_form_header(form: &VolumeForm) -> String {
    match &form.shape {
        Shape::New { .. } => " drydock ─ new volume".to_owned(),
        Shape::Attach { name, .. } => right_aligned(" drydock ─ attach volume", name.as_str()),
        Shape::Grow { name, .. } => right_aligned(" drydock ─ grow volume", name.as_str()),
        Shape::Move { name, .. } => right_aligned(" drydock ─ move volume", name.as_str()),
    }
}

/// The keys of the field in focus.
pub fn volume_form_bar(form: &VolumeForm) -> &'static str {
    match (&form.shape, form.focus) {
        (Shape::New { .. }, SIZE) => "Tab next field   0-9 size in GB   Enter review   Esc cancel",
        (Shape::New { .. }, KIND) => "Tab next field   Space/←/→ pick   Enter review   Esc cancel",
        (Shape::New { .. }, _) => "Tab next field   Enter review   Esc cancel",
        (Shape::Move { targets, .. }, _) if targets.is_empty() => "Esc cancel",
        (Shape::Attach { .. } | Shape::Move { .. }, _) => {
            "Space/←/→ pick   Enter review   Esc cancel"
        }
        (Shape::Grow { .. }, _) => "0-9 size in GB   Enter review   Esc cancel",
    }
}

pub fn volume_form_rows(form: &VolumeForm) -> Vec<String> {
    let mut rows = vec![rule()];
    for (label, shown) in form.fields() {
        let value = if label == "Name" {
            // A name typed wider than its column shows its end, where the typing is.
            shown
                .chars()
                .skip(chars(&shown).saturating_sub(VALUE_WIDTH))
                .collect()
        } else {
            clipped(&shown, VALUE_WIDTH)
        };
        rows.push(format!("  {label:<10}{value}"));
    }
    if let Shape::New { .. } = &form.shape {
        rows.push(String::new());
        rows.push("  On no server yet. Only a server in the same region can have it.".to_owned());
    }
    if let Shape::Move {
        volume, targets, ..
    } = &form.shape
    {
        rows.push(String::new());
        rows.extend(indented(&if targets.is_empty() {
            format!(
                "There is no free volume in {}, the region of {}. Make one first, with n on a row of the volumes: a new one, with room for all that is on this one.",
                volume.region, volume.name
            )
        } else {
            "The volume it goes to has to be new and empty: one that was used before is refused."
                .to_owned()
        }));
    }
    if let Some(error) = &form.error {
        rows.push(String::new());
        rows.extend(indented(error));
    }
    rows
}

pub fn pick_header(pick: &Pick) -> String {
    let (form, field) = match &pick.form {
        Behind::New(_) => ("new server", LABELS[pick.field()]),
        Behind::First(_) => ("first start", FIRST_LABELS[pick.field()]),
    };
    format!(" drydock ─ {form} ─ {}", field.to_lowercase())
}

pub fn pick_bar(pick: &Pick) -> &'static str {
    match pick.shown {
        None => "Esc back to the form   Ctrl-c quit",
        Some(_) => "Up/Down move   Enter pick   Esc back to the form   Ctrl-c quit",
    }
}

// The rows of the list a table can hold; a longer list shows one row less, for the line that
// says how many are out of sight.
const LIST_ROWS: usize = 18;

// `width` is the page's: 80, or the terminal's when it is wider; a row goes to 2 columns short.
pub fn pick_rows(pick: &Pick, width: usize) -> Vec<String> {
    let mut rows = vec!["─".repeat(width)];
    let Some(shown) = &pick.shown else {
        rows.push(format!("  Reading Vultr's {}, read-only …", pick.what()));
        rows.push(String::new());
        rows.push("  Nothing of your servers or accounts is changed.".to_owned());
        return rows;
    };
    rows.push(format!("  Vultr's {}", pick.what()));
    rows.push(String::new());
    let now = pick.value();
    let default = pick.default_of();
    // Each group's id column is 16 wide, or two wider than the group's longest id (Dedicated CPU
    // ids are long, and must not push the other groups' notes to the right).
    let id_width_of = |group| {
        shown
            .rows
            .iter()
            .filter(|row| row.group == group)
            .map(|row| row.id.chars().count() + 2)
            .fold(16, usize::max)
    };
    // The group's name is a line of its own above the group's first row; the cursor is on rows only.
    // `owners` is the group of each line, to name the group again when a window starts inside it.
    let heading = |name: &str| format!("  ── {name} ──");
    let mut table: Vec<String> = Vec::new();
    let mut owners: Vec<Option<&str>> = Vec::new();
    let mut group = None;
    let mut id_width = id_width_of(None);
    let mut cursor_line = 0;
    for (i, row) in shown.rows.iter().enumerate() {
        if row.group != group {
            group = row.group;
            id_width = id_width_of(group);
            if let Some(name) = group {
                table.push(heading(name));
                owners.push(group);
            }
        }
        let tag = match (row.id == now, default.as_deref() == Some(row.id.as_str())) {
            (true, true) => "  (now, default)",
            (true, false) => "  (now)",
            (false, true) => "  (default)",
            (false, false) => "",
        };
        let arrow = if i == shown.cursor {
            cursor_line = table.len();
            "> "
        } else {
            "  "
        };
        owners.push(group);
        // A row too long for the page loses the end of its note, never its tag.
        let front = format!("{arrow}{:<id_width$}", row.id);
        let room = (width - 2).saturating_sub(chars(&front) + chars(tag));
        table.push(format!("{front}{}{tag}", clipped(&row.note, room.max(1))));
    }
    if table.len() > LIST_ROWS {
        // As Home's table: the window ends on the cursor once it is past the first rows.
        let kept = LIST_ROWS - 1;
        let first = cursor_line.saturating_sub(kept - 1);
        let hidden = table.len() - kept;
        let whereabouts = match first {
            0 => String::new(),
            above => format!(" ({above} above, {} below)", hidden - above),
        };
        table = table.split_off(first);
        table.truncate(kept);
        // A window that starts on a row of a group whose heading is above it starts with that
        // heading instead: that row is out of sight, and the counts above stay as they are.
        if first > 0
            && owners[first] == owners[first - 1]
            && let Some(name) = owners[first]
        {
            table[0] = heading(name);
        }
        table.push(format!("  … {hidden} more rows{whereabouts}"));
    }
    rows.extend(table);
    rows
}
