//! The pictures of the manual: pages of the screen, each opened with the keys a person presses,
//! over made-up data.

use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

use crossterm::event::KeyCode;
use drydock::engine::{Installed, ThisMac, free_port};
use drydock::model::{ServerFile, ServerLists};
use drydock::op::environments::Environment;
use drydock::remote::HeldLists;
use drydock::screen::{Cloudflare, Home, Msg, Screen, ServerAnswer, Step, Toolchain};
use drydock::store::{MemoryStore, Store, VolumeWrite, Want, Write};
use drydock_core::types::{EnvironmentId, Profile, ServerName, VolumeName, Zone};
use serde_json::{Value, json};

use super::local::{mac, on_local};
use super::svg::picture;
use super::*;

/// Every picture: the name of its file in `docs/pictures/`, and the page it shows.
fn pictures() -> Vec<(&'static str, Screen)> {
    vec![
        ("first-start", first_start()),
        ("cloud", cloud()),
        ("new-server", new_server()),
        ("server", server_page()),
        ("new-volume", new_volume()),
        ("move-volume", move_volume()),
        ("new-app", new_app()),
        ("app-addresses", app_addresses()),
        ("app-secrets", app_secrets()),
        ("profiles", profiles_of_a_server()),
        ("local", local()),
    ]
}

// 29 Nov 2026.
const PINNED: u64 = 1_795_910_400;

/// What the program reads of a vault with these servers, each with its apps, and these volumes.
fn home_of(servers: &[(&str, Value)], volumes: &[(&str, Value)]) -> Home {
    let store = MemoryStore::new();
    store.load(&Want::default()).unwrap();
    store.save_settings(&support::settings()).unwrap();
    for (name, apps) in servers {
        let mut record: Value = serde_json::from_str(support::SERVER).unwrap();
        record["apps"] = apps.clone();
        let write = Write {
            server: ServerName::try_from((*name).to_owned()).unwrap(),
            record: ServerFile::parse(&record.to_string()).unwrap(),
            state: Some(support::volume_state(1, "l")),
        };
        store.write(write).unwrap();
    }
    for (name, record) in volumes {
        let write = VolumeWrite {
            volume: VolumeName::try_from((*name).to_owned()).unwrap(),
            record: serde_json::from_value(record.clone()).unwrap(),
            state: Some(support::volume_state(1, "l")),
        };
        store.write_volume(write).unwrap();
    }
    Home {
        cloudflare_item: true,
        ..Home::read(&store, "drydock").unwrap()
    }
}

fn volume(size_gb: u32, kind: &str, server: Option<&str>) -> Value {
    let mut record = json!({
        "region": "sgp", "size_gb": size_gb, "kind": kind, "mount_id": "sgp-0123456789abcd",
    });
    if let Some(server) = server {
        record["instance"] = json!("i-1");
        record["server"] = json!(server);
    }
    record
}

/// The server test1 with these apps and the volume test1-data.
fn with_test1(apps: Value) -> Home {
    home_of(
        &[("test1", apps)],
        &[("test1-data", volume(50, "performance", Some("test1")))],
    )
}

/// The app web with both addresses, at the port that the form offers on test1.
fn web() -> Value {
    let test1 = ServerName::try_from("test1".to_owned()).unwrap();
    let port = u32::from(free_port(&test1, []).unwrap());
    json!({"port": port, "private": "web", "public": "web.example.com", "secrets": []})
}

fn press_all(screen: &mut Screen, codes: &[KeyCode]) {
    for code in codes {
        screen.key(key(*code));
    }
}

/// What a read finds of test1's toolchain.
fn toolchain() -> Toolchain {
    Toolchain {
        installed: Some(Installed {
            at: Some("23 Dec 15:27".to_owned()),
            nixpkgs_date: Some(PINNED),
        }),
        lists: HeldLists::Recorded(ServerLists {
            profiles: vec![Profile::Desk],
            packages: vec![],
        }),
    }
}

