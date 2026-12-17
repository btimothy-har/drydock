//! The folder only its owner can enter, for a piece of plaintext that lives as long as a value.

use std::fs::{self, DirBuilder, File};
use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use drydock::private::PrivateDir;

fn mode(path: &std::path::Path) -> u32 {
    fs::metadata(path).unwrap().permissions().mode() & 0o777
}

#[test]
fn a_private_folder_is_made_in_the_temporary_folder_for_its_owner_alone_and_holds_private_files() {
    let dir = PrivateDir::new("drydock-private-test").unwrap();

    let file = dir.write("key", b"plain").unwrap();

    let folder = file.parent().unwrap();
    assert_eq!(folder.parent().unwrap(), std::env::temp_dir());
    let name = folder.file_name().unwrap().to_string_lossy();
    let random = name.strip_prefix("drydock-private-test-").unwrap();
    assert_eq!(random.len(), 12);
    assert!(
        random
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
    );
    assert_eq!(mode(folder), 0o700);
    assert_eq!(mode(&file), 0o600);
    assert_eq!(fs::read(&file).unwrap(), b"plain");
}

#[test]
fn a_private_folder_is_gone_with_what_it_holds_when_it_is_dropped() {
    let dir = PrivateDir::new("drydock-private-test").unwrap();
    let file = dir.write("key", b"plain").unwrap();
    let folder = file.parent().unwrap().to_path_buf();

    drop(dir);

    assert!(!folder.exists());
}

fn left_behind(prefix: &str, suffix: &str, age: Duration) -> PathBuf {
    let path = std::env::temp_dir().join(format!("{prefix}-{suffix}"));
    DirBuilder::new().mode(0o700).create(&path).unwrap();
    File::open(&path)
        .unwrap()
        .set_modified(SystemTime::now() - age)
        .unwrap();
    path
}

#[test]
fn only_an_old_folder_of_the_same_prefix_is_removed_as_stale() {
    let prefix = format!("drydock-stale-test-{}", std::process::id());
    let other = format!("drydock-other-test-{}", std::process::id());
    let day = Duration::from_secs(24 * 60 * 60);
    let old = left_behind(&prefix, "oldoldoldold", day * 2);
    let young = left_behind(&prefix, "youngyoungyo", Duration::from_secs(60));
    let foreign = left_behind(&other, "oldoldoldold", day * 2);
    let longer = left_behind(&format!("{prefix}0"), "oldoldoldold", day * 2);
    let dir = PrivateDir::new(&prefix).unwrap();

    dir.remove_stale();

    let survivors = (
        old.exists(),
        young.exists(),
        foreign.exists(),
        longer.exists(),
    );
    fs::remove_dir_all(&young).unwrap();
    fs::remove_dir_all(&foreign).unwrap();
    fs::remove_dir_all(&longer).unwrap();
    assert_eq!(survivors, (false, true, true, true));
}
