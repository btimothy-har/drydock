//! The screen as a person sees it: pages drawn into a fixed-size test terminal and compared as
//! text, and what each key and each message from a worker does.

mod agent;
mod app_addresses;
mod app_form;
mod app_page;
mod apps;
mod checks;
mod cloudflare;
mod cloudflare_row;
mod creating;
mod destroy;
mod first_start;
mod home;
mod local;
mod new_run;
mod new_server;
mod online;
mod orders;
mod pick;
mod pictures;
mod prepare_row;
mod scrolling;
mod select;
mod server_page;
mod storage;
mod svg;
mod tabs;
mod toolchain;
mod unlock;
mod views;
mod volume_attach;
mod volume_destroy;
mod volume_grow;
mod volume_move;
mod volume_new;
mod volumes;

#[path = "../support/mod.rs"]
mod support;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock::screen::{Home, Msg, Screen, Step};
use drydock_core::error::Error;
use drydock_core::process::Secret;
use ratatui::Terminal;
use ratatui::backend::TestBackend;

pub const VAULT: &str = "ops";
pub const FAILURE: &str = "1Password did not approve this Mac in 60 seconds; with several 1Password accounts, set OP_ACCOUNT in your shell";

pub fn rows(screen: &Screen, width: u16, height: u16) -> Vec<String> {
    let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
    terminal.draw(|frame| screen.draw(frame)).unwrap();
    let buffer = terminal.backend().buffer();
    (0..height)
        .map(|y| {
            let row: String = (0..width).map(|x| buffer[(x, y)].symbol()).collect();
            row.trim_end().to_owned()
        })
        .collect()
}

pub fn text(screen: &Screen) -> String {
    rows(screen, 80, 24).join("\n")
}

/// The profiles of a server's record, as words.
pub fn profiles(words: &[&str]) -> Vec<drydock_core::types::Profile> {
    (words.iter())
        .map(|word| drydock_core::types::Profile::try_from((*word).to_owned()).unwrap())
        .collect()
}

pub fn rule() -> String {
    "─".repeat(80)
}

// A header row of 79 columns: the left words, then `right` ending at the last column.
pub fn header(left: &str, right: &str) -> String {
    format!("{left:<width$}{right}", width = 79 - right.chars().count())
}

// A page of 80 by 24: `top` from row 0, blank rows, the rule on row 22, the key bar on row 23.
pub fn page(top: &[&str], bar: &str) -> String {
    let mut rows: Vec<String> = top.iter().map(|row| (*row).to_owned()).collect();
    rows.resize(22, String::new());
    rows.push(rule());
    rows.push(format!("  {bar}"));
    rows.join("\n")
}

pub fn key(code: KeyCode) -> KeyEvent {
    KeyEvent::new(code, KeyModifiers::NONE)
}

pub fn press(c: char) -> KeyEvent {
    key(KeyCode::Char(c))
}

pub fn ctrl(c: char) -> KeyEvent {
    KeyEvent::new(KeyCode::Char(c), KeyModifiers::CONTROL)
}

pub fn unlock() -> Screen {
    Screen::new(Home {
        vault: VAULT.to_owned(),
        servers: Vec::new(),
        note: None,
        defaults: None,
        ..Home::default()
    })
}

pub fn waiting(seconds: f64) -> Msg {
    Msg::Waiting(Duration::from_secs_f64(seconds))
}

pub fn failed(screen: &mut Screen) {
    screen.on(Msg::Unlocked(Err(Error::failure(FAILURE))));
}

pub fn found(screen: &mut Screen) {
    screen.on(Msg::Unlocked(Ok(Some(Home {
        vault: VAULT.to_owned(),
        ..Home::default()
    }))));
}

pub fn missing(screen: &mut Screen) {
    screen.on(Msg::Unlocked(Ok(None)));
}

pub fn type_text(screen: &mut Screen, text: &str) {
    for c in text.chars() {
        screen.key(press(c));
    }
}

pub fn is_quit(step: Step) -> bool {
    matches!(step, Step::Quit)
}

pub fn is_stay(step: Step) -> bool {
    matches!(step, Step::Stay)
}

// The text of a secret, through a private file: the only way out of a `Secret`.
pub fn reveal(secret: &Secret) -> String {
    static NEXT: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "drydock-screen-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    let path = dir.join("secret");
    secret.write_private(&path).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(dir).unwrap();
    text
}
