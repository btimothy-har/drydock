//! The move of `/data` to another volume. It hangs on nobody's connection: `move start` writes down
//! what is wanted and starts a unit, and `move run`, which the unit runs now, after a failure and
//! at every boot, does the work or goes on with it.
//!
//! What keeps the data:
//!
//! - One volume holds everything at every moment, and it is the one that the unit of `/data` names.
//!   That file is replaced in one step, and the step is the switch: a move that is gone on with
//!   reads the file, not its own notes, to know on which side of the switch it is.
//! - Before the last copy the apps are stopped, and the old volume is taken from `/data` and mounted
//!   read-only where only root can enter. What still uses it shows then, and nothing can write to it
//!   any more: a login finds an empty folder that is closed to writing.
//! - The new volume is unmounted and mounted again, read-only, before the comparison: what is
//!   compared is what is on the disk, and nothing changes it after.
//! - A cut before the switch starts again with the last copy, however far it was. After a restart of
//!   the server the apps have run on the old volume since.
//! - The folder under the mount holds a file, for good: with nothing mounted there, a drydock that
//!   knows no moves refuses to mount a volume, and so never the old one or a half-made copy.
//! - Until the switch the new filesystem has the label `COPY_LABEL`: no apply takes it for a volume
//!   with data, and a move finds its own copy by it.

mod apps;
mod disks;

use std::fs::{self, DirBuilder, File};
use std::io::Write;
use std::os::unix::fs::DirBuilderExt;
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use drydock_core::error::{Error, Result};
use drydock_core::files;
use drydock_core::moving::{MoveStage, MoveStatus, MoveStep, NOT_EMPTY, Progress, UNFIT};
use drydock_core::paths::{DATA_DIR, MOVE_TOOL_LINK, NO_VOLUME_MARK, Paths};
use drydock_core::process::{Cmd, Program, Runner};
use drydock_core::request::{RequestStorage, WireVersion};

use crate::platform::{point, tool_path};
use crate::storage::{self, COPY_LABEL, Disk, UNIT as DATA_UNIT, mounted_source, run_ok};
use crate::update::{load, lock, save, sync};
use crate::{require_root, say, systemctl};

const UNIT: &str = "drydock-move.service";
const WAIT_VAR: &str = "DRYDOCK_MOVE_WAIT";
/// How `/data` is mounted, but for what a move adds.
const OPTIONS: &str = "noatime,nosuid,nodev";
/// The copies made while the apps run: another is made while the last took longer than
/// `SHORT_COPY`, for what a copy takes is about what the apps are down for the last one.
const LIVE_COPIES: u32 = 3;
const SHORT_COPY: Duration = Duration::from_secs(60);
/// The last copy is made again, by content, when the comparison finds a difference.
const LAST_COPIES: u32 = 3;

/// How long the move waits for what it cannot hurry.
pub struct Waits {
    /// For a disk to appear, and for the containers to run again.
    pub long: Duration,
    /// For what still uses the old volume to let go of it.
    pub short: Duration,
    pub pause: Duration,
}

impl Waits {
    /// 2 minutes and 20 seconds, or both the whole seconds in `DRYDOCK_MOVE_WAIT`.
    pub fn from_env() -> Result<Waits> {
        let (long, short) = match std::env::var(WAIT_VAR) {
            Ok(value) if !value.is_empty() => {
                let seconds = value.parse().map_err(|_| {
                    Error::failure(format!("{WAIT_VAR} must be a whole number of seconds"))
                })?;
                (seconds, seconds)
            }
            _ => (120, 20),
        };
        Ok(Waits {
            long: Duration::from_secs(long),
            short: Duration::from_secs(short),
            pause: Duration::from_millis(500),
        })
    }

    fn until(&self, time: Duration, mut done: impl FnMut() -> Result<bool>) -> Result<bool> {
        let start = Instant::now();
        loop {
            if done()? {
                return Ok(true);
            }
            if start.elapsed() >= time {
                return Ok(false);
            }
            thread::sleep(self.pause);
        }
    }
}

