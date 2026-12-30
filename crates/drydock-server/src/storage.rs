//! The volume's disk: found by its serial, formatted only when it shows no data at all, mounted
//! at `/data` by a unit of our own, and grown to the size of the disk; and `storage-release`,
//! which unmounts it cleanly before its server is destroyed.
//!
//! `mkfs.ext4` here is the only command of the server program that writes over a volume. A move of
//! `/data` (`moving`) keeps marks of its own for when it may. For an apply it runs only on a disk
//! that `look` read as `Disk::Formattable`, after every check of the run has
//! passed: no signature, nothing mounted on `/data`, a readable disk of at least 2 MiB, and zeros
//! at both ends unless the format this server started on it was cut short. That format step stays
//! open only until the next apply that reaches this phase (one whose platform row passed),
//! whatever that apply asks for. What is left: a volume that leaves and comes back with no such
//! apply in between, or a root disk restored from a backup taken while a format ran, finds its
//! step open, and data it holds with no signature is formatted again.

use std::fs::{self, File};
use std::io::{self, Seek, SeekFrom, Write};
use std::os::unix::fs::FileExt;
use std::path::Path;

use super::accounts::Accounts;
use super::journal::Journal;
use super::moving;
use super::{Ctx, Report, require_root, say};
use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::paths::{APP_USER_PREFIX, DATA_DIR, DISK_BY_ID, NO_VOLUME_MARK, Paths};
use drydock_core::process::{Cmd, Output, Program, Runner};
use drydock_core::request::{Did, RequestStorage};

const MIB: u64 = 1 << 20;
pub(crate) const UNIT: &str = "data.mount";
const FORMAT_STEP: &str = "storage-format";
/// Ends every refusal of what a disk shows.
pub(crate) const REFUSED: &str =
    "drydock formats only a disk that shows no data at all and mounts only ext4";
const UNRECORDED: &str = "storage: /data is mounted but no volume is recorded for this server";
const HALF_MADE: &str =
    "if nothing was ever written to this volume, storage destroy then storage new";

/// The journal's name for a format of this volume's disk, open from just before `mkfs.ext4`
/// until it has ended. Only the next apply may finish it: an apply that does not format the disk
/// again, or a `mkfs.ext4` that fails, ends it.
fn format_step(storage: &RequestStorage) -> String {
    format!("{FORMAT_STEP} {}", storage.serial)
}

/// The label of a filesystem that a move of `/data` is still copying to.
pub(crate) const COPY_LABEL: &str = "drydock-copy";

pub(crate) enum Disk {
    /// No signature, and zeros in the first and the last MiB; or no signature and data at an
    /// end, after a format of it that this server started did not end.
    Formattable,
    /// One signature, ext4.
    Ext4 { uuid: String, label: String },
}

/// What the checks found, before anything was changed.
struct Seen {
    disk: Disk,
    /// `/data` is mounted from this disk.
    mounted: bool,
}

pub(crate) fn unit(uuid: &str) -> String {
    format!(
        "[Unit]\nDescription=drydock volume\n\n[Mount]\nWhat=/dev/disk/by-uuid/{uuid}\nWhere={DATA_DIR}\nType=ext4\nOptions=noatime,nofail,nosuid,nodev\n\n[Install]\nWantedBy=local-fs.target\n"
    )
}

fn first_line(bytes: &[u8]) -> String {
    String::from_utf8_lossy(bytes)
        .lines()
        .next()
        .unwrap_or("")
        .trim()
        .to_owned()
}

/// Runs `cmd`, failing with `storage: <what> failed: <its last line of error>` unless it exits 0:
/// mke2fs and resize2fs write their version first and the reason last.
pub(crate) fn run_ok(runner: &Runner, cmd: Cmd, what: &str) -> Result<Output> {
    let out = runner.run(cmd)?;
    if out.status != 0 {
        let stderr = String::from_utf8_lossy(&out.stderr);
        let last = stderr.lines().map(str::trim).rfind(|l| !l.is_empty());
        return Err(Error::failure(format!(
            "storage: {what} failed: {}",
            last.unwrap_or("")
        )));
    }
    Ok(out)
}

/// The source mounted on `/data`, or `None` when nothing is.
pub(crate) fn mounted_source(paths: &Paths, runner: &Runner) -> Result<Option<String>> {
    let cmd = Cmd::new(Program::Findmnt)
        .args(["-n", "-o", "SOURCE", "--mountpoint"])
        .arg(paths.data_dir());
    let out = runner.run(cmd)?;
    match out.status {
        0 => Ok(Some(first_line(&out.stdout))),
        1 if out.stderr.is_empty() => Ok(None),
        _ => Err(Error::failure(format!(
            "storage: findmnt failed: {}",
            first_line(&out.stderr)
        ))),
    }
}

