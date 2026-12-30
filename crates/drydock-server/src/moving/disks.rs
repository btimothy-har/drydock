//! The two volumes of a move: what is on them, the copy, the comparison, and who still uses one.

use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};

use drydock_core::error::{Error, Result};
use drydock_core::moving::TOO_SMALL;
use drydock_core::paths::Paths;
use drydock_core::process::{Cmd, Output, Program, Runner};

use crate::storage::run_ok;

/// Everything a file has beside its content: owner, mode, times, links, ACLs, extended attributes
/// and holes, with ids as numbers, for no account of the server has a container's. Times to the
/// nanosecond, for else rsync takes two of the same second for the same. What is no longer in the
/// old volume goes from the new one. ext4's own folder is each volume's own.
const ALIKE: [&str; 6] = [
    "-aHAXS",
    "--numeric-ids",
    "--modify-window=-1",
    "--delete",
    "--one-file-system",
    "--exclude=/lost+found",
];

/// rsync's statuses for "some files were not copied" and "some files were gone": a copy made
/// while the apps write meets both, and the last copy is what counts.
const PARTIAL: [i32; 2] = [23, 24];

/// What a filesystem holds and could hold, in bytes and in files.
pub(super) struct Usage {
    pub used: u64,
    pub files: u64,
    /// What the apps may fill, with what is in it already.
    room: u64,
    files_room: u64,
}

pub(super) fn usage(runner: &Runner, mounted_at: &Path) -> Result<Usage> {
    let ask = Cmd::new(Program::Stat)
        .args(["-f", "--printf", "%S %b %f %a %c %d"])
        .arg(mounted_at);
    let out = run_ok(runner, ask, "stat -f")?;
    let text = String::from_utf8_lossy(&out.stdout);
    let numbers: Vec<u64> = text.split(' ').filter_map(|n| n.parse().ok()).collect();
    let [block, blocks, free, available, files, files_free] = numbers[..] else {
        return Err(Error::failure(format!(
            "storage: stat -f {} gave {text:?}",
            mounted_at.display()
        )));
    };
    let used = blocks.saturating_sub(free) * block;
    let files_used = files.saturating_sub(files_free);
    Ok(Usage {
        used,
        files: files_used,
        room: used + available * block,
        files_room: files,
    })
}

/// How large a volume has to be for what a filesystem holds.
pub(super) fn needs(old: &Usage) -> u64 {
    // mkfs.ext4 makes one inode for each 16 KiB.
    volume_for(old.used).max(old.files * (16 << 10))
}

/// Bytes as whole GB, rounded up, or as MB below one.
fn shown(bytes: u64) -> String {
    match bytes.div_ceil(1 << 20) {
        mb if mb < 1024 => format!("{mb} MB"),
        mb => format!("{} GB", mb.div_ceil(1024)),
    }
}

/// The size of a volume that has room for `bytes`: ext4 keeps 5% for root, and its own tables
/// take up to 2%.
fn volume_for(bytes: u64) -> u64 {
    bytes / 92 * 100 + (64 << 20)
}

pub(super) fn too_small(volume: &str, room: u64, holds: u64) -> Error {
    Error::failure(format!(
        "storage: /data holds {} and volume {volume} has room for {}: {TOO_SMALL} {} or more",
        shown(holds),
        shown(room),
        shown(volume_for(holds))
    ))
}

/// Refuses a new volume that what `/data` holds does not fit on.
pub(super) fn fits(old: &Usage, new: &Usage, volume: &str) -> Result<()> {
    if old.used > new.room {
        return Err(too_small(volume, new.room, old.used));
    }
    if old.files > new.files_room {
        return Err(Error::failure(format!(
            "storage: /data holds {} files and volume {volume} has room for {}: {TOO_SMALL} {} or more",
            old.files,
            new.files_room,
            shown(needs(old))
        )));
    }
    Ok(())
}

/// Runs a program that says why it failed first, and a hint last, as mount and umount do.
fn run_mount(runner: &Runner, cmd: Cmd, what: &str) -> Result<()> {
    let out = runner.run(cmd)?;
    if out.status == 0 {
        return Ok(());
    }
    let stderr = String::from_utf8_lossy(&out.stderr);
    let why = stderr.lines().find(|line| !line.trim().is_empty());
    Err(Error::failure(format!(
        "storage: {what} failed: {}",
        why.unwrap_or("").trim()
    )))
}

pub(super) fn mount(runner: &Runner, disk: &Path, at: &Path, options: &str) -> Result<()> {
    let cmd = Cmd::new(Program::Mount)
        .args(["-t", "ext4", "-o", options])
        .arg(disk)
        .arg(at);
    run_mount(runner, cmd, "a mount")
}

pub(super) fn unmount(runner: &Runner, at: &Path) -> Result<()> {
    run_mount(runner, Cmd::new(Program::Umount).arg(at), "an unmount")
}

/// With what is mounted in it.
pub(super) fn unmount_all(runner: &Runner, at: &Path) -> Result<()> {
    let cmd = Cmd::new(Program::Umount).arg("-R").arg(at);
    run_mount(runner, cmd, "an unmount")
}

fn rsync(runner: &Runner, more: &[&str], from: &Path, to: &Path) -> Result<Output> {
    let content = |folder: &Path| format!("{}/", folder.display());
    runner.run(
        Cmd::new(Program::Rsync)
            .args(ALIKE)
            .args(more)
            .arg(content(from))
            .arg(content(to)),
    )
}

