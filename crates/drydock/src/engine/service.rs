//! The one question the wait of an add asks: does a Service's name answer on the tailnet.

use std::net::{TcpStream, ToSocketAddrs};
use std::time::Duration;

/// What one look at a Service's name finds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Service {
    Answers,
    NotAnswering,
    NameUnresolved,
}

/// Resolves `host` and connects to port 443 of its addresses, five seconds each.
pub fn answers_on_443(host: &str) -> Service {
    match (host, 443).to_socket_addrs() {
        Err(_) => Service::NameUnresolved,
        Ok(mut addresses) => {
            let connects = |a| TcpStream::connect_timeout(&a, Duration::from_secs(5)).is_ok();
            if addresses.any(connects) {
                Service::Answers
            } else {
                Service::NotAnswering
            }
        }
    }
}
