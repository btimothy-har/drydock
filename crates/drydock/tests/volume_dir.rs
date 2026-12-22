//! A volume's plain state lives in one private folder of the state folder, like a server's, and
//! a refresh's copy takes its place only while it still holds the volume.

mod support;

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use drydock::private::PrivateDir;
use drydock::store::{MemoryStore, StateFile, Store, VolumeWrite, Want};
use drydock::workdir::Workdir;
use drydock_core::types::VolumeName;
use support::{volume, volume_state};

fn pgdata() -> VolumeName {
    VolumeName::try_from("pgdata".to_owned()).unwrap()
}

fn mode(path: &Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

fn loaded_store() -> MemoryStore {
    let store = MemoryStore::new();
    store.load(&Want::default()).unwrap();
    store
}

fn a_write(state: StateFile) -> VolumeWrite {
    VolumeWrite {
        volume: pgdata(),
        record: volume(),
        state: Some(state),
    }
}

#[test]
fn a_volume_folder_and_its_state_and_record_are_private_and_inside_the_volumes_folder() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();

    let folder = workdir.volume(&lock, &pgdata(), None).unwrap();
    folder.put_state(&volume_state(3, "abc")).unwrap();
    folder.put_record(&volume()).unwrap();

    assert_eq!(
        folder.state_path(),
        scratch.path("state/volumes/pgdata/terraform.tfstate")
    );
    assert_eq!(folder.record().unwrap(), Some(volume()));
    for private in ["volumes", "volumes/pgdata"] {
        assert_eq!(mode(&scratch.path(&format!("state/{private}"))), 0o700);
    }
    for file in ["terraform.tfstate", "record.json"] {
        assert_eq!(
            mode(&scratch.path(&format!("state/volumes/pgdata/{file}"))),
            0o600
        );
    }
}

#[test]
fn a_volume_folder_goes_when_the_store_holds_its_state_and_stays_when_it_holds_a_newer_one() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();
    let rows = [("the stored state", 3, false), ("a newer state", 4, true)];
    for (case, serial, stays) in rows {
        let store = loaded_store();
        let folder = workdir.volume(&lock, &pgdata(), None).unwrap();
        folder.put_state(&volume_state(serial, "abc")).unwrap();

        folder
            .write_through(&store, a_write(volume_state(3, "abc")))
            .unwrap();

        assert_eq!(
            scratch.path("state/volumes/pgdata").exists(),
            stays,
            "{case}"
        );
        fs::remove_dir_all(scratch.path("state/volumes")).ok();
    }
}

#[test]
fn a_volume_folder_holding_exactly_the_state_its_row_holds_goes_when_dropped_and_another_stays() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();
    let rows = [
        ("the state of the row", 3, false),
        ("a newer state", 4, true),
    ];
    for (case, serial, stays) in rows {
        let store = loaded_store();
        store.write_volume(a_write(volume_state(3, "abc"))).unwrap();
        let held = store
            .load(&Want {
                volume_states: [pgdata()].into(),
                ..Want::default()
            })
            .unwrap();
        {
            let folder = workdir
                .volume(&lock, &pgdata(), Some(&held.volumes[&pgdata()]))
                .unwrap();
            folder.put_state(&volume_state(serial, "abc")).unwrap();
        }

        assert_eq!(
            scratch.path("state/volumes/pgdata").exists(),
            stays,
            "{case}"
        );
        fs::remove_dir_all(scratch.path("state/volumes")).ok();
    }
}

#[test]
fn a_refreshed_copy_that_still_holds_the_volume_replaces_the_state_and_goes() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();
    let folder = workdir.volume(&lock, &pgdata(), None).unwrap();
    folder.put_state(&volume_state(3, "abc")).unwrap();
    let copy = folder.state_path().with_extension("refreshed");
    fs::write(&copy, volume_state(4, "abc").bytes()).unwrap();

    let taken = folder.take_refreshed(&copy).unwrap();

    assert_eq!(taken.bytes(), volume_state(4, "abc").bytes());
    assert_eq!(folder.state().unwrap().unwrap().bytes(), taken.bytes());
    assert!(!copy.exists());
    assert_eq!(mode(&folder.state_path()), 0o600);
}

#[test]
fn a_refreshed_copy_that_lost_the_volume_is_deleted_and_the_state_stays_and_the_refusal_names_it() {
    let lost = br#"{"serial": 4, "lineage": "abc", "resources": []}"#;
    let held = include_str!("fixtures/volume-state.json");
    let rows = [
        (
            "a state with the volume",
            Some(held),
            "Vultr no longer lists the volume pgdata (00000000-0000-4000-8000-000000000001)",
        ),
        ("no state", None, "Vultr no longer lists the volume pgdata"),
    ];
    for (case, before, said) in rows {
        let scratch = PrivateDir::new("drydock-volume-test").unwrap();
        let workdir = Workdir::new(scratch.path("state"));
        let lock = workdir.lock().unwrap();
        let folder = workdir.volume(&lock, &pgdata(), None).unwrap();
        if let Some(before) = before {
            folder
                .put_state(&StateFile::parse(before.as_bytes().to_vec()).unwrap())
                .unwrap();
        }
        let copy = folder.state_path().with_extension("refreshed");
        fs::write(&copy, lost).unwrap();

        let refused = folder.take_refreshed(&copy).unwrap_err();

        assert_eq!(refused.to_string(), said, "{case}");
        assert!(!copy.exists(), "{case}");
        assert_eq!(
            folder.state().unwrap().map(|state| state.bytes().to_vec()),
            before.map(|text| text.as_bytes().to_vec()),
            "{case}"
        );
    }
}

#[test]
fn a_write_for_another_volume_is_refused_and_the_folder_is_left_as_it_is() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();
    let folder = workdir.volume(&lock, &pgdata(), None).unwrap();
    folder.put_state(&volume_state(3, "abc")).unwrap();
    let store = loaded_store();
    let mut other = a_write(volume_state(3, "abc"));
    other.volume = VolumeName::try_from("scratch".to_owned()).unwrap();

    let refused = folder.write_through(&store, other).unwrap_err();

    assert_eq!(
        refused.to_string(),
        "the write is for scratch, not for pgdata: its folder is left as it is"
    );
    assert!(
        scratch
            .path("state/volumes/pgdata/terraform.tfstate")
            .exists()
    );
}

#[test]
fn removing_the_state_takes_its_backup_and_the_refresh_copy_and_keeps_the_rest() {
    let scratch = PrivateDir::new("drydock-volume-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();
    let mut folder = workdir.volume(&lock, &pgdata(), None).unwrap();
    folder.claim("vault-1").unwrap();
    folder.put_state(&volume_state(3, "abc")).unwrap();
    let path = scratch.path("state/volumes/pgdata");
    for file in ["terraform.tfstate.backup", "terraform.refreshed"] {
        fs::write(path.join(file), "tofu").unwrap();
    }

    folder.remove_state().unwrap();

    for gone in [
        "terraform.tfstate",
        "terraform.tfstate.backup",
        "terraform.refreshed",
    ] {
        assert!(!path.join(gone).exists(), "{gone}");
    }
    assert!(path.join("vault").exists());
}