fn failed(what: &str, out: &Output) -> Error {
    let stderr = String::from_utf8_lossy(&out.stderr);
    let first = stderr.lines().find(|line| !line.trim().is_empty());
    Error::failure(format!(
        "storage: {what} failed (rsync exit {}): {}",
        out.status,
        first.unwrap_or("").trim()
    ))
}

/// Copies what differs. With `live`, the apps write meanwhile. With `checksum`, a file is looked
/// at by its content also when its size and time are the same.
pub(super) fn copy(
    runner: &Runner,
    from: &Path,
    to: &Path,
    live: bool,
    checksum: bool,
) -> Result<()> {
    let more: &[&str] = if checksum { &["--checksum"] } else { &[] };
    let out = rsync(runner, more, from, to)?;
    if out.status == 0 || (live && PARTIAL.contains(&out.status)) {
        return Ok(());
    }
    Err(failed("the copy", &out))
}

/// What differs between the two, each file's content read on both, as rsync names it.
pub(super) fn differences(runner: &Runner, from: &Path, to: &Path) -> Result<Vec<String>> {
    let out = rsync(
        runner,
        &["--checksum", "--dry-run", "--out-format=%i %n"],
        from,
        to,
    )?;
    if out.status != 0 {
        return Err(failed("the comparison", &out));
    }
    Ok(String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|line| !line.is_empty())
        .map(str::to_owned)
        .collect())
}

/// The sectors of 512 bytes that were read from the disk since it is there.
pub(super) fn sectors_read(paths: &Paths, disk: &Path) -> Option<u64> {
    let device = fs::canonicalize(disk).ok()?;
    let stat = fs::read_to_string(paths.block_devices().join(device.file_name()?).join("stat"));
    stat.ok()?.split_whitespace().nth(2)?.parse().ok()
}

/// The number of a disk, as the kernel writes it in `/proc`.
pub(super) fn number_of(disk: &Path) -> Result<Number> {
    fs::metadata(disk)
        .map(|meta| Number(meta.rdev()))
        .map_err(|e| Error::failure(format!("storage: cannot look at {}: {e}", disk.display())))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) struct Number(u64);

impl Number {
    fn major(self) -> u64 {
        ((self.0 >> 8) & 0xfff) | ((self.0 >> 32) & !0xfff)
    }

    fn minor(self) -> u64 {
        (self.0 & 0xff) | ((self.0 >> 12) & 0xffff_ff00)
    }
}

fn processes(paths: &Paths) -> Vec<PathBuf> {
    fs::read_dir(paths.proc_dir())
        .into_iter()
        .flatten()
        .filter_map(|entry| Some(entry.ok()?.path()))
        .filter(|path| {
            path.file_name()
                .is_some_and(|n| n.to_string_lossy().bytes().all(|b| b.is_ascii_digit()))
        })
        .collect()
}

/// `bash (process 812 of app-web)`.
fn named(paths: &Paths, process: &Path) -> String {
    let read = |file| fs::read_to_string(process.join(file)).unwrap_or_default();
    let status = read("status");
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:")?.split_whitespace().next());
    let passwd = fs::read_to_string(paths.passwd()).unwrap_or_default();
    let account = passwd.lines().find_map(|line| {
        let mut fields = line.split(':');
        let name = fields.next()?;
        (fields.nth(1) == uid).then_some(name)
    });
    format!(
        "{} (process {} of {})",
        read("comm").trim(),
        process.file_name().unwrap_or_default().to_string_lossy(),
        account.or(uid).unwrap_or("an unknown account")
    )
}

/// Whether a line of `/proc/<pid>/mountinfo` is a mount of the disk.
fn mounts(line: &str, disk: Number) -> bool {
    line.split(' ').nth(2) == Some(&format!("{}:{}", disk.major(), disk.minor()))
}

fn has_it_mounted(process: &Path, disk: Number) -> bool {
    fs::read_to_string(process.join("mountinfo"))
        .is_ok_and(|text| text.lines().any(|line| mounts(line, disk)))
}

fn has_it_open(process: &Path, disk: Number) -> bool {
    let on_it = |link: &Path| fs::metadata(link).is_ok_and(|meta| meta.dev() == disk.0);
    ["cwd", "root", "exe"]
        .iter()
        .any(|link| on_it(&process.join(link)))
        || fs::read_dir(process.join("fd"))
            .into_iter()
            .flatten()
            .flatten()
            .any(|fd| on_it(&fd.path()))
        || fs::read_to_string(process.join("maps")).is_ok_and(|text| {
            let mapped = format!("{:02x}:{:02x}", disk.major(), disk.minor());
            text.lines()
                .any(|line| line.split_whitespace().nth(3) == Some(&mapped))
        })
}

/// The processes that keep the disk in use: with a file, a folder or a mapping of it, or in a
/// mount namespace of their own that still has it. `mounted` is whether the server itself has it
/// mounted, which every process then sees.
pub(super) fn users(paths: &Paths, disk: Number, mounted: bool) -> Vec<String> {
    processes(paths)
        .iter()
        .filter(|process| has_it_open(process, disk) || (!mounted && has_it_mounted(process, disk)))
        .map(|process| named(paths, process))
        .collect()
}

/// Whether any process of the server sees the disk mounted.
pub(super) fn is_mounted(paths: &Paths, disk: Number) -> bool {
    processes(paths)
        .iter()
        .any(|process| has_it_mounted(process, disk))
}