fn domains() -> Msg {
    let domains = ["example.com", "example.org"]
        .map(|name| Zone::try_from(name.to_owned()).unwrap())
        .to_vec();
    Msg::CloudflareRead {
        fresh: false,
        answer: Cloudflare::Domains(domains),
    }
}

fn first_start() -> Screen {
    let mut screen = Screen::new(Home {
        vault: "drydock".to_owned(),
        ..Home::default()
    });
    screen.on(Msg::Unlocked(Ok(None)));
    for (i, value) in [
        "a-vultr-api-key",
        "sgp",
        "servers",
        "client-id",
        "client-secret",
    ]
    .iter()
    .enumerate()
    {
        if i > 0 {
            screen.key(key(KeyCode::Tab));
        }
        type_text(&mut screen, value);
    }
    screen
}

fn cloud() -> Screen {
    let mut screen = shown(with_test1(json!({"web": web()})));
    for login in screen.take_checks() {
        screen.on(Msg::ServerChecked(
            login.read,
            login.server,
            Ok(toolchain()),
        ));
    }
    screen.on(domains());
    screen
}

/// The screen once the unlock read `home`, in the vault drydock.
fn shown(home: Home) -> Screen {
    let mut screen = Screen::new(Home::default());
    screen.on(Msg::Unlocked(Ok(Some(home))));
    screen
}

fn new_server() -> Screen {
    let mut screen = shown(home_of(&[], &[]));
    screen.key(press('n'));
    type_text(&mut screen, "test1");
    // Storage: a new volume, of 50 GB.
    press_all(&mut screen, &[KeyCode::Tab; 3]);
    screen.key(press(' '));
    press_all(&mut screen, &[KeyCode::Down, KeyCode::Enter]);
    press_all(&mut screen, &[KeyCode::Backspace; 2]);
    type_text(&mut screen, "50");
    screen
}

/// The page of test1, whose updates need a restart.
fn server_page() -> Screen {
    let mut screen = shown(with_test1(json!({"web": web()})));
    let Step::ReadServer(login) = screen.key(key(KeyCode::Enter)) else {
        panic!("the page reads its server");
    };
    let system = r#"{"version":1,"restart":{"due":true,"packages":["linux-image-virtual"]},"tailscale_version":"1.106.4"}"#;
    let answer = ServerAnswer {
        toolchain: toolchain(),
        system: Some(serde_json::from_str(system).unwrap()),
    };
    screen.on(Msg::ServerRead(login.read, Ok(answer)));
    screen
}

fn new_volume() -> Screen {
    let mut screen = shown(home_of(&[], &[]));
    screen.key(key(KeyCode::Down));
    screen.key(press('n'));
    type_text(&mut screen, "data");
    screen.key(key(KeyCode::Tab));
    press_all(&mut screen, &[KeyCode::Backspace; 2]);
    type_text(&mut screen, "50");
    screen
}

fn move_volume() -> Screen {
    let mut screen = shown(home_of(
        &[("test1", json!({}))],
        &[
            ("data", volume(200, "performance", Some("test1"))),
            ("data-2", volume(50, "performance", None)),
        ],
    ));
    screen.key(key(KeyCode::Down));
    screen.key(press('m'));
    screen
}

fn new_app() -> Screen {
    let mut screen = shown(with_test1(json!({})));
    screen.key(press('a'));
    screen.on(domains());
    type_text(&mut screen, "web");
    press_all(&mut screen, &[KeyCode::Tab; 3]);
    screen.key(press(' '));
    screen
}

/// The page of `web`, the app web on test1.
fn opened(web: Value) -> Screen {
    let mut screen = shown(with_test1(json!({"web": web})));
    press_all(&mut screen, &[KeyCode::Down, KeyCode::Enter]);
    screen
}

fn app_addresses() -> Screen {
    let mut web = web();
    let next = web["port"].as_u64().unwrap() + 1;
    web["services"] = json!({"admin": {"port": next, "private": "web-admin"}});
    let mut screen = opened(web);
    screen.key(press('a'));
    screen.on(domains());
    screen.key(key(KeyCode::Tab));
    screen
}