// `KillMode=mixed`: at a shutdown the program ends first, so that it never takes the end of its
// rsync for a failed copy. A SIGTERM from anywhere else counts as a clean end for systemd, and is
// named here, for the apps may be stopped just then. At a boot it waits until the server's services
// are up: one that is being given a mount namespace of its own while `/data` is unmounted keeps the
// old volume in it. It does not wait for `/data`, which may be what it has to put right.
/// What the new volume's disk shows. A refusal of it says that no move can use this volume.
fn probe_new(
    runner: &Runner,
    disk: &Path,
    new: &RequestStorage,
    format_open: bool,
) -> Result<Disk> {
    storage::probe(runner, disk, format_open).map_err(|e| {
        if !e.message.contains(storage::REFUSED) {
            return e;
        }
        let shows = e.message.trim_start_matches("storage: ");
        Error::failure(format!("storage: volume {} {UNFIT}: {shows}", new.volume))
    })
}

fn unit() -> String {
    format!(
        "[Unit]\nDescription=drydock's move of {DATA_DIR} to another volume\nAfter=multi-user.target\nStartLimitIntervalSec=0\n\n[Service]\nEnvironment=LANG=C.UTF-8\nExecStart={MOVE_TOOL_LINK}/bin/drydock-server move run\nRestart=on-failure\nRestartForceExitStatus=SIGTERM\nRestartSec=10\nKillMode=mixed\nOOMScoreAdjust=-900\n\n[Install]\nWantedBy=multi-user.target\n"
    )
}

pub(crate) fn load_step(paths: &Paths) -> Result<Option<MoveStep>> {
    load(&paths.move_step())
}

/// The move that has not ended, in the words of a refusal.
pub(crate) fn under_way(paths: &Paths) -> Result<Option<String>> {
    Ok(load_step(paths)?
        .filter(|step| !step.stage.ended())
        .map(|step| words(&step)))
}

fn words(step: &MoveStep) -> String {
    let (from, to) = (&step.from.volume, &step.to.volume);
    format!(
        "the move of /data from volume {from} to {to} has not ended: drydock storage move {from} {to} finishes it"
    )
}

/// Refuses what an apply wants of the volume when a move says otherwise: while the apps are kept
/// stopped nothing touches `/data`, and once the data is on the new volume the old one is never
/// mounted there again.
pub(crate) fn allows(paths: &Paths, wanted: &RequestStorage) -> Result<()> {
    let Some(step) = load_step(paths)? else {
        return Ok(());
    };
    if step.stage.apps_down() {
        return Err(Error::failure(format!("storage: {}", words(&step))));
    }
    if step.stage == MoveStage::Moved && step.from.serial == wanted.serial {
        return Err(Error::failure(format!(
            "storage: the data of volume {0} was moved to {1}, and what is on it is out of date: drydock storage move {0} {1} finishes the move",
            step.from.volume, step.to.volume
        )));
    }
    Ok(())
}

fn is_at_data(paths: &Paths, runner: &Runner, volume: &RequestStorage) -> Result<bool> {
    let Some(source) = mounted_source(paths, runner)? else {
        return Ok(false);
    };
    Ok(matches!(
        (fs::canonicalize(source), fs::canonicalize(paths.disk(&volume.serial))),
        (Ok(a), Ok(b)) if a == b
    ))
}

/// The points of `MOVE_DIR` that the volumes are mounted at.
fn old_at(paths: &Paths) -> PathBuf {
    paths.move_dir().join("old")
}

fn new_at(paths: &Paths) -> PathBuf {
    paths.move_dir().join("new")
}

/// Where the root filesystem is mounted a second time, for a moment.
fn root_at(paths: &Paths) -> PathBuf {
    paths.move_dir().join("root")
}

/// Whether anything is mounted at `at`.
fn holds_a_mount(runner: &Runner, at: &Path) -> Result<bool> {
    let ask = Cmd::new(Program::Findmnt)
        .args(["-n", "-o", "SOURCE", "--mountpoint"])
        .arg(at);
    Ok(runner.run(ask)?.status == 0)
}