fn unreadable(program: &str, out: &Output) -> String {
    match first_line(&out.stderr) {
        line if line.is_empty() => format!("an unreadable disk ({program} exit {})", out.status),
        line => format!("an unreadable disk ({program} exit {}: {line})", out.status),
    }
}

/// A block device's metadata has no length; seeking to its end gives it.
fn length(disk: &mut File) -> io::Result<u64> {
    disk.seek(SeekFrom::End(0))
}

pub(crate) fn size_of(disk: &Path) -> Result<u64> {
    File::open(disk)
        .and_then(|mut file| length(&mut file))
        .map_err(|e| refuse(format!("an unreadable disk ({e})")))
}

/// Makes an ext4 on the disk. The caller has seen with `probe` that nothing is on it: without a
/// terminal mke2fs does not look for an existing filesystem. Never -F, which overrides mke2fs's
/// own refusals (a mounted disk among them).
pub(crate) fn format(runner: &Runner, disk: &Path, label: Option<&str>) -> Result<()> {
    let mut mkfs = Cmd::new(Program::MkfsExt4).args(["-E", "nodiscard"]);
    if let Some(label) = label {
        mkfs = mkfs.args(["-L", label]);
    }
    run_ok(runner, mkfs.arg(disk), "mkfs.ext4").map(drop)
}

pub(crate) fn clear_label(runner: &Runner, disk: &Path) -> Result<()> {
    let clear = Cmd::new(Program::Tune2fs).args(["-L", ""]).arg(disk);
    run_ok(runner, clear, "tune2fs").map(drop)
}

/// Which end of the disk holds a byte that is not zero, if one does.
fn data_at_an_end(disk: &Path) -> io::Result<Option<&'static str>> {
    let mut file = File::open(disk)?;
    let size = length(&mut file)?;
    if size < 2 * MIB {
        return Err(io::Error::other("smaller than 2 MiB"));
    }
    let mut buf = vec![0; MIB as usize];
    for (end, offset) in [("first", 0), ("last", size - MIB)] {
        file.read_exact_at(&mut buf, offset)?;
        if buf.iter().any(|&b| b != 0) {
            return Ok(Some(end));
        }
    }
    Ok(None)
}

fn refuse(what: impl std::fmt::Display) -> Error {
    Error::failure(format!("storage: the disk has {what}: {REFUSED}"))
}

/// What the disk shows, or the refusal that names what it shows. Reads only. `format_open`: a
/// format of this disk that this server started did not end, so data at an end of a disk
/// showing no signature is that format's leftover and is made again.
pub(crate) fn probe(runner: &Runner, disk: &Path, format_open: bool) -> Result<Disk> {
    let blkid = runner.run(
        Cmd::new(Program::Blkid)
            .args(["-p", "-o", "export"])
            .arg(disk),
    )?;
    // 2 is "nothing found" and 8 "more than one signature", which blkid warns of on standard
    // error and wipefs names below.
    if ![0, 2, 8].contains(&blkid.status) || (blkid.status != 8 && !blkid.stderr.is_empty()) {
        return Err(refuse(unreadable("blkid", &blkid)));
    }
    let wipefs = runner.run(
        Cmd::new(Program::Wipefs)
            .args(["--no-act", "--noheadings", "--output", "TYPE"])
            .arg(disk),
    )?;
    if wipefs.status != 0 || !wipefs.stderr.is_empty() {
        return Err(refuse(unreadable("wipefs", &wipefs)));
    }
    let blkid_text = String::from_utf8_lossy(&blkid.stdout);
    let field = |key: &str| {
        blkid_text
            .lines()
            .find_map(|line| line.strip_prefix(key)?.strip_prefix('='))
            .map(str::to_owned)
    };
    // Each line wipefs prints is a signature, one with no type too.
    let mut signatures: Vec<String> = Vec::new();
    let listed = String::from_utf8_lossy(&wipefs.stdout)
        .lines()
        .map(|line| match line.trim() {
            "" => "(no type)".to_owned(),
            found => found.to_owned(),
        })
        .collect::<Vec<_>>();
    for found in listed
        .into_iter()
        .chain(field("TYPE"))
        .chain(field("PTTYPE"))
    {
        if !found.is_empty() && !signatures.contains(&found) {
            signatures.push(found);
        }
    }
    match (signatures.as_slice(), blkid.status) {
        ([], 2) => match data_at_an_end(disk) {
            Ok(None) => Ok(Disk::Formattable),
            Ok(Some(_)) if format_open => Ok(Disk::Formattable),
            // What a format cut short leaves, which no other server can tell from data.
            Ok(Some(end)) => Err(Error::failure(format!(
                "storage: the disk has data in its {end} MiB and no signature: {REFUSED}; {HALF_MADE}"
            ))),
            Err(e) => Err(refuse(format!("an unreadable disk ({e})"))),
        },
        ([], _) => Err(refuse(unreadable("blkid", &blkid))),
        ([one], 0) if one == "ext4" => field("UUID")
            .map(|uuid| Disk::Ext4 {
                uuid,
                label: field("LABEL").unwrap_or_default(),
            })
            .ok_or_else(|| refuse(unreadable("blkid", &blkid))),
        ([one], _) => Err(refuse(format!("the signature {one}"))),
        (many, _) => Err(refuse(format!("the signatures {}", many.join(", ")))),
    }
}

