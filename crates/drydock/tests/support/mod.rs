//! The fixtures of the model's tests and the builders that read and edit them.

#![allow(dead_code)]

use drydock::model::{ServerFile, Settings};
use serde_json::Value;

pub const SETTINGS: &str = include_str!("../fixtures/settings.json");
pub const SERVER: &str = include_str!("../fixtures/server.json");

pub type Edit = fn(&mut Value);

pub fn edited(fixture: &str, edit: Edit) -> String {
    let mut value: Value = serde_json::from_str(fixture).unwrap();
    edit(&mut value);
    value.to_string()
}

pub fn settings() -> Settings {
    Settings::parse(SETTINGS).unwrap()
}

pub fn server() -> ServerFile {
    ServerFile::parse(SERVER).unwrap()
}