fn wait_for_disk(paths: &Paths, waits: &Waits, volume: &RequestStorage) -> Result<PathBuf> {
    let disk = paths.disk(&volume.serial);
    if waits.until(waits.long, || Ok(disk.exists()))? {
        return Ok(disk);
    }
    Err(Error::failure(format!(
        "storage: the disk of volume {} is not on this server",
        volume.volume
    )))
}

/// Writes down that `/data` is to move from one volume to the other and starts the unit, which goes
/// on by itself. It runs under the server's lock. Everything that can be refused is refused here,
/// before anything is changed.
pub fn start(
    exe: &Path,
    paths: &Paths,
    runner: &Runner,
    waits: &Waits,
    (from, to): (RequestStorage, RequestStorage),
    out: &mut impl Write,
) -> Result<()> {
    require_root(runner, "move start")?;
    let last = load_step(paths)?;
    let same = last
        .as_ref()
        .is_some_and(|step| step.from == from && step.to == to);
    if let Some(step) = last.as_ref().filter(|step| !step.stage.ended()) {
        if !same {
            return Err(Error::failure(format!("storage: {}", words(step))));
        }
        systemctl(runner, &["start", "--no-block", UNIT])?;
        return say(out, "move: already under way");
    }
    if same && is_at_data(paths, runner, &to)? {
        return say(out, "move: already done");
    }
    if from.serial == to.serial {
        return Err(Error::failure("storage: the two volumes are the same"));
    }
    if !runner.can_start(Program::Rsync) {
        return Err(Error::failure(
            "storage: this server has no rsync, which copies the data: sudo apt-get install rsync",
        ));
    }
    if !is_at_data(paths, runner, &from)? {
        return Err(Error::failure(format!(
            "storage: /data is not mounted from volume {}",
            from.volume
        )));
    }
    let disk = wait_for_disk(paths, waits, &to)?;
    let points = run_ok(
        runner,
        Cmd::new(Program::Lsblk)
            .args(["-nr", "-o", "MOUNTPOINTS"])
            .arg(&disk),
        "lsblk",
    )?;
    if !points.stdout.trim_ascii().is_empty() {
        return Err(Error::failure(format!(
            "storage: volume {} is mounted at {}",
            to.volume,
            String::from_utf8_lossy(&points.stdout).trim()
        )));
    }
    // What a try that gave up left down, and nobody started since: nothing else remembers it.
    let mut left_down = Vec::new();
    if let Some(step) = last
        .as_ref()
        .filter(|step| step.stage == MoveStage::Failed && !step.not_back.is_empty())
    {
        let running = apps::containers(paths, runner, &step.managers);
        left_down.clone_from(&step.not_back);
        left_down.retain(|container| !running.contains(container));
    }
    let ours = last.filter(|_| same).and_then(|step| step.uuid);
    let (stage, uuid) = match probe_new(runner, &disk, &to, false)? {
        Disk::Formattable => (MoveStage::Preparing, None),
        // What an earlier try of this same move copied: it is gone on with.
        Disk::Ext4 { uuid, label } if label == COPY_LABEL && ours.as_ref() == Some(&uuid) => {
            (MoveStage::Copying, Some(uuid))
        }
        Disk::Ext4 { .. } => {
            return Err(Error::failure(format!(
                "storage: volume {} {NOT_EMPTY}",
                to.volume
            )));
        }
    };
    let holds = disks::usage(runner, &paths.data_dir())?.used;
    let size = storage::size_of(&disk)?;
    if size < holds {
        return Err(disks::too_small(to.volume.as_str(), size, holds));
    }
    point(&paths.move_tool_link(), tool_path(paths, exe)?)
        .map_err(|e| Error::failure(format!("cannot link the tool: {e}")))?;
    files::write_atomic(&paths.move_unit(), unit().as_bytes(), 0o644, 0o755)?;
    // Before anything is written down: from then on a boot has to find the unit.
    for args in [&["daemon-reload"][..], &["enable", UNIT]] {
        systemctl(runner, args)?;
    }
    let step = MoveStep {
        from,
        to,
        stage,
        uuid,
        managers: Vec::new(),
        ran: Vec::new(),
        not_back: left_down,
        compared_from: None,
        why: None,
    };
    save(&paths.move_step(), &step)?;
    systemctl(runner, &["start", "--no-block", UNIT])?;
    say(out, "move: started")
}