/// Every check, before any change: the disk is there and is not the system's, `/data` is not
/// another disk's, the disk shows nothing or one ext4, and an unmounted `/data` is empty.
fn look(ctx: &Ctx, storage: &RequestStorage) -> Result<Seen> {
    moving::allows(ctx.paths, storage)?;
    let disk = ctx.paths.disk(&storage.serial);
    if !disk.exists() {
        return Err(Error::failure(format!(
            "storage: no disk {DISK_BY_ID}{}: the volume is not attached to this server or not visible yet",
            storage.serial
        )));
    }
    let lsblk = Cmd::new(Program::Lsblk)
        .args(["-nr", "-o", "MOUNTPOINTS"])
        .arg(&disk);
    let mountpoints = run_ok(ctx.runner, lsblk, "lsblk")?.stdout;
    // `-r` writes a device's second mount point after an escaped newline.
    let holds_root = String::from_utf8_lossy(&mountpoints)
        .lines()
        .flat_map(|line| line.split("\\x0a"))
        .any(|point| point == "/");
    if holds_root {
        return Err(Error::failure(format!(
            "storage: the disk {} holds the root filesystem",
            storage.serial
        )));
    }
    let mounted = match mounted_source(ctx.paths, ctx.runner)? {
        None => false,
        Some(source) => match (fs::canonicalize(&source), fs::canonicalize(&disk)) {
            (Ok(a), Ok(b)) if a == b => true,
            _ => {
                return Err(Error::failure(
                    "storage: /data is mounted from another disk",
                ));
            }
        },
    };
    let format_open = !mounted
        && Journal::new(ctx.paths.journal())
            .open_steps()?
            .contains(&format_step(storage));
    let disk = probe(ctx.runner, &disk, format_open)?;
    if matches!(&disk, Disk::Ext4 { label, .. } if label == COPY_LABEL) {
        return Err(Error::failure(format!(
            "storage: volume {} holds an unfinished copy of another volume: storage move finishes it, or storage destroy then storage new",
            storage.volume
        )));
    }
    let data = ctx.paths.data_dir();
    let empty = match fs::symlink_metadata(&data) {
        Err(_) => true,
        Ok(meta) => {
            meta.is_dir()
                && fs::read_dir(&data).is_ok_and(|entries| {
                    entries
                        .map(|entry| entry.map(|entry| entry.file_name()))
                        .all(|name| name.is_ok_and(|name| name == NO_VOLUME_MARK))
                })
        }
    };
    if !mounted && !empty {
        return Err(Error::failure(
            "storage: /data on the root disk is not empty",
        ));
    }
    // mke2fs's own refusal of a mounted disk is not this code's guard to lean on.
    if mounted && matches!(disk, Disk::Formattable) {
        return Err(refuse("no signature while it is mounted on /data"));
    }
    Ok(Seen { disk, mounted })
}

/// With no volume, a unit of ours that is still there is named.
fn without_volume(ctx: &Ctx, report: &mut Report) {
    if ctx.paths.data_unit().exists() {
        report.note(UNRECORDED);
    }
}

fn mount_is_due(ctx: &Ctx, seen: &Seen) -> Result<bool> {
    let Disk::Ext4 { uuid, .. } = &seen.disk else {
        return Ok(true);
    };
    let current = files::read_optional(&ctx.paths.data_unit())?;
    Ok(!seen.mounted || current.as_deref() != Some(unit(uuid).as_str()))
}

/// The steps apply would take, but `storage-grow`: whether the filesystem is smaller than its
/// disk is known only to `resize2fs`, which has no dry run.
pub fn plan(ctx: &Ctx, report: &mut Report) -> Result<()> {
    let Some(storage) = &ctx.request.storage else {
        without_volume(ctx, report);
        return Ok(());
    };
    let seen = look(ctx, storage)?;
    if matches!(seen.disk, Disk::Formattable) {
        report.step("storage-format", Did::Created);
    }
    let did = if mount_is_due(ctx, &seen)? {
        Did::Created
    } else {
        Did::Unchanged
    };
    report.step("storage-mount", did);
    Ok(())
}

