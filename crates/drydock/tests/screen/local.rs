//! The Local tab: this Mac's toolchain as read from the Mac, its profiles picked from a list, and
//! its plan and run on the pages Cloud's actions use, whatever Cloud's unlock came to.

use std::path::PathBuf;

use crossterm::event::KeyCode;
use drydock::engine::event::Ending;
use drydock::engine::plan::{Account, Plan, Verb};
use drydock::engine::{AddressGiven, Installed, Mac, ThisMac};
use drydock::model::MacFile;
use drydock::screen::{Msg, Screen, Step};
use drydock_core::error::Error;
use drydock_core::types::{ListenAddress, Profile};

use super::home::{orchard, shown};
use super::new_run::{done, finished, heard, started};
use super::new_server::plan_step;
use super::*;

pub(super) const HEADER: &str =
    " drydock     Cloud   [Local]                                           this Mac";
pub(super) const BAR: &str = "Tab cloud   u update toolchain   p profiles   a address   q quit";
const BAR_NO_FILE: &str = "Tab cloud   p profiles   a address   q quit";
const PLAN_BAR: &str = "y do it   n cancel   ? help";
const RUN_DONE_BAR: &str = "Enter or q back to Local   d details   l output   ? help";

pub(super) fn mac() -> Mac {
    Mac {
        profiles: None,
        packages: None,
        address: AddressGiven::Keep,
        user: "test1".to_owned(),
        home: "/home/test1".to_owned(),
        file: PathBuf::from("/home/test1/.config/drydock/toolchain.json"),
    }
}

fn lists(json: &str) -> MacFile {
    serde_json::from_str(json).unwrap()
}

