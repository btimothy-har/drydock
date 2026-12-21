//! `free_port`: the port a new app of a server gets when a person names none.

use drydock::engine::free_port;
use drydock_core::paths::{PORT_MAX, PORT_MIN};
use drydock_core::types::{Port, ServerName};

fn port(n: u32) -> Port {
    Port::try_from(n).unwrap()
}

fn server(name: &str) -> ServerName {
    ServerName::try_from(name.to_owned()).unwrap()
}

#[test]
fn a_free_port_starts_where_the_servers_name_puts_it_on_every_release() {
    for (name, start) in [("orchard", 10620), ("harbor", 16219), ("ghost", 11200)] {
        assert_eq!(free_port(&server(name), []), Some(port(start)), "{name}");
    }
}

#[test]
fn a_taken_port_is_passed_over_going_up_and_round_at_the_end_of_the_range() {
    let rows = [
        ("the start is taken", vec![port(10620)], port(10621)),
        (
            "everything from the start to the end is taken",
            (10620..=PORT_MAX).map(port).collect(),
            port(PORT_MIN),
        ),
        (
            "everything but the port before the start is taken",
            (PORT_MIN..=PORT_MAX)
                .filter(|n| *n != 10619)
                .map(port)
                .collect(),
            port(10619),
        ),
    ];
    for (given, taken, free) in rows {
        assert_eq!(free_port(&server("orchard"), taken), Some(free), "{given}");
    }
}

#[test]
fn a_range_with_every_port_taken_has_none_free() {
    let all: Vec<Port> = (PORT_MIN..=PORT_MAX).map(port).collect();

    assert_eq!(free_port(&server("orchard"), all), None);
}