/// What the server says of the last move: where it stands, and whether the old volume may leave.
pub fn status(paths: &Paths, runner: &Runner, out: &mut impl Write) -> Result<()> {
    require_root(runner, "move status")?;
    let step = load_step(paths)?;
    let old_may_leave = match &step {
        Some(step) if step.stage == MoveStage::Moved => {
            let old = paths.disk(&step.from.serial);
            is_at_data(paths, runner, &step.to)?
                && (!old.exists() || !disks::is_mounted(paths, disks::number_of(&old)?))
        }
        _ => false,
    };
    let data = paths.data_dir();
    let needs = match holds_a_mount(runner, &data)? {
        true => Some(disks::needs(&disks::usage(runner, &data)?)),
        false => None,
    };
    let status = MoveStatus {
        version: WireVersion,
        needs,
        progress: step.as_ref().and_then(|step| progress(paths, runner, step)),
        step,
        old_may_leave,
    };
    say(out, &serde_json::to_string(&status)?)
}

fn progress(paths: &Paths, runner: &Runner, step: &MoveStep) -> Option<Progress> {
    let old = match step.stage {
        MoveStage::Copying => paths.data_dir(),
        MoveStage::LastCopy | MoveStage::Comparing => old_at(paths),
        _ => return None,
    };
    let new = new_at(paths);
    if !holds_a_mount(runner, &new).ok()? {
        return None;
    }
    let of = disks::usage(runner, &old).ok()?.used;
    let done = if step.stage == MoveStage::Comparing {
        let now = disks::sectors_read(paths, &paths.disk(&step.to.serial))?;
        now.saturating_sub(step.compared_from?) * 512
    } else {
        disks::usage(runner, &new).ok()?.used
    };
    Some(Progress {
        done: done.min(of),
        of,
    })
}

/// Goes on with the move that has not ended, if there is one, to its end.
pub fn run(paths: &Paths, runner: &Runner, waits: &Waits) -> Result<()> {
    require_root(runner, "move run")?;
    let Some(step) = load_step(paths)?.filter(|step| !step.stage.ended()) else {
        return Ok(());
    };
    let mut mover = Mover {
        paths,
        runner,
        waits,
        step,
        alone: None,
    };
    let mut done = mover.free_the_root();
    if done.is_ok() && !mover.switched()? {
        done = mover.name_the_old().and_then(|()| mover.up_to_the_switch());
    }
    if done.is_ok() {
        done = mover.after_the_switch();
    }
    let Err(error) = done else { return Ok(()) };
    // There is no way back once the unit names the new volume: systemd starts this again.
    if mover.switched()? {
        mover.step.why = Some(error.message.clone());
        save(&paths.move_step(), &mover.step)?;
        return Err(error);
    }
    mover.give_up(error)
}

struct Mover<'a> {
    paths: &'a Paths,
    runner: &'a Runner,
    waits: &'a Waits,
    step: MoveStep,
    /// The server's lock. It is not held for the first copy, which can take hours, and is from the
    /// stop of the apps until the move has ended.
    alone: Option<File>,
}

