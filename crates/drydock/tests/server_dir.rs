//! A server's plain state lives in one private folder of the state folder, from the read until
//! the store holds it, and never longer.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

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

// Folders that cannot be emptied, as a person without the rights of root finds them.
fn stick(folder: &Path, names: std::ops::Range<u32>) -> Vec<PathBuf> {
    names
        .map(|n| {
            let dir = folder.join(format!("stuck{n}"));
            fs::create_dir(&dir).unwrap();
            fs::write(dir.join("file"), "x").unwrap();
            fs::set_permissions(&dir, fs::Permissions::from_mode(0o500)).unwrap();
            dir
        })
        .collect()
}

#[test]
fn a_server_folder_and_its_state_file_are_private_and_inside_the_state_folder() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();

    let folder = workdir.server(&lock, &orchard(), None).unwrap();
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
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
    let before = folder.state().unwrap();

    folder.put_state(&state()).unwrap();
    let after = folder.state().unwrap().unwrap();

    assert!(before.is_none());
    assert_eq!(after.bytes(), state().bytes());
}

#[test]
fn the_record_beside_the_state_is_private_and_read_back_as_it_was_put() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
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
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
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
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
    folder.put_state(&state()).unwrap();
    folder.put_record(&server()).unwrap();
    let unloaded = MemoryStore::new();

    let refused = folder.write_through(&unloaded, a_write());

    assert!(refused.is_err());
    let again = workdir.server(&lock, &orchard(), None).unwrap();
    assert_eq!(again.state().unwrap().unwrap().bytes(), state().bytes());
    assert_eq!(again.record().unwrap(), Some(server()));
}

#[test]
fn the_folder_is_gone_with_the_files_of_tofu_after_a_plan() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
    folder.put_state(&state()).unwrap();
    leave_tofu_files(&scratch.path("state/servers/orchard"));

    folder.clear().unwrap();

    assert!(!scratch.path("state/servers/orchard").exists());
    assert!(scratch.path("state/servers").is_dir());
}

#[test]
fn a_removal_cut_part_way_has_already_taken_the_state_and_its_backup() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
    let path = scratch.path("state/servers/orchard");
    // The removal stops at the first folder it cannot empty. Which entry a filesystem lists
    // first (by name, by creation, or the reverse) is not the test's to say, so there are many of
    // these folders, made before the state files and after them.
    let mut stuck = stick(&path, 0..20);
    folder.put_state(&state()).unwrap();
    folder.put_record(&server()).unwrap();
    leave_tofu_files(&path);
    stuck.extend(stick(&path, 20..40));

    let cut = folder.clear();

    for dir in &stuck {
        fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).unwrap();
    }
    assert!(cut.is_err());
    assert!(!path.join("terraform.tfstate").exists());
    assert!(!path.join("terraform.tfstate.backup").exists());
}

#[test]
fn a_write_for_another_server_is_refused_and_leaves_the_folder_and_the_store_as_they_were() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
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
fn a_server_folder_that_exists_with_wider_modes_is_made_private() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    for folder in ["state", "state/servers", "state/servers/orchard"] {
        fs::create_dir(scratch.path(folder)).unwrap();
        fs::set_permissions(scratch.path(folder), fs::Permissions::from_mode(0o755)).unwrap();
    }

    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let _folder = workdir.server(&lock, &orchard(), None).unwrap();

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

    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let refused = workdir.server(&lock, &orchard(), None);

    assert!(
        refused
            .unwrap_err()
            .to_string()
            .contains("state/servers/orchard")
    );
}

// What the store holds of a server, as a row with its state: serial 3 of the lineage `abc`.
fn row() -> drydock::store::ServerRow {
    let held = loaded_store();
    held.write(a_write()).unwrap();
    held.load(&Want {
        states: [orchard()].into(),
        ..Want::default()
    })
    .unwrap()
    .servers
    .remove(&orchard())
    .unwrap()
}

#[test]
fn a_folder_that_ends_without_a_write_goes_unless_it_holds_a_state_the_store_lacks() {
    let held = state();
    let newer = b"{\"serial\": 4, \"lineage\": \"abc\"}";
    let other = b"{\"serial\": 3, \"lineage\": \"xyz\"}";
    let same_marks = b"{\"serial\": 3, \"lineage\": \"abc\", \"other\": true}";
    // (case, stored, state in the folder, whether the folder is still there)
    let rows: [(&str, bool, Option<&[u8]>, bool); 7] = [
        ("no state", true, None, false),
        ("the state the store holds", true, Some(held.bytes()), false),
        ("a newer state", true, Some(newer), true),
        ("another lineage", true, Some(other), true),
        (
            "the same marks and other bytes",
            true,
            Some(same_marks),
            true,
        ),
        ("a state and no row", false, Some(newer), true),
        ("a state that is not one", true, Some(b"not json"), true),
    ];

    for (case, stored, in_folder, stays) in rows {
        let scratch = PrivateDir::new("drydock-server-test").unwrap();
        let workdir = workdir(&scratch);
        let lock = workdir.lock().unwrap();
        let held = row();
        let folder = workdir
            .server(&lock, &orchard(), stored.then_some(&held))
            .unwrap();
        if let Some(bytes) = in_folder {
            fs::write(folder.state_path(), bytes).unwrap();
        }

        drop(folder);

        assert_eq!(
            scratch.path("state/servers/orchard").exists(),
            stays,
            "{case}"
        );
    }
}

#[test]
fn a_folder_whose_state_a_running_tofu_may_still_change_is_left_alone() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let workdir = workdir(&scratch);
    let lock = workdir.lock().unwrap();
    let folder = workdir.server(&lock, &orchard(), None).unwrap();
    let running = fs::File::create(scratch.path("state/servers/orchard/terraform.tfout")).unwrap();
    running.lock().unwrap();

    drop(folder);

    assert!(scratch.path("state/servers/orchard").is_dir());
}

#[test]
fn a_lock_of_another_work_folder_opens_neither_a_server_folder_nor_the_recipe() {
    let scratch = PrivateDir::new("drydock-server-test").unwrap();
    let guarded = Workdir::new(scratch.path("guarded"));
    let other = Workdir::new(scratch.path("other"));
    let lock = guarded.lock().unwrap();

    let folder = other.server(&lock, &orchard(), None);
    let recipe = other.unpack_recipe(&lock);

    assert!(folder.is_err());
    assert!(recipe.is_err());
    assert!(!scratch.path("other/servers").exists());
    assert!(!scratch.path("other/recipe").exists());
}
