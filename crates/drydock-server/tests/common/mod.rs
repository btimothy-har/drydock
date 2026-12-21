//! The worlds the server's tests run in, built on the stand-in programs of drydock-core's tests.
#![allow(dead_code)]

pub mod platform_world;
pub mod world;

#[path = "../../../drydock-core/tests/common/mod.rs"]
mod standins;

pub use standins::Standins;