pub fn apply(ctx: &Ctx, report: &mut Report) -> Result<()> {
    require_root(ctx.runner, "apply")?;
    let journal = Journal::new(ctx.paths.journal());
    let wanted = ctx.request.storage.as_ref().map(format_step);
    // A format left open is finished only by the next apply, and only for its own volume.
    for open in journal.open_steps()? {
        let format = open
            .strip_prefix(FORMAT_STEP)
            .is_some_and(|s| s.starts_with(' '));
        if format && Some(&open) != wanted.as_ref() {
            journal.done(&open)?;
        }
    }
    let Some(storage) = &ctx.request.storage else {
        without_volume(ctx, report);
        return Ok(());
    };
    let step = format_step(storage);
    let looked = look(ctx, storage);
    if !matches!(
        looked,
        Ok(Seen {
            disk: Disk::Formattable,
            ..
        })
    ) && journal.open_steps()?.contains(&step)
    {
        journal.done(&step)?;
    }
    let seen = looked?;
    let disk = ctx.paths.disk(&storage.serial);
    let seen = if matches!(seen.disk, Disk::Formattable) {
        // The journal keeps the format open while it runs, so a run cut during it is finished
        // by the next if the disk still shows no signature.
        journal.start(&step)?;
        let made = format(ctx.runner, &disk, None);
        journal.done(&step)?;
        made?;
        report.step("storage-format", Did::Created);
        Seen {
            disk: probe(ctx.runner, &disk, false)?,
            mounted: false,
        }
    } else {
        seen
    };
    let Disk::Ext4 { uuid, .. } = &seen.disk else {
        return Err(Error::failure(
            "storage: mkfs.ext4 left no ext4 on the disk",
        ));
    };
    if mount_is_due(ctx, &seen)? {
        if !seen.mounted {
            // Immutable while nothing is mounted on it, so nothing fills the root disk there.
            let data = ctx.paths.data_dir();
            fs::create_dir_all(&data)
                .map_err(|e| Error::failure(format!("cannot make {}: {e}", data.display())))?;
            run_ok(
                ctx.runner,
                Cmd::new(Program::Chattr).arg("+i").arg(&data),
                "chattr",
            )?;
        }
        files::write_atomic(&ctx.paths.data_unit(), unit(uuid).as_bytes(), 0o644, 0o755)?;
        run_ok(
            ctx.runner,
            Cmd::new(Program::Systemctl).arg("daemon-reload"),
            "systemctl daemon-reload",
        )?;
        let start = Cmd::new(Program::Systemctl).args(["enable", "--now", UNIT]);
        let out = ctx.runner.run(start)?;
        if out.status != 0 {
            return Err(Error::failure(format!(
                "storage: /data was not mounted: {}",
                first_line(&out.stderr)
            )));
        }
        report.step("storage-mount", Did::Created);
    } else {
        report.step("storage-mount", Did::Unchanged);
    }
    let out = run_ok(
        ctx.runner,
        Cmd::new(Program::Resize2fs).arg(&disk),
        "resize2fs",
    )?;
    let said = [out.stdout, out.stderr].concat();
    let nothing = String::from_utf8_lossy(&said).contains("Nothing to do");
    report.step(
        "storage-grow",
        if nothing {
            Did::Unchanged
        } else {
            Did::Changed
        },
    );
    Ok(())
}

/// `drydock-server storage-release`: ends every app account's user manager (which waits for its
/// containers to stop), syncs, and unmounts `/data`. Deletes nothing and removes no unit.
pub fn release(paths: &Paths, runner: &Runner, out: &mut dyn Write) -> Result<()> {
    require_root(runner, "storage-release")?;
    if let Some(why) = moving::under_way(paths)? {
        return Err(Error::failure(format!("storage: {why}")));
    }
    if mounted_source(paths, runner)?.is_none() {
        return say(out, "storage: already unmounted");
    }
    let accounts = Accounts::load(&paths.passwd())?;
    let managers: Vec<String> = accounts
        .app_names()
        .into_iter()
        .filter_map(|app| accounts.uid_of(&format!("{APP_USER_PREFIX}{app}")))
        .map(|uid| format!("user@{uid}.service"))
        .collect();
    // In one call, so that they stop side by side: each has minutes to end its apps.
    if !managers.is_empty() {
        let stop = Cmd::new(Program::Systemctl).arg("stop").args(&managers);
        let what = format!("systemctl stop {}", managers.join(" "));
        run_ok(runner, stop, &what)?;
    }
    run_ok(runner, Cmd::new(Program::Sync), "sync")?;
    let stop = runner.run(Cmd::new(Program::Systemctl).args(["stop", UNIT]))?;
    if mounted_source(paths, runner)?.is_some() {
        let why = match first_line(&stop.stderr) {
            line if line.is_empty() => "it is still mounted".to_owned(),
            line => line,
        };
        return Err(Error::failure(format!("storage: /data is in use: {why}")));
    }
    say(out, "storage: unmounted")
}