// M: installed with identity, development, desk and private, nixpkgs of 29 Nov 2026.
pub(super) fn this_mac() -> ThisMac {
    ThisMac {
        mac: mac(),
        lists: lists(r#"{"profiles":["identity","development","desk","private"]}"#),
        recorded: true,
        installed: Some(Installed {
            at: Some("23 Dec 15:27".to_owned()),
            nixpkgs_date: Some(1_795_910_400),
        }),
        git: Some("Test One <test1@example.test>".to_owned()),
    }
}

// `screen` with Tab pressed and this Mac read as `this`.
pub(super) fn on_local(mut screen: Screen, this: ThisMac) -> Screen {
    assert!(matches!(screen.key(key(KeyCode::Tab)), Step::ReadMac));
    screen.on(Msg::MacRead(Ok(this)));
    screen
}

fn local_page(this: ThisMac) -> String {
    text(&on_local(shown(orchard()), this))
}

fn mac_plan() -> Plan {
    Plan {
        title: "Toolchain of this Mac".to_owned(),
        steps: vec![
            plan_step(
                Account::Mac,
                Verb::Record,
                "lists: /home/test1/.config/drydock/toolchain.json",
                None,
            ),
            plan_step(
                Account::Mac,
                Verb::Change,
                "toolchain: base, identity · versions from 17 Dec",
                None,
            ),
        ],
    }
}

// Local's rows of M over `cloud`, `u` pressed and the plan heard.
fn planned_mac(cloud: Screen) -> Screen {
    let mut screen = on_local(cloud, this_mac());
    screen.key(press('u'));
    screen.on(Msg::MacPlanned(Ok(mac_plan())));
    screen
}

fn top(screen: &Screen) -> String {
    rows(screen, 80, 24)[0].clone()
}

fn bar(screen: &Screen) -> String {
    rows(screen, 80, 24)[23].trim_start().to_owned()
}

fn waiting_plan_page() -> String {
    page(
        &[
            &header(" drydock ─ update toolchain ─ plan", "this Mac"),
            &rule(),
            "  Reading this Mac, read-only …",
            "",
            "  Planning changes nothing on this Mac.",
        ],
        "Ctrl-c quit",
    )
}

#[test]
fn the_rows_say_what_this_mac_holds() {
    let with = |change: &dyn Fn(&mut ThisMac)| {
        let mut this = this_mac();
        change(&mut this);
        this
    };
    let table: [(&str, ThisMac, &[&str]); 7] = [
        (
            "installed",
            this_mac(),
            &[
                "  TOOLCHAIN         installed 23 Dec 15:27",
                "  profiles          base, identity, development, desk, private",
                "  extra packages    none",
                "  versions          29 Nov",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        on · Tailscale address, port 2222 · forwards: this Mac",
            ],
        ),
        (
            "lists set",
            with(&|this| {
                this.lists = lists(
                    r#"{"profiles":["private"],"packages":["sqlite","jq"],"port":2200,
                        "forwards":["localhost:5432","db.example.com:*"]}"#,
                );
            }),
            &[
                "  TOOLCHAIN         installed 23 Dec 15:27",
                "  profiles          base, private",
                "  extra packages    sqlite, jq",
                "  versions          29 Nov",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        on · Tailscale address, port 2200 · forwards: this Mac,",
                "                    localhost:5432, db.example.com:*",
            ],
        ),
        (
            "no private",
            with(&|this| this.lists = lists(r#"{"profiles":["desk"]}"#)),
            &[
                "  TOOLCHAIN         installed 23 Dec 15:27",
                "  profiles          base, desk",
                "  extra packages    none",
                "  versions          29 Nov",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        off",
            ],
        ),
        (
            "versions unknown",
            with(&|this| this.installed.as_mut().unwrap().nixpkgs_date = None),
            &[
                "  TOOLCHAIN         installed 23 Dec 15:27",
                "  profiles          base, identity, development, desk, private",
                "  extra packages    none",
                "  versions          unknown",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        on · Tailscale address, port 2222 · forwards: this Mac",
            ],
        ),
        (
            "time unread",
            with(&|this| this.installed.as_mut().unwrap().at = None),
            &[
                "  TOOLCHAIN         installed",
                "  profiles          base, identity, development, desk, private",
                "  extra packages    none",
                "  versions          29 Nov",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        on · Tailscale address, port 2222 · forwards: this Mac",
            ],
        ),
        (
            "not installed",
            with(&|this| {
                this.installed = None;
                this.git = None;
            }),
            &[
                "  TOOLCHAIN         not installed",
                "",
                "  GIT               not set",
                "  SSH SERVER        off",
            ],
        ),
        (
            "address set",
            with(&|this| {
                this.lists = lists(r#"{"profiles":["private"],"address":"2001:db8::7"}"#);
            }),
            &[
                "  TOOLCHAIN         installed 23 Dec 15:27",
                "  profiles          base, private",
                "  extra packages    none",
                "  versions          29 Nov",
                "",
                "  GIT               Test One <test1@example.test>",
                "  SSH SERVER        on · 2001:db8::7, port 2222 · forwards: this Mac",
            ],
        ),
    ];

    for (case, this, expected) in table {
        let rule = rule();
        let mut top = vec![HEADER, &rule];
        top.extend(expected);
        assert_eq!(local_page(this), page(&top, BAR), "{case}");
    }
}

#[test]
fn a_failed_read_says_why_and_u_p_and_a_do_nothing() {
    let mut screen = shown(orchard());
    screen.key(key(KeyCode::Tab));
    screen.on(Msg::MacRead(Err(Error::failure(
        "drydock cannot tell whose Mac this is: set USER, and HOME to an absolute path",
    ))));
    let expected = page(
        &[
            HEADER,
            &rule(),
            "  This Mac could not be read:",
            "  drydock cannot tell whose Mac this is: set USER, and HOME to an absolute",
            "  path",
        ],
        "Tab cloud   q quit",
    );
    assert_eq!(text(&screen), expected);

    for c in ['u', 'p', 'a'] {
        assert!(is_stay(screen.key(press(c))), "{c}");
        assert_eq!(text(&screen), expected, "{c}");
    }
}

#[test]
fn u_plans_this_mac_with_its_lists_and_t_does_nothing() {
    let mut screen = on_local(shown(orchard()), this_mac());
    let before = text(&screen);
    assert!(is_stay(screen.key(press('t'))));
    assert_eq!(text(&screen), before);

    let step = screen.key(press('u'));

    let Step::PlanMac(asked) = step else {
        panic!("{step:?}")
    };
    assert_eq!(asked, mac());
    assert_eq!(text(&screen), waiting_plan_page());
    // Tab is the tab key only on Local's rows.
    assert!(is_stay(screen.key(key(KeyCode::Tab))));
    assert_eq!(text(&screen), waiting_plan_page());
}

#[test]
fn without_the_lists_file_u_is_absent_and_inert_and_the_rows_say_not_recorded_yet() {
    let mut this = this_mac();
    this.recorded = false;
    this.lists = MacFile::default();
    let mut screen = on_local(shown(orchard()), this);
    let rule = rule();
    let expected = page(
        &[
            HEADER,
            &rule,
            "  TOOLCHAIN         installed 23 Dec 15:27",
            "  profiles          not recorded yet",
            "  extra packages    not recorded yet",
            "  versions          29 Nov",
            "",
            "  GIT               Test One <test1@example.test>",
            "  SSH SERVER        off",
        ],
        BAR_NO_FILE,
    );
    assert_eq!(text(&screen), expected);

    assert!(is_stay(screen.key(press('u'))));
    assert_eq!(text(&screen), expected);

    screen.key(press('p'));
    assert_eq!(top(&screen), header(" drydock ─ profiles", "this Mac"));
}

#[test]
fn the_plan_runs_and_ends_back_on_local() {
    let mut screen = planned_mac(shown(orchard()));
    let plan_rows = rows(&screen, 80, 24);
    assert_eq!(
        plan_rows[0],
        header(" drydock ─ update toolchain ─ plan, 2 steps", "this Mac")
    );
    assert_eq!(
        plan_rows[4..6],
        [
            "  1.  this Mac   record   lists: /home/test1/.config/drydock/toolchain.json",
            "  2.  this Mac   change   toolchain: base, identity · versions from 17 Dec",
        ]
    );
    assert_eq!(bar(&screen), PLAN_BAR);

    let step = screen.key(press('y'));
    let Step::RunMac(asked, plan) = step else {
        panic!("{step:?}")
    };
    assert_eq!((asked, plan), (mac(), mac_plan()));
    assert_eq!(
        top(&screen),
        header(" drydock ─ update toolchain ─ running", "this Mac")
    );

    heard(
        &mut screen,
        [
            started(0),
            done(0),
            started(1),
            done(1),
            finished(Ending::Done),
        ],
    );
    let after = ThisMac {
        installed: Some(Installed {
            at: Some("24 Dec 09:05".to_owned()),
            nixpkgs_date: Some(1_795_910_400),
        }),
        ..this_mac()
    };
    screen.on(Msg::MacRan(Ok(after)));
    assert!(top(&screen).starts_with(" drydock ─ update toolchain ─ done"));
    assert_eq!(bar(&screen), RUN_DONE_BAR);

    assert!(is_stay(screen.key(key(KeyCode::Enter))));
    assert_eq!(
        rows(&screen, 80, 24)[2],
        "  TOOLCHAIN         installed 24 Dec 09:05"
    );
    assert_eq!(bar(&screen), BAR);
}

#[test]
fn n_or_esc_on_the_plan_goes_back_to_local_as_it_was() {
    for cancel in [press('n'), key(KeyCode::Esc)] {
        let mut screen = planned_mac(shown(orchard()));
        assert!(is_stay(screen.key(cancel)), "{cancel:?}");
        assert_eq!(text(&screen), local_page(this_mac()), "{cancel:?}");
    }
}

#[test]
fn ctrl_c_on_a_local_step_asks_to_stop_after_it() {
    let mut screen = planned_mac(shown(orchard()));
    screen.key(press('y'));
    screen.on(started(0));

    assert!(is_stay(screen.key(ctrl('c'))));
    assert_eq!(
        bar(&screen),
        "Stop after this step?   y stop   n or Esc go on"
    );
    assert!(matches!(screen.key(press('y')), Step::Stop));
}

#[test]
fn a_local_step_counts_its_time() {
    let mut screen = planned_mac(shown(orchard()));
    screen.key(press('y'));
    screen.on(started(0));

    screen.on(Msg::Tick(Duration::from_secs(3)));

    assert_eq!(
        rows(&screen, 80, 24)[4],
        format!("{:28}running, 3 s so far", "")
    );
}

#[test]
fn help_on_local_plan_and_run_pages_names_local() {
    let mut plan = planned_mac(shown(orchard()));
    let mut ended = planned_mac(shown(orchard()));
    ended.key(press('y'));
    heard(&mut ended, through_done());
    ended.on(Msg::MacRan(Ok(this_mac())));

    for (case, screen, line) in [
        (
            "plan",
            &mut plan,
            "  n or Esc     cancel and go back to Local",
        ),
        (
            "ended run",
            &mut ended,
            "  Enter or q   back to Local, read again from this Mac (Enter: when done)",
        ),
    ] {
        screen.key(press('?'));
        assert!(
            rows(screen, 80, 24).iter().any(|row| row == line),
            "{case}: {}",
            text(screen)
        );
    }
}

#[test]
fn a_refused_plan_goes_back_to_local_with_why() {
    let mut screen = on_local(shown(orchard()), this_mac());
    screen.key(press('u'));

    screen.on(Msg::MacPlanned(Err(Error::failure(
        "Nix is not installed at …",
    ))));

    let mut expected = rows(&on_local(shown(orchard()), this_mac()), 80, 24);
    expected[10] = "  The plan could not be made: Nix is not installed at …".to_owned();
    assert_eq!(rows(&screen, 80, 24), expected);
}

#[test]
fn the_note_of_a_refused_plan_stays_until_local_opens_again_or_a_plan_is_asked() {
    let refused = || {
        let mut screen = on_local(shown(orchard()), this_mac());
        screen.key(press('u'));
        screen.on(Msg::MacPlanned(Err(Error::failure("boom"))));
        screen
    };
    let has_note = |screen: &Screen| text(screen).contains("The plan could not be made: boom");

    // A read asked before the plan may come after its refusal.
    let mut screen = refused();
    screen.on(Msg::MacRead(Ok(this_mac())));
    assert!(has_note(&screen), "a read");

    let mut screen = refused();
    screen.key(key(KeyCode::Tab));
    screen.key(key(KeyCode::Tab));
    assert!(!has_note(&screen), "Local opened again");

    let mut screen = refused();
    screen.key(press('u'));
    screen.on(Msg::MacPlanned(Ok(mac_plan())));
    screen.key(press('n'));
    assert!(!has_note(&screen), "a plan asked");
}

#[test]
fn every_read_replaces_what_local_shows_on_any_page() {
    let not_installed = || ThisMac {
        installed: None,
        ..this_mac()
    };
    let failure = || Msg::MacRead(Err(Error::failure("boom")));
    let row = |screen: &Screen| rows(screen, 80, 24)[2].clone();

    // On Local's rows, a later read replaces an earlier one.
    let mut screen = on_local(shown(orchard()), this_mac());
    screen.on(Msg::MacRead(Ok(not_installed())));
    assert_eq!(text(&screen), local_page(not_installed()), "rows");

    // Heard on the plan page, it is what Local shows after it.
    let mut screen = planned_mac(shown(orchard()));
    screen.on(Msg::MacRead(Ok(not_installed())));
    screen.key(press('n'));
    assert_eq!(text(&screen), local_page(not_installed()), "plan");

    // Heard on Cloud, it is what Local shows at the next Tab, until that read comes.
    let mut screen = on_local(shown(orchard()), this_mac());
    screen.key(key(KeyCode::Tab));
    screen.on(failure());
    screen.key(key(KeyCode::Tab));
    assert_eq!(row(&screen), "  This Mac could not be read:", "cloud");

    // Heard on the profile list, it leaves the list as it was opened: Esc goes back to it.
    let mut screen = profiles();
    screen.on(failure());
    assert_eq!(text(&screen), profile_page(0, M_ON), "profiles");
    assert!(is_stay(screen.key(key(KeyCode::Esc))));
    assert_eq!(row(&screen), "  This Mac could not be read:", "profiles");
}

#[test]
fn a_refused_run_plans_again_with_r() {
    let mut screen = planned_mac(shown(orchard()));
    screen.key(press('y'));

    screen.on(Msg::MacRan(Err(Error::failure(
        "a toolchain switch an earlier drydock started is still running on this Mac: …",
    ))));

    assert!(top(&screen).starts_with(" drydock ─ update toolchain ─ not started"));
    assert!(text(&screen).contains("a toolchain switch an earlier drydock started"));
    assert_eq!(
        bar(&screen),
        "r plan again   q back to Local   d details   l output   ? help"
    );
    let step = screen.key(press('r'));
    let Step::PlanMac(asked) = step else {
        panic!("{step:?}")
    };
    assert_eq!(asked, mac());
    assert_eq!(text(&screen), waiting_plan_page());
}

#[test]
fn a_failed_read_back_says_so_and_local_keeps_what_it_had() {
    let mut screen = planned_mac(shown(orchard()));
    screen.key(press('y'));
    heard(&mut screen, through_done());

    screen.on(Msg::MacRan(Err(Error::failure("boom"))));

    assert!(text(&screen).contains("\n  this Mac could not be read back: boom\n"));
    screen.key(key(KeyCode::Enter));
    assert_eq!(text(&screen), local_page(this_mac()));
}

fn profile_page(marked: usize, on: [bool; 7]) -> String {
    let names = [
        "base          always on",
        "identity",
        "development",
        "desk",
        "private",
        "runtime",
        "agents",
    ];
    let list: Vec<String> = (names.iter().zip(on).enumerate())
        .map(|(i, (name, on))| {
            let lead = if i == marked { ">" } else { " " };
            let mark = if on { "x" } else { " " };
            format!("{lead} [{mark}] {name}")
        })
        .collect();
    let rule = rule();
    let header = header(" drydock ─ profiles", "this Mac");
    let mut top = vec![
        &header,
        &rule,
        "  Space turns a profile on or off; Enter plans the toolchain with them.",
        "",
    ];
    top.extend(list.iter().map(String::as_str));
    page(&top, "Up/Down move   Space on/off   Enter plan   Esc back")
}

const M_ON: [bool; 7] = [true, true, true, true, true, false, false];

fn profiles() -> Screen {
    let mut screen = on_local(shown(orchard()), this_mac());
    assert!(is_stay(screen.key(press('p'))));
    screen
}

#[test]
fn p_lists_the_profiles_marked_as_the_file_has_them() {
    assert_eq!(text(&profiles()), profile_page(0, M_ON));
}

#[test]
fn space_and_enter_plan_the_marked_profiles() {
    let mut screen = profiles();
    let steps: [(&str, Vec<KeyEvent>, String); 6] = [
        ("base stays on", vec![press(' ')], profile_page(0, M_ON)),
        (
            "up stops at base",
            vec![key(KeyCode::Up)],
            profile_page(0, M_ON),
        ),
        (
            "down stops at agents",
            vec![key(KeyCode::Down); 7],
            profile_page(6, M_ON),
        ),
        (
            "k and space",
            vec![press('k'), press(' ')],
            profile_page(5, [true, true, true, true, true, true, false]),
        ),
        (
            "up to identity and off",
            vec![
                key(KeyCode::Up),
                key(KeyCode::Up),
                key(KeyCode::Up),
                key(KeyCode::Up),
                press(' '),
            ],
            profile_page(1, [true, false, true, true, true, true, false]),
        ),
        (
            "j",
            vec![press('j')],
            profile_page(2, [true, false, true, true, true, true, false]),
        ),
    ];
    for (case, keys, expected) in steps {
        for k in keys {
            assert!(is_stay(screen.key(k)), "{case}");
        }
        assert_eq!(text(&screen), expected, "{case}");
    }

    let step = screen.key(key(KeyCode::Enter));

    let Step::PlanMac(asked) = step else {
        panic!("{step:?}")
    };
    let marked = [
        Profile::Development,
        Profile::Desk,
        Profile::Private,
        Profile::Runtime,
    ];
    assert_eq!(
        asked,
        Mac {
            profiles: Some(marked.to_vec()),
            ..mac()
        }
    );
    assert_eq!(text(&screen), waiting_plan_page());
}

#[test]
fn esc_on_the_profile_list_goes_back_to_local() {
    let mut screen = profiles();
    assert!(is_stay(screen.key(key(KeyCode::Esc))));
    assert_eq!(text(&screen), local_page(this_mac()));
}

#[test]
fn local_plans_and_runs_while_cloud_is_locked() {
    let failing = || {
        let mut screen = unlock();
        failed(&mut screen);
        screen
    };
    let mut counting = unlock();
    counting.on(waiting(3.0));
    // Each Cloud as it should be after it heard `waiting(3.0)` behind Local.
    for (case, cloud, after) in [
        ("waiting", unlock(), text(&counting)),
        ("failed", failing(), text(&failing())),
    ] {
        let mut screen = planned_mac(cloud);
        assert_eq!(bar(&screen), PLAN_BAR, "{case}");
        assert!(matches!(screen.key(press('y')), Step::RunMac(..)), "{case}");
        screen.on(waiting(3.0));
        heard(&mut screen, through_done());
        screen.on(Msg::MacRan(Ok(this_mac())));
        assert_eq!(bar(&screen), RUN_DONE_BAR, "{case}");
        screen.key(key(KeyCode::Enter));
        assert_eq!(bar(&screen), BAR, "{case}");
        screen.key(key(KeyCode::Tab));
        assert_eq!(text(&screen), after, "{case}");
    }
}

// Both steps of `mac_plan` started and done, and the run finished done.
fn through_done() -> [Msg; 5] {
    [
        started(0),
        done(0),
        started(1),
        done(1),
        finished(Ending::Done),
    ]
}

#[test]
fn mac_answers_heard_elsewhere_change_nothing() {
    let mut cloud = shown(orchard());
    let mut local = on_local(shown(orchard()), this_mac());
    let cloud_before = text(&cloud);
    let local_before = text(&local);

    for screen in [&mut cloud, &mut local] {
        screen.on(Msg::MacPlanned(Ok(mac_plan())));
        screen.on(Msg::MacRan(Ok(ThisMac {
            installed: None,
            ..this_mac()
        })));
    }

    assert_eq!(text(&cloud), cloud_before);
    assert_eq!(text(&local), local_before);
    local.key(key(KeyCode::Tab));
    assert_eq!(text(&local), cloud_before);
}

// The address page: `custom` is the address typed in the IP address row, which is there only when
// Custom IP is chosen; `focus` is the row marked.
fn address_page(focus: usize, custom: Option<&str>, refused: &[&str]) -> String {
    let rule = rule();
    let header = header(" drydock ─ SSH server address", "this Mac");
    let lead = |row| if row == focus { ">" } else { " " };
    let listen = format!(
        "{} Listen on   {}",
        lead(0),
        if custom.is_some() {
            "Custom IP"
        } else {
            "Tailscale address"
        }
    );
    let ip = custom.map(|typed| {
        let cursor = if focus == 1 { "_" } else { "" };
        let row = format!("{} IP address  {typed}{cursor}", lead(1));
        row.trim_end().to_owned()
    });
    let mut top = vec![
        header.as_str(),
        &rule,
        "  The ssh server of this Mac listens on this Mac's Tailscale address, or on an",
        "  IPv4 or IPv6 address of this Mac that you give.",
        "",
        &listen,
    ];
    top.extend(ip.as_deref());
    if !refused.is_empty() {
        top.push("");
        top.extend(refused);
    }
    let bar = match (focus, custom.is_some()) {
        (0, false) => "Space choose   Enter plan   Esc back",
        (0, true) => "Tab next field   Space choose   Enter plan   Esc back",
        _ => "Tab next field   Enter plan   Esc back",
    };
    page(&top, bar)
}

// The list of the Listen on row, with the choice marked at `at`.
fn listen_list(at: usize) -> String {
    let rule = rule();
    let header = header(" drydock ─ listen on", "this Mac");
    let choices = ["Tailscale address", "Custom IP"]
        .iter()
        .enumerate()
        .map(|(i, words)| format!("{} {words}", if i == at { ">" } else { " " }))
        .collect::<Vec<_>>();
    let mut top = vec![
        header.as_str(),
        &rule,
        "  Enter chooses what the ssh server listens on.",
        "",
    ];
    top.extend(choices.iter().map(String::as_str));
    page(&top, "Up/Down move   Enter choose   Esc back")
}

fn address_of(text: &str) -> ListenAddress {
    ListenAddress::try_from(text.to_owned()).unwrap()
}

// Local's rows of M, whose file holds `address`, and `a` pressed.
fn addressing(address: Option<&str>) -> Screen {
    let mut this = this_mac();
    this.lists.address = address.map(address_of);
    let mut screen = on_local(shown(orchard()), this);
    assert!(is_stay(screen.key(press('a'))));
    screen
}

// Space, then Down or Up to the choice, then Enter: the list of the Listen on row.
fn choosing(custom: bool) -> Vec<KeyEvent> {
    let to = if custom { KeyCode::Down } else { KeyCode::Up };
    vec![press(' '), key(to), key(KeyCode::Enter)]
}

fn typing(words: &str) -> Vec<KeyEvent> {
    words.chars().map(press).collect()
}

#[test]
fn a_opens_the_address_page_on_the_choice_the_file_holds() {
    for (case, held, expected) in [
        ("none", None, address_page(0, None, &[])),
        (
            "one",
            Some("2001:db8::7"),
            address_page(0, Some("2001:db8::7"), &[]),
        ),
    ] {
        assert_eq!(text(&addressing(held)), expected, "{case}");
    }
}

#[test]
fn space_on_listen_on_opens_its_list_where_enter_chooses_and_esc_leaves_the_choice() {
    let mut screen = addressing(None);
    let steps: [(&str, Vec<KeyEvent>, String); 5] = [
        ("space opens it", vec![press(' ')], listen_list(0)),
        ("down", vec![press('j')], listen_list(1)),
        (
            "enter chooses Custom IP, with the IP address row empty",
            vec![key(KeyCode::Enter)],
            address_page(0, Some(""), &[]),
        ),
        (
            "esc leaves the choice as it was",
            vec![press(' '), key(KeyCode::Up), key(KeyCode::Esc)],
            address_page(0, Some(""), &[]),
        ),
        (
            "enter chooses Tailscale address again",
            vec![press(' '), key(KeyCode::Up), key(KeyCode::Enter)],
            address_page(0, None, &[]),
        ),
    ];
    for (case, keys, expected) in steps {
        for k in keys {
            assert!(is_stay(screen.key(k)), "{case}");
        }
        assert_eq!(text(&screen), expected, "{case}");
    }
}

#[test]
fn the_keys_move_between_the_rows_and_only_the_ip_address_row_is_typed_into() {
    let mut screen = addressing(Some("192.0.2.7"));
    let steps: [(&str, Vec<KeyEvent>, String); 5] = [
        (
            "typing on Listen on",
            typing("9"),
            address_page(0, Some("192.0.2.7"), &[]),
        ),
        (
            "tab",
            vec![key(KeyCode::Tab)],
            address_page(1, Some("192.0.2.7"), &[]),
        ),
        (
            "typing and backspace",
            vec![press('8'), press('9'), key(KeyCode::Backspace)],
            address_page(1, Some("192.0.2.78"), &[]),
        ),
        (
            "space is typed there",
            vec![press(' ')],
            address_page(1, Some("192.0.2.78 "), &[]),
        ),
        (
            "up",
            vec![key(KeyCode::Up)],
            address_page(0, Some("192.0.2.78 "), &[]),
        ),
    ];
    for (case, keys, expected) in steps {
        for k in keys {
            assert!(is_stay(screen.key(k)), "{case}");
        }
        assert_eq!(text(&screen), expected, "{case}");
    }

    let mut tailscale = addressing(None);
    for k in [key(KeyCode::Tab), key(KeyCode::Down), press('9')] {
        assert!(is_stay(tailscale.key(k)));
        assert_eq!(text(&tailscale), address_page(0, None, &[]));
    }
}

#[test]
fn enter_plans_this_mac_with_the_address_chosen() {
    let (back, tab) = (key(KeyCode::Backspace), key(KeyCode::Tab));
    // (case, the file's address, the keys, the address the plan is asked with)
    for (case, held, keys, asked) in [
        ("Tailscale address", None, vec![], AddressGiven::Clear),
        (
            "Tailscale address chosen over the file's",
            Some("192.0.2.7"),
            choosing(false),
            AddressGiven::Clear,
        ),
        (
            "the file's, unchanged",
            Some("192.0.2.7"),
            vec![],
            AddressGiven::Set(address_of("192.0.2.7")),
        ),
        (
            "the file's, edited",
            Some("192.0.2.7"),
            vec![tab, back, press('8')],
            AddressGiven::Set(address_of("192.0.2.8")),
        ),
        (
            "IPv4",
            None,
            [choosing(true), vec![tab], typing("192.0.2.7")].concat(),
            AddressGiven::Set(address_of("192.0.2.7")),
        ),
        (
            "IPv6",
            None,
            [choosing(true), vec![tab], typing("2001:db8::7")].concat(),
            AddressGiven::Set(address_of("2001:db8::7")),
        ),
    ] {
        let mut screen = addressing(held);
        for k in keys {
            assert!(is_stay(screen.key(k)), "{case}");
        }

        let step = screen.key(key(KeyCode::Enter));

        let Step::PlanMac(planned) = step else {
            panic!("{case}: {step:?}")
        };
        assert_eq!(
            planned,
            Mac {
                address: asked,
                ..mac()
            },
            "{case}"
        );
        assert_eq!(text(&screen), waiting_plan_page(), "{case}");
    }
}

#[test]
fn enter_on_a_custom_ip_that_is_refused_stays_on_its_row_with_why_until_the_next_key() {
    for (case, typed, why) in [
        ("none", "", "Give the IP address the ssh server listens on"),
        (
            "a name",
            "mac.example.com",
            r#"address "mac.example.com" must be an IPv4 or IPv6 address"#,
        ),
        (
            "every interface",
            "0.0.0.0",
            r#"address "0.0.0.0" must be one specific address, not 0.0.0.0 or ::"#,
        ),
    ] {
        let mut screen = addressing(None);
        for k in [choosing(true), vec![key(KeyCode::Tab)], typing(typed)].concat() {
            screen.key(k);
        }

        assert!(is_stay(screen.key(key(KeyCode::Enter))), "{case}");

        assert_eq!(
            text(&screen),
            address_page(1, Some(typed), &[&format!("  {why}")]),
            "{case}"
        );
        assert!(is_stay(screen.key(key(KeyCode::Up))), "{case}");
        assert_eq!(text(&screen), address_page(0, Some(typed), &[]), "{case}");
    }
}

#[test]
fn esc_on_the_address_page_goes_back_to_local() {
    let held = Some("192.0.2.7");
    let mut screen = addressing(held);
    for k in [choosing(false), choosing(true), typing("8")].concat() {
        screen.key(k);
    }

    assert!(is_stay(screen.key(key(KeyCode::Esc))));

    let mut this = this_mac();
    this.lists.address = held.map(address_of);
    assert_eq!(text(&screen), local_page(this));
}
