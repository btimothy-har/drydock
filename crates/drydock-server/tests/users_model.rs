//! The orders of adds, crashes, retires, purges and a lost state that the ids must survive:
//! ids stay unique and never move to another app, an app keeps its id, a recorded id is the
//! account's id, a retired app keeps its account until it is purged, a wanted app has one.

mod common;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;

use common::world::World;
use drydock_core::types::AppName;
use drydock_server::admin::purge;

#[derive(Default)]
struct Model {
    wanted: Vec<String>,
    retired: Vec<String>,
    purged: BTreeSet<String>,
    owner: BTreeMap<u32, String>,
    first: BTreeMap<String, u32>,
}

fn uids(world: &World) -> BTreeMap<String, u32> {
    fs::read_to_string(world.paths.passwd())
        .unwrap()
        .lines()
        .filter_map(|l| {
            let mut f = l.split(':');
            let name = f.next()?.strip_prefix("app-")?.to_owned();
            Some((name, f.nth(1)?.parse().ok()?))
        })
        .collect()
}

impl Model {
    fn apply(&self, world: &World, apps: &[String]) {
        let names: Vec<&str> = apps.iter().map(String::as_str).collect();
        world.desired(&names);
        // A run may fail (an app listed again after the state was lost); the invariants judge.
        let _ = world.apply("users");
    }

    fn step(&mut self, world: &World, op: &str) {
        let (verb, app) = op.split_once(':').unwrap_or((op, ""));
        let app = app.to_owned();
        match verb {
            "add" => {
                self.retired.retain(|a| *a != app);
                self.wanted.retain(|a| *a != app);
                self.wanted.push(app);
                self.apply(world, &self.wanted);
            }
            "crash" => {
                // The run created the account and stopped before it wrote the state.
                let before = fs::read(world.state_file()).ok();
                let mut apps = self.wanted.clone();
                apps.push(app);
                self.apply(world, &apps);
                match before {
                    Some(bytes) => fs::write(world.state_file(), bytes).unwrap(),
                    None => drop(fs::remove_file(world.state_file())),
                }
            }
            "retire" => {
                if self.wanted.contains(&app) {
                    self.wanted.retain(|a| *a != app);
                    self.retired.push(app);
                }
                self.apply(world, &self.wanted);
            }
            "purge" => {
                let name = AppName::try_from(app.clone()).unwrap();
                let _ = purge(&world.paths, &world.runner(), &name, None, &mut Vec::new());
                if self.retired.contains(&app) {
                    self.purged.insert(app);
                }
            }
            "lose" => drop(fs::remove_file(world.state_file())),
            other => panic!("no operation {other}"),
        }
    }

    /// The first broken invariant, if any.
    fn broken(&mut self, world: &World) -> Option<String> {
        let accounts = uids(world);
        let mut seen: BTreeMap<u32, &str> = BTreeMap::new();
        let state = fs::read(world.state_file())
            .ok()
            .and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
        for (app, uid) in &accounts {
            if let Some(other) = seen.insert(*uid, app) {
                return Some(format!("id {uid} is held by {app} and {other}"));
            }
            if let Some(owner) = self.owner.get(uid).filter(|o| *o != app) {
                return Some(format!("id {uid} moved from {owner} to {app}"));
            }
            if let Some(first) = self.first.get(app).filter(|f| *f != uid) {
                return Some(format!("{app} changed id from {first} to {uid}"));
            }
            self.owner.insert(*uid, app.clone());
            self.first.insert(app.clone(), *uid);
            let recorded = state.as_ref().and_then(|s| s["apps"][app]["uid"].as_u64());
            if recorded.is_some_and(|r| r != u64::from(*uid)) {
                return Some(format!(
                    "state says {recorded:?} for {app}, the account has {uid}"
                ));
            }
        }
        for app in &self.retired {
            if !self.purged.contains(app) && !accounts.contains_key(app) {
                return Some(format!("retired {app} lost its account"));
            }
        }
        self.wanted
            .iter()
            .find(|app| !accounts.contains_key(*app))
            .map(|app| format!("wanted {app} has no account"))
    }
}

fn play(world: &World, order: &[&str]) -> Option<String> {
    world.reset();
    let mut model = Model::default();
    for op in order {
        model.step(world, op);
        if let Some(broken) = model.broken(world) {
            return Some(format!("after {op}: {broken}"));
        }
    }
    None
}

fn sequences(ops: &[&'static str], length: usize) -> Vec<Vec<&'static str>> {
    (0..length).fold(vec![vec![]], |orders, _| {
        orders
            .iter()
            .flat_map(|order| {
                ops.iter().map(move |op| {
                    let mut next = order.clone();
                    next.push(op);
                    next
                })
            })
            .collect()
    })
}

#[test]
fn ids_and_retired_accounts_stay_right_in_six_fixed_orders() {
    let world = World::new();
    let orders: [&[&str]; 6] = [
        &["add:a", "add:b", "retire:a", "add:c", "add:a"],
        &["add:a", "add:b", "lose", "add:c"],
        &["add:a", "crash:b", "add:c", "add:b"],
        &["add:a", "add:b", "retire:b", "purge:b", "add:c"],
        &["add:a", "retire:a", "lose", "add:b", "add:a"],
        &[
            "add:a", "add:b", "crash:c", "retire:a", "add:c", "lose", "add:a",
        ],
    ];
    for order in orders {
        assert_eq!(play(&world, order), None, "{order:?}");
    }
}

#[test]
fn ids_and_retired_accounts_stay_right_in_every_order_of_three_operations() {
    let (world, ops) = (
        World::new(),
        ["add:a", "crash:b", "retire:a", "purge:a", "lose"],
    );
    for order in sequences(&ops, 3) {
        assert_eq!(play(&world, &order), None, "{order:?}");
    }
}
