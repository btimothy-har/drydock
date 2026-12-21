//! A stand-in `tofu` that answers what the test scripted, and the servers' apps it is given.
#![allow(dead_code)]

use std::ffi::OsString;
use std::fs;
use std::path::PathBuf;

use crate::common::Standins;
use drydock::cloudflare::Credential;
use drydock::model::{ServerFile, Settings};
use drydock::tofu::address::Addresses;
use drydock::tofu::{Inputs, Tofu};
use drydock_core::error::Result;
use drydock_core::process::{Runner, Secret};
use drydock_core::types::{NonEmpty, ServerName, Zone};

// Call number n writes its arguments (one per line) to `argv.n` and its environment to `env.n`,
// then answers with `out.n`, `err.n` and `status.n`; a call beyond the last reply gets `*.last`.
pub const TOFU: &str = r#"#!/bin/sh
d=${0%/*}
n=$(cat "$d/count" 2>/dev/null || echo 0)
n=$((n+1))
echo $n >"$d/count"
for a in "$@"; do printf '%s\n' "$a"; done >"$d/argv.$n"
env >"$d/env.$n"
[ -f "$d/out.$n" ] || n=last
cat "$d/out.$n"
cat "$d/err.$n" >&2
exit $(cat "$d/status.$n")
"#;

pub const SETTINGS: &str = r#"{"tailnet":"example-tailnet.test","tags":{"server":"tag:drydock-server","app":"tag:drydock-app"},
    "vultr":{"network":"drydock","os":"Ubuntu 24.04 LTS x64"},"defaults":{"region":"sgp","size":"vc2-1c-1gb"}}"#;

pub const TALLY: &str = r#""tally":{"port":18001,"private":"tally","secrets":[]}"#;
pub const LANTERN: &str =
    r#""lantern":{"port":18002,"public":"lantern.example.test","secrets":[]}"#;
pub const WIKI: &str = r#""wiki":{"port":18003,"private":"wiki","secrets":[]}"#;
pub const TALLY_WIKI: &str = r#""tally":{"port":18001,"private":"tally","secrets":[]},"wiki":{"port":18003,"private":"wiki","secrets":[]}"#;

pub struct World {
    pub standins: Standins,
    pub runner: Runner,
    pub state: PathBuf,
}

pub fn world() -> World {
    let standins = Standins::new();
    let script = standins.script("tofu", TOFU);
    let runner =
        Runner::mac_with(move |name| (name == "DRYDOCK_TOFU").then(|| OsString::from(&script)));
    let state = standins.dir.join("orchard.tfstate");
    World {
        standins,
        runner,
        state,
    }
}

pub fn credential(domains: &[&str]) -> Credential {
    Credential {
        token: Secret::token("eyJhIjoiYiJ9".to_owned()).unwrap(),
        domains: domains
            .iter()
            .map(|d| Zone::try_from((*d).to_owned()).unwrap())
            .collect(),
        account: NonEmpty::try_from("example-account".to_owned()).unwrap(),
    }
}

pub fn public(name: &str, port: u16, host: &str) -> String {
    format!(r#""{name}":{{"port":{port},"public":"{host}","secrets":[]}}"#)
}

impl World {
    pub fn reply(&self, n: &str, out: &str, err: &str, status: i32) {
        let write = |name: &str, text: &str| {
            fs::write(self.standins.dir.join(format!("{name}.{n}")), text).unwrap()
        };
        write("out", out);
        write("err", err);
        write("status", &status.to_string());
    }

    // A `tofu` for a server whose file holds `apps` (the inside of a JSON object), given the
    // credential of a Cloudflare item with the domain example.test.
    pub fn tofu(&self, apps: &str) -> Tofu<'_> {
        self.tofu_with(apps, Some(credential(&["example.test"])))
            .unwrap()
    }

    pub fn tofu_with(&self, apps: &str, cloudflare: Option<Credential>) -> Result<Tofu<'_>> {
        let settings = Settings::parse(SETTINGS).unwrap();
        let file = ServerFile::parse(&format!(
            r#"{{"region":"sgp","size":"vc2-1c-1gb","image":"Ubuntu","apps":{{{apps}}}}}"#
        ))
        .unwrap();
        let mut inputs = Inputs {
            vars: Vec::new(),
            secrets: Vec::new(),
            rendered: Vec::new(),
        };
        Addresses::new(&settings, &file.apps, cloudflare)?.add_to(&mut inputs);
        let dir = self.standins.dir.join("recipe");
        fs::create_dir_all(&dir).unwrap();
        Ok(Tofu::new(&self.runner, dir, self.state.clone(), inputs))
    }

    pub fn recorded(&self, file: &str) -> String {
        self.standins.recorded(file).unwrap()
    }
}

pub fn orchard() -> ServerName {
    ServerName::try_from("orchard".to_owned()).unwrap()
}

pub fn change(kind: &str, addr: &str, action: &str) -> String {
    format!(
        r#"{{"type":"{kind}","change":{{"resource":{{"addr":{addr:?}}},"action":"{action}"}}}}"#
    )
}

pub fn planned(addr: &str, action: &str) -> String {
    change("planned_change", addr, action)
}

pub fn drifted(addr: &str, action: &str) -> String {
    change("resource_drift", addr, action)
}

pub const SUMMARY_LINE: &str =
    r#"{"type":"change_summary","changes":{"add":1,"change":1,"remove":0,"operation":"plan"}}"#;

pub const TUNNEL: &str = "cloudflare_zero_trust_tunnel_cloudflared.public[\"orchard\"]";
pub const ROUTE: &str = "cloudflare_zero_trust_tunnel_cloudflared_config.public[\"orchard\"]";

pub fn record(host: &str) -> String {
    format!("cloudflare_dns_record.public[\"{host}\"]")
}
