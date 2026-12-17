//! A server's plain state lives in one private folder of the state folder, from the read until
//! the store holds it, and never longer.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use drydock::private::PrivateDir;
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
fn a_write_for_another_server_is_refused_and_leaves_the_folder_and_the_store_as_they_were() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let folder = workdir(&scratch).server(&orchard()).unwrap();
    folder.put_state(&state()).unwrap();
    let store = loaded_store();
    let pear = ServerName::try_from("pear".to_owned()).unwrap();
    let for_pear = Write {
        server: pear.clone(),
        ..a_write()
    };

    let refused = folder.write_through(&store, for_pear);

    assert!(refused.is_err());
    assert!(
        scratch
            .path("state/servers/orchard/terraform.tfstate")
            .is_file()
    );
    assert!(
        !store
            .load(&Want::default())
            .unwrap()
            .servers
            .contains_key(&pear)
    );
}

#[test]
fn a_server_folder_made_earlier_with_wider_modes_is_made_private() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    for folder in ["state", "state/servers", "state/servers/orchard"] {
        fs::create_dir(scratch.path(folder)).unwrap();
        fs::set_permissions(scratch.path(folder), fs::Permissions::from_mode(0o755)).unwrap();
    }

    workdir(&scratch).server(&orchard()).unwrap();

    assert_eq!(mode(&scratch.path("state/servers")), 0o700);
    assert_eq!(mode(&scratch.path("state/servers/orchard")), 0o700);
}

#[test]
fn a_server_folder_that_is_a_link_is_refused() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    fs::create_dir_all(scratch.path("state/servers")).unwrap();
    fs::create_dir(scratch.path("elsewhere")).unwrap();
    std::os::unix::fs::symlink(
        scratch.path("elsewhere"),
        scratch.path("state/servers/orchard"),
    )
    .unwrap();

    let refused = workdir(&scratch).server(&orchard());

    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("state/servers/orchard")
    );
}