impl Mover<'_> {
    fn hold_the_lock(&mut self) -> Result<()> {
        if self.alone.is_none() {
            self.alone = Some(lock(&self.paths.lock_file())?);
        }
        Ok(())
    }

    fn at(&mut self, stage: MoveStage) -> Result<()> {
        self.step.stage = stage;
        save(&self.paths.move_step(), &self.step)
    }

    fn data_unit_for(&self, uuid: &str) -> String {
        storage::unit(uuid)
    }

    fn names_the_new(&self) -> Result<bool> {
        let Some(uuid) = &self.step.uuid else {
            return Ok(false);
        };
        let named = files::read_optional(&self.paths.data_unit())?;
        Ok(named.as_deref() == Some(&self.data_unit_for(uuid)))
    }

    /// Whether the switch was made: the unit of `/data` names the new volume, and the move had come
    /// as far as that.
    fn switched(&self) -> Result<bool> {
        let far = matches!(self.step.stage, MoveStage::Switching | MoveStage::Starting);
        Ok(far && self.names_the_new()?)
    }

    /// Before the switch the unit names the old volume. Only somebody else can have changed it: the
    /// apply of a drydock that knows no moves, while this program was cut off with nothing at
    /// `/data`, takes the unfinished copy for a volume with data.
    fn name_the_old(&mut self) -> Result<()> {
        if !self.names_the_new()? {
            return Ok(());
        }
        self.hold_the_lock()?;
        let old = wait_for_disk(self.paths, self.waits, &self.step.from)?;
        let Disk::Ext4 { uuid, .. } = storage::probe(self.runner, &old, false)? else {
            return Err(Error::failure(format!(
                "storage: volume {} holds no filesystem",
                self.step.from.volume
            )));
        };
        if is_at_data(self.paths, self.runner, &self.step.to)? {
            systemctl(self.runner, &["stop", DATA_UNIT])?;
        }
        self.name_at_data(&uuid)?;
        systemctl(self.runner, &["daemon-reload"])
    }

    /// The unit of `/data` names this filesystem, on the disk too, when this returns.
    fn name_at_data(&self, uuid: &str) -> Result<()> {
        let path = self.paths.data_unit();
        files::write_atomic(&path, self.data_unit_for(uuid).as_bytes(), 0o644, 0o755)?;
        sync(path.parent().unwrap_or(Path::new("/")))
    }

    fn folder(&self, path: &Path) -> Result<()> {
        DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path)
            .map_err(|e| Error::failure(format!("cannot make {}: {e}", path.display())))
    }

    fn mount(&self, disk: &Path, at: &Path, access: &str) -> Result<()> {
        self.free(at)?;
        self.folder(at)?;
        disks::mount(self.runner, disk, at, &format!("{access},{OPTIONS}"))
    }

    /// Nothing is mounted at `at` when this returns.
    fn free(&self, at: &Path) -> Result<()> {
        while holds_a_mount(self.runner, at)? {
            disks::unmount(self.runner, at)?;
        }
        Ok(())
    }

    /// The old volume is at `/data`, where the unit has it.
    fn old_at_data(&self) -> Result<()> {
        self.free(&old_at(self.paths))?;
        if mounted_source(self.paths, self.runner)?.is_none() {
            systemctl(self.runner, &["daemon-reload"])?;
            systemctl(self.runner, &["start", DATA_UNIT])?;
        }
        if is_at_data(self.paths, self.runner, &self.step.from)? {
            return Ok(());
        }
        Err(Error::failure(format!(
            "storage: /data is not mounted from volume {}",
            self.step.from.volume
        )))
    }

    fn up_to_the_switch(&mut self) -> Result<()> {
        let old = wait_for_disk(self.paths, self.waits, &self.step.from)?;
        let new = wait_for_disk(self.paths, self.waits, &self.step.to)?;
        if matches!(
            self.step.stage,
            MoveStage::Preparing | MoveStage::Formatting
        ) {
            self.hold_the_lock()?;
            self.format(&new)?;
            self.alone = None;
        }
        if self.step.stage == MoveStage::Copying {
            self.copy_while_the_apps_run(&new)?;
        }
        self.hold_the_lock()?;
        self.stop_the_apps(&old)?;
        self.copy_the_rest(&new)?;
        self.switch()
    }

    fn format(&mut self, disk: &Path) -> Result<()> {
        let again = self.step.stage == MoveStage::Formatting;
        // An ext4 found here when the format was cut is its own, whole or not; but the disk may
        // have been elsewhere since, so it is taken only when it holds nothing.
        let make = match probe_new(self.runner, disk, &self.step.to, again)? {
            Disk::Formattable => true,
            Disk::Ext4 { label, .. } if again && label == COPY_LABEL => {
                let at = new_at(self.paths);
                self.mount(disk, &at, "ro")?;
                let empty = fs::read_dir(&at).is_ok_and(|entries| {
                    entries
                        .flatten()
                        .all(|entry| entry.file_name() == "lost+found")
                });
                self.free(&at)?;
                if !empty {
                    return Err(self.not_empty());
                }
                false
            }
            Disk::Ext4 { .. } => return Err(self.not_empty()),
        };
        if make {
            self.at(MoveStage::Formatting)?;
            storage::format(self.runner, disk, Some(COPY_LABEL))?;
        }
        match storage::probe(self.runner, disk, false)? {
            Disk::Ext4 { uuid, .. } => self.step.uuid = Some(uuid),
            Disk::Formattable => {
                return Err(Error::failure(
                    "storage: mkfs.ext4 left no ext4 on the disk",
                ));
            }
        }
        self.at(MoveStage::Copying)
    }

    fn not_empty(&self) -> Error {
        Error::failure(format!(
            "storage: volume {} {NOT_EMPTY}",
            self.step.to.volume
        ))
    }

    fn is_room(&self) -> Result<()> {
        let old = disks::usage(self.runner, &self.paths.data_dir())?;
        let new = disks::usage(self.runner, &new_at(self.paths))?;
        disks::fits(&old, &new, self.step.to.volume.as_str())
    }

    fn copy_while_the_apps_run(&mut self, new: &Path) -> Result<()> {
        self.old_at_data()?;
        let at = new_at(self.paths);
        self.mount(new, &at, "rw")?;
        for _ in 0..LIVE_COPIES {
            self.is_room()?;
            let start = Instant::now();
            disks::copy(self.runner, &self.paths.data_dir(), &at, true, false)?;
            if start.elapsed() < SHORT_COPY {
                break;
            }
        }
        self.is_room()
    }

    /// Marks the folder that `/data` is mounted on, and closes it to writing as the first mount of
    /// a volume does: once the volume is gone from there, nothing fills the root disk, and an
    /// apply of a drydock that knows no moves mounts nothing there. It is under the mount, so it is
    /// reached over a second mount of the root filesystem.
    fn close_the_folder_below(&self) -> Result<()> {
        let at = root_at(self.paths);
        self.free_the_root()?;
        self.folder(&at)?;
        let bind = Cmd::new(Program::Mount)
            .arg("--bind")
            .arg(self.paths.root())
            .arg(&at);
        run_ok(self.runner, bind, "mount --bind")?;
        self.keep_apart(&at)?;
        let below = at.join(DATA_DIR.trim_start_matches('/'));
        let chattr = |change: &str| {
            let cmd = Cmd::new(Program::Chattr).arg(change).arg(&below);
            run_ok(self.runner, cmd, "chattr").map(drop)
        };
        let marked = chattr("-i").and_then(|()| {
            // In place, for only its name counts: a temporary file that a cut leaves here would
            // keep every apply from mounting a volume.
            fs::write(below.join(NO_VOLUME_MARK), "").map_err(|e| {
                Error::failure(format!("storage: cannot mark the folder under /data: {e}"))
            })
        });
        let closed = chattr("+i");
        self.free_the_root()?;
        marked.and(closed)
    }

    /// The second mount of the root filesystem shares no mounts with the first: else a volume
    /// that is mounted at `/data` is mounted in it too, and what is unmounted in it is unmounted
    /// at `/data`.
    fn keep_apart(&self, at: &Path) -> Result<()> {
        let private = Cmd::new(Program::Mount).arg("--make-rprivate").arg(at);
        run_ok(self.runner, private, "mount --make-rprivate").map(drop)
    }

    /// The second mount of the root filesystem is gone, also one that a cut left, before it was
    /// kept apart or after.
    fn free_the_root(&self) -> Result<()> {
        let at = root_at(self.paths);
        while holds_a_mount(self.runner, &at)? {
            self.keep_apart(&at)?;
            disks::unmount_all(self.runner, &at)?;
        }
        Ok(())
    }

    /// The apps are stopped and the old volume is at `old_at`, read-only, and used by nobody.
    fn stop_the_apps(&mut self, old: &Path) -> Result<()> {
        let at = old_at(self.paths);
        // Gone on with after a cut: what ran is noted already, and is not running now.
        if !self.step.stage.apps_down() {
            self.close_the_folder_below()?;
            self.step.managers = apps::managers(self.paths)?
                .into_iter()
                .filter_map(|manager| match manager.is_wanted(self.paths, self.runner) {
                    Ok(true) => Some(Ok(manager.app)),
                    Ok(false) => None,
                    Err(e) => Some(Err(e)),
                })
                .collect::<Result<_>>()?;
            self.step.ran = apps::containers(self.paths, self.runner, &self.step.managers);
            self.at(MoveStage::Stopping)?;
        }
        apps::stop(self.paths, self.runner)?;
        let number = disks::number_of(old)?;
        self.free(&at)?;
        let mut users = Vec::new();
        // Stopped once also when nothing is mounted: after a boot the unit can still wait for its
        // disk, and would mount it later.
        let mut stop = true;
        let let_go = self.waits.until(self.waits.short, || {
            if stop || mounted_source(self.paths, self.runner)?.is_some() {
                // Its status is no answer: what is mounted then is.
                self.runner
                    .run(Cmd::new(Program::Systemctl).args(["stop", DATA_UNIT]))?;
                stop = false;
            }
            let mounted = mounted_source(self.paths, self.runner)?.is_some();
            users = disks::users(self.paths, number, mounted);
            Ok(!mounted && users.is_empty())
        })?;
        if !let_go {
            return Err(in_use(&users));
        }
        // The kernel can take a moment more to let go of a filesystem that was unmounted, and until
        // then refuses to mount it read-only.
        let mut mounted = Ok(());
        self.waits.until(self.waits.short, || {
            mounted = self.mount(old, &at, "ro");
            Ok(mounted.is_ok())
        })?;
        mounted
    }

    fn copy_the_rest(&mut self, new: &Path) -> Result<()> {
        let (from, to) = (old_at(self.paths), new_at(self.paths));
        let mut differs = Vec::new();
        for n in 0..LAST_COPIES {
            self.at(MoveStage::LastCopy)?;
            self.mount(new, &to, "rw")?;
            disks::copy(self.runner, &from, &to, false, n > 0)?;
            self.free(&to)?;
            run_ok(self.runner, Cmd::new(Program::Sync), "sync")?;
            self.mount(new, &to, "ro")?;
            self.step.compared_from = disks::sectors_read(self.paths, new);
            self.at(MoveStage::Comparing)?;
            differs = disks::differences(self.runner, &from, &to)?;
            if differs.is_empty() {
                self.free(&to)?;
                return self.free(&from);
            }
        }
        Err(Error::failure(format!(
            "storage: the copy still differs from /data after {LAST_COPIES} tries, in {} places, the first being {}",
            differs.len(),
            differs[0]
        )))
    }

    /// From when this returns, the new volume is the one that holds everything.
    fn switch(&mut self) -> Result<()> {
        // Free since `stop_the_apps`, and still: a mount of it elsewhere would keep it from leaving.
        let number = disks::number_of(&self.paths.disk(&self.step.from.serial))?;
        let users = disks::users(self.paths, number, false);
        if !users.is_empty() {
            return Err(in_use(&users));
        }
        self.at(MoveStage::Switching)?;
        run_ok(self.runner, Cmd::new(Program::Sync), "sync")?;
        let uuid = self.step.uuid.clone().unwrap_or_default();
        self.name_at_data(&uuid)
    }

    fn new_at_data(&self) -> Result<()> {
        self.free(&new_at(self.paths))?;
        self.free(&old_at(self.paths))?;
        systemctl(self.runner, &["daemon-reload"])?;
        let out = self
            .runner
            .run(Cmd::new(Program::Systemctl).args(["enable", "--now", DATA_UNIT]))?;
        if is_at_data(self.paths, self.runner, &self.step.to)? {
            return Ok(());
        }
        let stderr = String::from_utf8_lossy(&out.stderr);
        Err(Error::failure(format!(
            "storage: volume {} was not mounted at /data: {}",
            self.step.to.volume,
            stderr.lines().next().unwrap_or("").trim()
        )))
    }

    /// The unit names the old volume again, which is still what the new one is. Only while the
    /// apps have been kept stopped since the switch: a restart of the server lets them start, and
    /// then the new volume may hold what the old one lacks.
    fn switch_back(&self) -> Result<bool> {
        if self.step.stage != MoveStage::Switching
            || !self.paths.apps_stopped().exists()
            || mounted_source(self.paths, self.runner)?.is_some()
        {
            return Ok(false);
        }
        let old = self.paths.disk(&self.step.from.serial);
        match storage::probe(self.runner, &old, false)? {
            Disk::Ext4 { uuid, .. } => self.name_at_data(&uuid).map(|()| true),
            Disk::Formattable => Ok(false),
        }
    }

    fn after_the_switch(&mut self) -> Result<()> {
        self.hold_the_lock()?;
        if let Err(error) =
            wait_for_disk(self.paths, self.waits, &self.step.to).and_then(|_| self.new_at_data())
        {
            self.switch_back()?;
            return Err(error);
        }
        // From here there is no way back: the apps write to the new volume.
        self.at(MoveStage::Starting)?;
        let new = self.paths.disk(&self.step.to.serial);
        storage::clear_label(self.runner, &new)?;
        apps::let_start(self.paths, self.runner, &self.step.managers)?;
        self.look_what_runs()?;
        self.step.why = None;
        self.at(MoveStage::Moved)
    }

    /// Names the containers that ran before and do not run again, with those that an earlier try
    /// left down.
    fn look_what_runs(&mut self) -> Result<()> {
        let mut missing = self.step.ran.clone();
        if !missing.is_empty() {
            self.waits.until(self.waits.long, || {
                let running = apps::containers(self.paths, self.runner, &self.step.managers);
                missing.retain(|container| !running.contains(container));
                Ok(missing.is_empty())
            })?;
        }
        if !self.step.not_back.is_empty() {
            let running = apps::containers(self.paths, self.runner, &self.step.managers);
            for container in std::mem::take(&mut self.step.not_back) {
                if !running.contains(&container) && !missing.contains(&container) {
                    missing.push(container);
                }
            }
        }
        self.step.not_back = missing;
        Ok(())
    }

    /// The old volume is at `/data` as before, the apps run on it, and the move has ended.
    fn give_up(&mut self, error: Error) -> Result<()> {
        self.hold_the_lock()?;
        let mut why = vec![error.message];
        let down = self.step.stage.apps_down();
        if let Err(e) = self.free(&new_at(self.paths)) {
            why.push(e.message);
        }
        if let Err(e) = self.old_at_data() {
            why.push(e.message);
        }
        if down {
            if let Err(e) = apps::let_start(self.paths, self.runner, &self.step.managers) {
                why.push(e.message);
            }
            self.look_what_runs()?;
        }
        self.step.why = Some(why.join("; "));
        self.at(MoveStage::Failed)
    }
}

fn in_use(users: &[String]) -> Error {
    const NAMED: usize = 3;
    let more = match users.len().saturating_sub(NAMED) {
        0 => String::new(),
        n => format!(" and {n} more"),
    };
    let named = match users {
        [] => "the server says that it is busy, and no process that uses it was found".to_owned(),
        users => users[..users.len().min(NAMED)].join(", ") + &more,
    };
    Error::failure(format!(
        "storage: /data is still in use with the apps stopped: {named}"
    ))
}

/// The volumes of `move start`, as its four words name them.
pub(crate) fn volumes(words: &[&str]) -> Result<(RequestStorage, RequestStorage)> {
    let volume = |name: &str, serial: &str| -> Result<RequestStorage> {
        Ok(RequestStorage {
            volume: name.to_owned().try_into().map_err(Error::usage)?,
            serial: serial.to_owned().try_into().map_err(Error::usage)?,
        })
    };
    Ok((volume(words[0], words[1])?, volume(words[2], words[3])?))
}
