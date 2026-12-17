//! A server's plain state lives in one private folder of the state folder, from the read until
//! the store holds it, and never longer.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use drydock::private::PrivateDir;
use drydock::recipe::RecipeHash;
use drydock::store::{MemoryStore, StateFile, Store, Want, Write};
use drydock::workdir::Workdir;
use drydock_core::types::ServerName;
use support::{server, settings};

fn orchard() -> ServerName {
    ServerName::try_from("orchard".to_owned()).unwrap()
}

fn state() -> StateFile {
    StateFile::parse(b"{\n  \"serial\": 3,\n  \"lineage\": \"abc\"\n}\n\n".to_vec()).unwrap()
}

fn workdir(scratch: &PrivateDir) -> Workdir {
    Workdir::new(scratch.path("state"))
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

// What OpenTofu leaves beside the state it keeps in the folder.
fn leave_tofu_files(folder: &Path) {
    for name in [
        "terraform.tfstate.backup",
        "plan.tfplan",
        ".terraform.tfstate.lock.info",
    ] {
        fs::write(folder.join(name), "tofu").unwrap();
    }
}

#[test]
fn a_server_folder_and_its_state_file_are_private_and_inside_the_state_folder() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);

    let folder = workdir.server(&orchard()).unwrap();
    folder.put_state(&state()).unwrap();

    let path = folder.state_path();
    assert_eq!(
        path,
        scratch.path("state/servers/orchard/terraform.tfstate")
    );
    assert_eq!(mode(path.parent().unwrap()), 0o700);
    assert_eq!(mode(&path), 0o600);
    assert_eq!(mode(&scratch.path("state/servers")), 0o700);
}

#[test]
fn a_state_put_in_the_folder_is_read_back_byte_for_byte_and_none_is_read_before() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    let before = folder.state().unwrap();

    folder.put_state(&state()).unwrap();
    let after = folder.state().unwrap().unwrap();

    assert!(before.is_none());
    assert_eq!(after.bytes(), state().bytes());
}

#[test]
fn the_record_beside_the_state_is_private_and_read_back_as_it_was_put() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    let before = folder.record().unwrap();

    folder.put_record(&server()).unwrap();
    let after = folder.record().unwrap();

    assert!(before.is_none());
    assert_eq!(after, Some(server()));
    assert_eq!(
        mode(&scratch.path("state/servers/orchard/record.json")),
        0o600
    );
}

fn loaded_store() -> MemoryStore {
    let store = MemoryStore::new();
    store.load(&Want::default()).unwrap();
    store.save_settings(&settings()).unwrap();
    store
}

fn a_write() -> Write {
    Write {
        server: orchard(),
        record: server(),
        state: Some(state()),
    }
}

#[test]
fn the_folder_is_gone_after_the_store_holds_what_was_written() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    folder.put_state(&state()).unwrap();
    folder.put_record(&server()).unwrap();
    leave_tofu_files(&scratch.path("state/servers/orchard"));
    let store = loaded_store();

    folder.write_through(&store, a_write()).unwrap();

    assert!(!scratch.path("state/servers/orchard").exists());
    let held = store.load(&Want::default()).unwrap();
    assert_eq!(held.servers[&orchard()].state_serial, 3);
}

#[test]
fn the_folder_stays_when_the_store_refuses_the_write() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    folder.put_state(&state()).unwrap();
    folder.put_record(&server()).unwrap();
    let unloaded = MemoryStore::new();

    let refused = folder.write_through(&unloaded, a_write());

    assert!(refused.is_err());
    let again = workdir(&scratch).server(&orchard()).unwrap();
    assert_eq!(again.state().unwrap().unwrap().bytes(), state().bytes());
    assert_eq!(again.record().unwrap(), Some(server()));
}

#[test]
fn the_folder_is_gone_with_the_files_of_tofu_after_a_plan() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    folder.put_state(&state()).unwrap();
    leave_tofu_files(&scratch.path("state/servers/orchard"));

    folder.clear().unwrap();

    assert!(!scratch.path("state/servers/orchard").exists());
    assert!(scratch.path("state/servers").is_dir());
}

#[test]
fn a_recipe_hash_is_64_lower_case_hex_digits_and_names_a_folder_of_the_state_folder() {
    let hash = "0123456789abcdef".repeat(4);
    let scratch = PrivateDir::new("drydock-server-test").unwrap();

    let parsed = RecipeHash::parse(&hash).unwrap();

    assert_eq!(
        workdir(&scratch).recipe_dir(&parsed),
        scratch.path(&format!("state/recipe/{hash}"))
    );
    for (case, text) in [
        ("a path", "../../etc".to_owned()),
        ("too short", hash[1..].to_owned()),
        ("too long", format!("{hash}0")),
        ("upper case", hash.to_uppercase()),
        ("not hex", "g".repeat(64)),
        ("empty", String::new()),
    ] {
        assert!(RecipeHash::parse(&text).is_err(), "{case}");
    }
}
