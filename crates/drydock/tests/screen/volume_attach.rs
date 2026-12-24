//! An attach of a free volume from its row on Home: the form, its plan and run.

use crossterm::event::KeyCode;
use drydock::engine::VolumeAction;
use drydock::engine::plan::{Account, Plan, Step as PlanStep, Verb};
use drydock::screen::{Msg, Step};
use drydock_core::error::Error;
use drydock_core::types::ServerName;

use super::home::server;
use super::new_server::plan_step;
use super::volumes::{attach_form, harbor, name, on_data1};
use super::*;

const ATTACH_BAR: &str = "Space/←/→ pick   Enter review   Esc cancel";

#[test]
fn a_on_a_free_volume_opens_the_attach_form_on_the_first_server_without_a_volume() {
    let screen = attach_form();

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ attach volume", "data1"),
                &rule,
                "  Volume    data1 (40 GB, performance, sgp)",
                "  Server    harbor",
            ],
            ATTACH_BAR
        )
    );
}

#[test]
fn space_and_the_arrows_pick_round_the_servers_without_a_volume() {
    let table = [
        (vec![press(' ')], "willow"),
        (vec![key(KeyCode::Right)], "willow"),
        (vec![press(' '), press(' ')], "yarrow"),
        (vec![press(' '), press(' '), press(' ')], "harbor"),
        (vec![key(KeyCode::Left)], "yarrow"),
        (vec![key(KeyCode::Right), key(KeyCode::Left)], "harbor"),
    ];
    for (keys, picked) in table {
        // A third server without a volume, so that back and forward land apart.
        let mut home = harbor();
        (home.servers).push(server("yarrow", Vec::new()));
        let mut screen = on_data1(home);
        screen.key(press('a'));

        for key in &keys {
            screen.key(*key);
        }

        assert_eq!(
            rows(&screen, 80, 24)[3],
            format!("  Server    {picked}"),
            "{keys:?}"
        );
    }
}

#[test]
fn enter_on_the_attach_form_asks_for_the_plan_of_the_attach_shown() {
    let mut screen = attach_form();
    screen.key(press(' '));

    let step = screen.key(key(KeyCode::Enter));

    let attach = VolumeAction::Attach {
        name: name("data1"),
        server: ServerName::try_from("willow".to_owned()).unwrap(),
    };
    assert!(
        matches!(&step, Step::PlanVolume(asked) if *asked == attach),
        "{step:?}"
    );
    let header = &rows(&screen, 80, 24)[0];
    assert!(
        header.starts_with(" drydock ─ attach volume ─ plan"),
        "{header}"
    );
}

#[test]
fn an_attach_plan_refused_goes_back_to_the_attach_form_on_the_server_picked_and_why() {
    let why = "volume data1 is in sgp and harbor in ewr: a volume attaches only to a server of its own region";
    let mut screen = attach_form();
    screen.key(key(KeyCode::Enter));

    screen.on(Msg::Planned(Err(Error::failure(why))));

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ attach volume", "data1"),
                &rule,
                "  Volume    data1 (40 GB, performance, sgp)",
                "  Server    harbor",
                "",
                "  The plan could not be made: volume data1 is in sgp and harbor in ewr: a",
                "  volume attaches only to a server of its own region",
            ],
            ATTACH_BAR
        )
    );
}

#[test]
fn the_server_row_of_an_attach_plan_is_placed_on_the_server_with_its_footnote() {
    let mut screen = attach_form();
    screen.key(key(KeyCode::Enter));
    let harbor = ServerName::try_from("harbor".to_owned()).unwrap();

    screen.on(Msg::Planned(Ok(Plan {
        title: "Attach volume data1 to harbor".to_owned(),
        steps: vec![
            plan_step(
                Account::Vultr,
                Verb::Change,
                "volume: data1 (attach to harbor)",
                None,
            ),
            plan_step(Account::OnePassword, Verb::Record, "volume: data1", None),
            PlanStep::mount(&name("data1")).on(&harbor),
        ],
    })));

    let rule = rule();
    assert_eq!(
        text(&screen),
        page(
            &[
                &header(" drydock ─ attach volume ─ plan, 3 steps", "data1"),
                &rule,
                "  Attach volume data1 to harbor",
                "",
                "  1.  Vultr      change   volume: data1 (attach to harbor)",
                "  2.  1Password  record   volume: data1",
                "  3.  harbor     mount    volume: data1  *",
                "",
                "  * step 3: formats it first when it shows no data at all",
                "",
                "  Writes to 1Password: 1",
            ],
            "y do it   n cancel   ? help"
        )
    );
}
