//! One drydock at a time works on a machine: the lock of the state folder.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;
use std::process::Command;

use drydock::private::PrivateDir;
use drydock::workdir::Workdir;

const REFUSED: &str = "another drydock is working on this machine: wait for it to finish";

#[test]
fn a_second_lock_of_the_same_folder_is_refused_until_the_first_is_dropped() {
    let scratch = PrivateDir::new("drydock-lock-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));

    let first = workdir.lock().unwrap();
    let second = workdir.lock();
    drop(first);
    let third = workdir.lock();

    assert_eq!(second.unwrap_err().to_string(), REFUSED);
    assert!(third.is_ok());
}

#[test]
fn the_lock_makes_the_state_folder_private_to_its_owner() {
    let scratch = PrivateDir::new("drydock-lock-test").unwrap();
    let state = scratch.path("state");

    let _lock = Workdir::new(&state).lock().unwrap();

    assert_eq!(
        fs::metadata(&state).unwrap().permissions().mode() & 0o777,
        0o700
    );
    assert!(state.join("lock").is_file());
}

#[test]
fn a_state_folder_made_earlier_with_a_wider_mode_is_made_private() {
    let scratch = PrivateDir::new("drydock-lock-test").unwrap();
    let state = scratch.path("state");
    fs::create_dir(&state).unwrap();
    fs::set_permissions(&state, fs::Permissions::from_mode(0o755)).unwrap();

    let _lock = Workdir::new(&state).lock().unwrap();

    assert_eq!(
        fs::metadata(&state).unwrap().permissions().mode() & 0o777,
        0o700
    );
}

#[test]
fn a_lock_that_cannot_be_taken_names_the_path_that_failed() {
    let scratch = PrivateDir::new("drydock-lock-test").unwrap();
    let a_file = scratch.path("state");
    fs::write(&a_file, "").unwrap();

    let failed = Workdir::new(&a_file).lock();

    assert!(
        failed
            .unwrap_err()
            .to_string()
            .contains(a_file.to_str().unwrap())
    );
}

// A copy of this test binary started with PROBE_STATE_DIR runs only the probe below.
#[test]
fn probe_of_the_lock_run_by_another_process() {
    let Some(state) = std::env::var_os("PROBE_STATE_DIR") else {
        return;
    };
    match Workdir::new(Path::new(&state)).lock() {
        Ok(_lock) => println!("PROBE ran"),
        Err(refused) => println!("PROBE {refused}"),
    }
}

fn probe(state: &Path) -> String {
    let out = Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "probe_of_the_lock_run_by_another_process",
            "--nocapture",
        ])
        .env("PROBE_STATE_DIR", state)
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&out.stdout);
    let line = text
        .lines()
        .find(|line| line.starts_with("PROBE "))
        .unwrap();
    line.trim_start_matches("PROBE ").to_owned()
}

#[test]
fn another_process_is_refused_while_the_lock_is_held_and_runs_once_it_is_dropped() {
    let scratch = PrivateDir::new("drydock-lock-test").unwrap();
    let state = scratch.path("state");
    let lock = Workdir::new(&state).lock().unwrap();

    let while_held = probe(&state);
    drop(lock);
    let after = probe(&state);

    assert_eq!((while_held.as_str(), after.as_str()), (REFUSED, "ran"));
}
