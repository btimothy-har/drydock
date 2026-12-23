//! The STATE of a server on the Cloud list: `checking …` until the check of its login answers,
//! then `online` or `offline`.

use drydock::screen::{Home, Msg, Screen, ServerLogin};
use drydock_core::error::Error;
use drydock_core::types::{DeployKey, Hostname, ServerName};

use super::home::server;
use super::*;

const KEY: &str =
    "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIexampleexampleexampleexampleexampleexamplee";

fn name(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

fn fleet() -> Home {
    let mut orchard = server("orchard", vec![]);
    orchard.host_key = Some(DeployKey::try_from(KEY.to_owned()).unwrap());
    Home {
        servers: vec![orchard, server("harbor", vec![])],
        tailnet: Some(Hostname::try_from("example-tailnet.ts.net".to_owned()).unwrap()),
        ..Home::default()
    }
}

// The cell each server's row ends with, in the order of the rows.
fn states(screen: &Screen) -> Vec<String> {
    let rows = rows(screen, 80, 24);
    let on = |name: &str| {
        let row = rows.iter().find(|row| row.contains(name)).unwrap();
        row.rsplit("  ").next().unwrap().trim().to_owned()
    };
    vec![on("orchard"), on("harbor")]
}

fn answer(login: &ServerLogin, online: bool) -> Msg {
    let read = match online {
        true => Ok(None),
        false => Err(Error::failure("server unreachable")),
    };
    Msg::ServerChecked(login.read, login.server.clone(), read)
}

#[test]
fn each_server_says_checking_until_its_check_answers_then_online_or_offline() {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(fleet()))));

    assert_eq!(states(&screen), ["checking …", "checking …"]);
    let logins = screen.take_checks();
    assert_eq!(
        logins.iter().map(|l| l.host.as_str()).collect::<Vec<_>>(),
        [
            "orchard.example-tailnet.ts.net",
            "harbor.example-tailnet.ts.net"
        ]
    );
    assert_eq!(logins[0].server, name("orchard"));
    assert_eq!(logins[0].host_key.as_ref().map(|k| k.as_str()), Some(KEY));
    assert_eq!(logins[1].host_key, None);
    assert!(screen.take_checks().is_empty(), "each check is asked once");

    screen.on(answer(&logins[1], false));
    assert_eq!(states(&screen), ["checking …", "offline"]);
    screen.on(answer(&logins[0], true));
    assert_eq!(states(&screen), ["online", "offline"]);
}

#[test]
fn a_reload_checks_again_and_an_answer_of_an_older_check_is_not_heard() {
    let mut screen = unlock();
    screen.on(Msg::Unlocked(Ok(Some(fleet()))));
    let first = screen.take_checks();

    screen.on(Msg::Reloaded(fleet()));
    let second = screen.take_checks();

    assert_eq!(states(&screen), ["checking …", "checking …"]);
    screen.on(answer(&first[0], true));
    assert_eq!(states(&screen), ["checking …", "checking …"]);
    screen.on(answer(&second[0], false));
    assert_eq!(states(&screen), ["offline", "checking …"]);
}