/// The page of web once its Environment is chosen, which still needs a token.
fn app_secrets() -> Screen {
    let mut web = web();
    web["environment"] = json!("env1");
    let mut screen = opened(web);
    let read = screen.take_app_read().unwrap().read;
    let id = EnvironmentId::try_from("env1".to_owned()).unwrap();
    let name = "drydock test1 web".to_owned();
    screen.on(Msg::Environments(read, Ok(vec![Environment { id, name }])));
    screen
}

/// The profiles of test1, with `development` turned on besides what it has.
fn profiles_of_a_server() -> Screen {
    let mut screen = server_page();
    screen.key(press('p'));
    let at = (Profile::ALL.iter()).position(|profile| *profile == Profile::Development);
    press_all(&mut screen, &vec![KeyCode::Down; at.unwrap()]);
    screen.key(press(' '));
    screen
}

fn local() -> Screen {
    let lists = r#"{"profiles":["identity","development","desk"],"packages":["sqlite"]}"#;
    let this = ThisMac {
        mac: mac(),
        lists: serde_json::from_str(lists).unwrap(),
        recorded: true,
        installed: toolchain().installed,
        git: Some("Test One <test1@example.test>".to_owned()),
    };
    on_local(shown(home_of(&[], &[])), this)
}

fn docs() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../docs")
}

/// With `DRYDOCK_WRITE_DOCS` set, it writes the pictures instead.
#[test]
fn the_manual_s_pictures_are_what_the_screen_draws() {
    let folder = docs().join("pictures");
    if std::env::var_os("DRYDOCK_WRITE_DOCS").is_some() {
        fs::create_dir_all(&folder).unwrap();
        for (name, screen) in pictures() {
            fs::write(folder.join(format!("{name}.svg")), picture(&screen)).unwrap();
        }
        return;
    }
    let differ: Vec<&str> = (pictures().iter())
        .filter(|(name, screen)| {
            let held = fs::read_to_string(folder.join(format!("{name}.svg")));
            held.ok() != Some(picture(screen))
        })
        .map(|(name, _)| *name)
        .collect();
    assert!(
        differ.is_empty(),
        "these pictures in docs/pictures/ differ from the screen: {differ:?}. Write them with: \
         DRYDOCK_WRITE_DOCS=1 cargo test --locked --test screen pictures"
    );
}

// Such as the .DS_Store that a Mac's Finder leaves in a folder.
fn is_hidden(path: &Path) -> bool {
    path.file_name()
        .is_some_and(|name| name.as_encoded_bytes().starts_with(b"."))
}

fn files_under(folder: &Path) -> Vec<PathBuf> {
    let paths = fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path());
    paths
        .filter(|path| !is_hidden(path))
        .flat_map(|path| match path.is_dir() {
            true => files_under(&path),
            false => vec![path],
        })
        .collect()
}

#[test]
fn every_picture_in_the_manual_is_drawn_here_and_shown_on_one_page_with_words_for_it() {
    let drawn: Vec<String> = (pictures().iter())
        .map(|(name, _)| format!("{name}.svg"))
        .collect();
    // Whatever is in the manual and no page is a picture, wherever it lies.
    let (pages, others): (Vec<PathBuf>, Vec<PathBuf>) = files_under(&docs())
        .into_iter()
        .partition(|path| path.extension().is_some_and(|extension| extension == "md"));
    let folder = docs().join("pictures");
    assert_eq!(
        others.into_iter().collect::<BTreeSet<_>>(),
        drawn.iter().map(|name| folder.join(name)).collect()
    );

    // The name of each picture that has words, as often as a page shows it.
    let mut shown: Vec<String> = Vec::new();
    for page in pages {
        let page = fs::read_to_string(page).unwrap();
        for image in page.split("![").skip(1) {
            let (words, rest) = image.split_once("](").unwrap();
            let (path, _) = rest.split_once(')').unwrap();
            assert!(!words.trim().is_empty(), "{path} has no words");
            shown.push(path.rsplit('/').next().unwrap().to_owned());
        }
    }
    shown.sort();
    let mut wanted = drawn;
    wanted.sort();
    assert_eq!(shown, wanted);
}
