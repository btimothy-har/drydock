//! The `storage` phase: the volume's disk found by its serial, formatted only when it shows no
//! data at all, mounted at `/data` by a unit of our own, and grown; and `storage-release`. Over
//! a scratch root whose disk is a plain file, with stand-in programs that answer what the test
//! says the disk shows and write down how they were called.

mod common;

use std::fs;
use std::io::Cursor;
use std::os::unix::fs::{FileExt, PermissionsExt, symlink};
use std::path::PathBuf;

use common::world::{World, outcome};
use drydock_core::error::{Error, Result};
use drydock_core::paths::NO_VOLUME_MARK;
use drydock_server::journal::Journal;
use drydock_server::{PHASES, run_with_exe};
use serde_json::json;

// Each answers from files beside the scripts, which the test writes: what the disk shows to
// blkid and wipefs (`<program>.out`, `.err`, `.status`), what holds `/` (`lsblk.out`), and what
// is mounted on `/data` (`mounted`, its source). `mkfs.ext4` makes the disk show one ext4, the
// start of `data.mount` mounts it, its stop unmounts it unless `busy` exists.
const LSBLK: &str = "[ -e \"$d/lsblk.out\" ] && cat \"$d/lsblk.out\"\nexit 0\n";
const FINDMNT: &str = r#"[ -e "$d/findmnt.err" ] && { cat "$d/findmnt.err" >&2; exit 1; }
[ -e "$d/mounted" ] || exit 1
cat "$d/mounted"
"#;
const BLKID: &str = r#"[ -e "$d/blkid.err" ] && cat "$d/blkid.err" >&2
[ -e "$d/blkid.out" ] && cat "$d/blkid.out"
exit "$(cat "$d/blkid.status" 2>/dev/null || echo 2)"
"#;
const WIPEFS: &str = r#"[ -e "$d/wipefs.err" ] && cat "$d/wipefs.err" >&2
[ -e "$d/wipefs.out" ] && cat "$d/wipefs.out"
exit "$(cat "$d/wipefs.status" 2>/dev/null || echo 0)"
"#;
const MKFS: &str = r#"cat "$root/var/lib/drydock/journal" >"$d/journal-at-mkfs"
[ -e "$d/mkfs.err" ] && { cat "$d/mkfs.err" >&2; exit 1; }
printf 'DEVNAME=%s\nUUID=u-new\nTYPE=ext4\n' "$3" >"$d/blkid.out"
echo 0 >"$d/blkid.status"; echo ext4 >"$d/wipefs.out"
"#;
const SYSTEMCTL: &str = r#"case "$1 $2 $3" in
  "enable --now data.mount")
    [ -e "$d/enable.err" ] && { cat "$d/enable.err" >&2; exit 1; }
    echo "$root/dev/vdb" >"$d/mounted" ;;
  "stop data.mount ") [ -e "$d/busy" ] && { echo "target is busy" >&2; exit 1; }; rm -f "$d/mounted" ;;
esac
exit 0
"#;
const RESIZE2FS: &str = r#"if [ -e "$d/resize.out" ]; then cat "$d/resize.out"
else echo "The filesystem is already 1024 (4k) blocks long.  Nothing to do!" >&2; fi
"#;

const FORMAT: &str = r#"{"step":"storage-format","did":"created"}"#;
const MOUNT_CREATED: &str = r#"{"step":"storage-mount","did":"created"}"#;
const AMBIVALENT: &str = "ambivalent result (probably more signatures detected, use wipefs)\n";
const MOUNT_UNCHANGED: &str = r#"{"step":"storage-mount","did":"unchanged"}"#;
const GROW_UNCHANGED: &str = r#"{"step":"storage-grow","did":"unchanged"}"#;
const GROW_CHANGED: &str = r#"{"step":"storage-grow","did":"changed"}"#;
const MIB: u64 = 1 << 20;

/// How a row of a table makes its host differ from the default one.
type SetUp = fn(&Host);

fn unit(uuid: &str) -> String {
    format!(
        "[Unit]\nDescription=drydock volume\n\n[Mount]\nWhat=/dev/disk/by-uuid/{uuid}\nWhere=/data\nType=ext4\nOptions=noatime,nofail,nosuid,nodev\n\n[Install]\nWantedBy=local-fs.target\n"
    )
}

fn refused(what: &str) -> String {
    format!(
        "storage: the disk has {what}: drydock formats only a disk that shows no data at all and mounts only ext4"
    )
}

/// What a format cut short leaves; another server cannot tell it from data.
fn half_made(end: &str) -> String {
    refused(&format!("data in its {end} MiB and no signature"))
        + "; if nothing was ever written to this volume, storage destroy then storage new"
}

/// A server whose request names the volume `pgdata` on the disk `S1`: a link, as udev makes it,
/// to a 4 MiB disk of zeros that shows no signature, with nothing mounted on `/data`.
struct Host {
    world: World,
}

impl Host {
    fn new() -> Host {
        let world = World::new();
        for (name, body) in [
            ("lsblk", LSBLK),
            ("findmnt", FINDMNT),
            ("blkid", BLKID),
            ("wipefs", WIPEFS),
            ("mkfs.ext4", MKFS),
            ("chattr", ""),
            ("systemctl", SYSTEMCTL),
            ("resize2fs", RESIZE2FS),
            ("sync", ""),
        ] {
            world.standin(name, body);
        }
        let host = Host { world };
        host.fresh();
        host
    }

    /// The default host again, reusing the stand-in programs.
    fn fresh(&self) {
        self.world.reset();
        for name in [
            "lsblk.out",
            "findmnt.err",
            "wipefs.err",
            "busy",
            "resize.out",
            "mounted",
            "blkid.out",
            "blkid.err",
            "blkid.status",
            "wipefs.out",
            "wipefs.status",
            "journal-at-mkfs",
            "mkfs.err",
            "enable.err",
        ] {
            let _ = fs::remove_file(self.world.standins.dir.join(name));
        }
        let mut request = self.world.request();
        request["storage"] = json!({"volume": "pgdata", "serial": "S1"});
        self.world.set_request(&request);
        let device = self.device();
        fs::create_dir_all(device.parent().unwrap()).unwrap();
        fs::File::create(&device).unwrap().set_len(4 * MIB).unwrap();
        fs::create_dir_all(self.disk().parent().unwrap()).unwrap();
        symlink(&device, self.disk()).unwrap();
        self.world.clear_calls();
    }

    /// A format of the disk `serial` that this server started and did not see end.
    fn format_open(&self, serial: &str) {
        Journal::new(self.world.paths.journal())
            .start(&format!("storage-format {serial}"))
            .unwrap();
    }

    fn device(&self) -> PathBuf {
        self.world.root.join("dev/vdb")
    }

    fn disk(&self) -> PathBuf {
        self.world.root.join("dev/disk/by-id/virtio-S1")
    }

    fn unit_file(&self) -> PathBuf {
        self.world.root.join("etc/systemd/system/data.mount")
    }

    fn says(&self, file: &str, text: &str) {
        fs::write(self.world.standins.dir.join(file), text).unwrap();
    }

    /// What blkid and wipefs show: their exit statuses and standard outputs.
    fn shows(&self, blkid: i32, blkid_out: &str, wipefs: i32, wipefs_out: &str) {
        self.says("blkid.status", &blkid.to_string());
        self.says("blkid.out", blkid_out);
        self.says("wipefs.status", &wipefs.to_string());
        self.says("wipefs.out", wipefs_out);
    }

    /// One clean ext4 with the uuid `u-1`, as a formatted volume shows.
    fn shows_ext4(&self) {
        self.shows(0, "UUID=u-1\nTYPE=ext4\n", 0, "ext4\n");
    }

    /// The disk mounted on `/data` by our unit, as an apply leaves it, with a file on it.
    fn mounted(&self) {
        self.shows_ext4();
        self.says("mounted", &format!("{}\n", self.device().display()));
        fs::create_dir_all(self.unit_file().parent().unwrap()).unwrap();
        fs::write(self.unit_file(), unit("u-1")).unwrap();
        let data = self.world.root.join("data");
        fs::create_dir_all(&data).unwrap();
        fs::write(data.join("x"), "").unwrap();
    }

    fn write_byte(&self, offset: u64) {
        let file = fs::OpenOptions::new()
            .write(true)
            .open(self.device())
            .unwrap();
        file.write_at(&[1], offset).unwrap();
    }

    /// The one line of the document a run of the phase prints.
    fn run(&self, applying: bool) -> String {
        self.world.document(&["storage"], applying)
    }

    fn calls(&self) -> Vec<String> {
        self.world.calls()
    }

    /// The calls to `program`, each as the log writes it.
    fn calls_to(&self, program: &str) -> Vec<String> {
        let prefix = format!("{program} ");
        self.calls()
            .into_iter()
            .filter(|c| c.starts_with(&prefix))
            .collect()
    }

    /// The calls to every program but those that only read (and `id`), in order.
    fn changes(&self) -> Vec<String> {
        let reads = ["lsblk ", "findmnt ", "blkid ", "wipefs ", "id "];
        self.calls()
            .into_iter()
            .filter(|c| !reads.iter().any(|r| c.starts_with(r)))
            .collect()
    }
}

#[test]
fn an_empty_disk_is_formatted_without_discard_then_made_immutable_mounted_by_its_unit_and_grown() {
    let host = Host::new();
    let (disk, data) = (host.disk(), host.world.root.join("data"));

    let document = host.run(true);

    let steps = [FORMAT, MOUNT_CREATED, GROW_UNCHANGED].map(str::to_owned);
    assert_eq!(document, outcome(&steps, &[], None));
    assert_eq!(
        host.changes(),
        [
            format!("mkfs.ext4 [-E] [nodiscard] [{}]", disk.display()),
            format!("chattr [+i] [{}]", data.display()),
            "systemctl [daemon-reload]".to_owned(),
            "systemctl [enable] [--now] [data.mount]".to_owned(),
            format!("resize2fs [{}]", disk.display()),
        ]
    );
    assert_eq!(fs::read_to_string(host.unit_file()).unwrap(), unit("u-new"));
    assert!(data.is_dir());
    let at_mkfs = Journal::new(host.world.standins.dir.join("journal-at-mkfs"));
    let open: Vec<String> = at_mkfs.open_steps().unwrap().into_iter().collect();
    assert_eq!(open, ["storage-format S1"]);
}

#[test]
fn a_rerun_after_the_volume_is_mounted_changes_nothing_and_never_formats_again() {
    let host = Host::new();
    host.run(true);
    host.world.clear_calls();

    let document = host.run(true);

    let steps = [MOUNT_UNCHANGED, GROW_UNCHANGED].map(str::to_owned);
    assert_eq!(document, outcome(&steps, &[], None));
    assert_eq!(host.calls_to("mkfs.ext4"), Vec::<String>::new());
    assert_eq!(host.calls_to("chattr"), Vec::<String>::new());
    assert_eq!(host.calls_to("systemctl"), Vec::<String>::new());
}

#[test]
#[rustfmt::skip]
fn a_disk_that_shows_anything_but_zeros_or_one_ext4_is_refused_by_plan_and_apply_before_any_change()
{
    let host = Host::new();
    let rows: Vec<(&str, SetUp, String)> = vec![
        ("a partition table", |h| h.shows(0, "PTTYPE=gpt\n", 0, "gpt\ngpt\nPMBR\n"), refused("the signatures gpt, PMBR")),
        ("xfs", |h| h.shows(0, "TYPE=xfs\n", 0, "xfs\n"), refused("the signature xfs")),
        ("LUKS", |h| h.shows(0, "TYPE=crypto_LUKS\n", 0, "crypto_LUKS\n"), refused("the signature crypto_LUKS")),
        ("LVM", |h| h.shows(0, "TYPE=LVM2_member\n", 0, "LVM2_member\n"), refused("the signature LVM2_member")),
        ("RAID", |h| h.shows(0, "TYPE=linux_raid_member\n", 0, "linux_raid_member\n"), refused("the signature linux_raid_member")),
        ("swap", |h| h.shows(0, "TYPE=swap\n", 0, "swap\n"), refused("the signature swap")),
        ("two signatures", |h| { h.shows(8, "", 0, "ext4\nxfs\n"); h.says("blkid.err", AMBIVALENT) }, refused("the signatures ext4, xfs")),
        ("data in the first MiB", |h| h.write_byte(4096), half_made("first")),
        ("data in the last MiB", |h| h.write_byte(4 * MIB - 4096), half_made("last")),
        ("data, and a format of this disk that ended", |h| {
            let journal = Journal::new(h.world.paths.journal());
            journal.start("storage-format S1").unwrap();
            journal.done("storage-format S1").unwrap();
            h.write_byte(4096);
        }, half_made("first")),
        ("blkid finds nothing, wipefs one ext4", |h| h.shows(2, "", 0, "ext4\n"), refused("the signature ext4")),
        ("wipefs lists a signature with no type", |h| h.shows(2, "", 0, "\n"), refused("the signature (no type)")),
        ("blkid cannot read it", |h| h.shows(4, "", 0, "ext4\n"), refused("an unreadable disk (blkid exit 4)")),
        ("one ext4 to wipefs, more than one signature to blkid", |h| { h.shows(8, "", 0, "ext4\n"); h.says("blkid.err", AMBIVALENT) }, refused("the signature ext4")),
        ("wipefs cannot read it", |h| h.shows(2, "", 1, ""), refused("an unreadable disk (wipefs exit 1)")),
        ("wipefs warns", |h| h.says("wipefs.err", "warn\n"), refused("an unreadable disk (wipefs exit 0: warn)")),
        ("blkid warns", |h| h.says("blkid.err", "warn\n"), refused("an unreadable disk (blkid exit 2: warn)")),
        ("the disk cannot be opened", |h| {
            fs::set_permissions(h.device(), fs::Permissions::from_mode(0o000)).unwrap();
        }, refused("an unreadable disk (Permission denied (os error 13))")),
        ("a disk smaller than 2 MiB", |h| {
            fs::File::create(h.device()).unwrap().set_len(MIB).unwrap();
        }, refused("an unreadable disk (smaller than 2 MiB)")),
        ("the system disk", |h| h.says("lsblk.out", "\n/\n"), "storage: the disk S1 holds the root filesystem".to_owned()),
        ("the system disk, its second mount point", |h| h.says("lsblk.out", "/boot\\x0a/\n"), "storage: the disk S1 holds the root filesystem".to_owned()),
        ("findmnt fails", |h| h.says("findmnt.err", "bad\n"), "storage: findmnt failed: bad".to_owned()),
        ("no disk", |h| fs::remove_file(h.disk()).unwrap(), "storage: no disk /dev/disk/by-id/virtio-S1: the volume is not attached to this server or not visible yet".to_owned()),
        ("/data from a disk that is not there", |h| h.says("mounted", "/dev/other\n"), "storage: /data is mounted from another disk".to_owned()),
        ("/data from another disk", |h| {
            let other = h.world.root.join("dev/vdc");
            fs::write(&other, "").unwrap();
            h.says("mounted", &format!("{}\n", other.display()));
        }, "storage: /data is mounted from another disk".to_owned()),
        ("/data mounted from the disk, which shows no signature", |h| {
            h.says("mounted", &format!("{}\n", h.device().display()));
        }, refused("no signature while it is mounted on /data")),
        ("/data a link to an empty folder", |h| {
            let empty = h.world.root.join("empty");
            fs::create_dir_all(&empty).unwrap();
            symlink(&empty, h.world.root.join("data")).unwrap();
        }, "storage: /data on the root disk is not empty".to_owned()),
        ("/data not empty", |h| {
            let data = h.world.root.join("data");
            fs::create_dir_all(&data).unwrap();
            fs::write(data.join("x"), "").unwrap();
        }, "storage: /data on the root disk is not empty".to_owned()),
    ];
    let refused_before_the_disk_is_read = [
        "the system disk",
        "the system disk, its second mount point",
        "findmnt fails",
        "no disk",
        "/data from a disk that is not there",
        "/data from another disk",
    ];
    for (case, set_up, message) in rows {
        host.fresh();
        set_up(&host);
        let before = host.world.snapshot();

        let plan = host.run(false);
        let apply = host.run(true);

        let refusal = outcome(&[], &[], Some(("storage", &message)));
        assert_eq!((plan, apply), (refusal.clone(), refusal), "{case}");
        assert_eq!(host.changes(), Vec::<String>::new(), "{case}");
        assert_eq!(host.world.snapshot(), before, "{case}");
        let read = !host.calls_to("blkid").is_empty() || !host.calls_to("wipefs").is_empty();
        assert_eq!(
            read,
            !refused_before_the_disk_is_read.contains(&case),
            "{case}"
        );
    }
}

#[test]
fn an_apply_ends_a_format_left_open_unless_it_formats_that_disk_again() {
    let host = Host::new();
    let journal = Journal::new(host.world.paths.journal());
    let fails = |message: &str| outcome(&[], &[], Some(("storage", message)));
    let mounted = |did: &str| [did, GROW_UNCHANGED].map(str::to_owned);
    let rows: Vec<(&str, SetUp, String, bool)> = vec![
        (
            "the disk shows xfs",
            |h| {
                h.format_open("S1");
                h.shows(0, "TYPE=xfs\n", 0, "xfs\n");
            },
            fails(&refused("the signature xfs")),
            false,
        ),
        (
            "blkid finds nothing, wipefs one ext4",
            |h| {
                h.format_open("S1");
                h.shows(2, "", 0, "ext4\n");
            },
            fails(&refused("the signature ext4")),
            false,
        ),
        (
            "the disk shows one ext4",
            |h| {
                h.format_open("S1");
                h.shows_ext4();
            },
            outcome(&mounted(MOUNT_CREATED), &[], None),
            false,
        ),
        (
            "/data is mounted from the disk",
            |h| {
                h.format_open("S1");
                h.mounted();
            },
            outcome(&mounted(MOUNT_UNCHANGED), &[], None),
            false,
        ),
        (
            "/data is mounted from the disk, which shows no signature and data",
            |h| {
                h.format_open("S1");
                h.says("mounted", &format!("{}\n", h.device().display()));
                h.write_byte(4096);
            },
            fails(&half_made("first")),
            false,
        ),
        (
            "the disk is not there",
            |h| {
                h.format_open("S1");
                fs::remove_file(h.disk()).unwrap();
            },
            fails(
                "storage: no disk /dev/disk/by-id/virtio-S1: the volume is not attached to this server or not visible yet",
            ),
            false,
        ),
        (
            "the system disk",
            |h| {
                h.format_open("S1");
                h.says("lsblk.out", "\n/\n");
            },
            fails("storage: the disk S1 holds the root filesystem"),
            false,
        ),
        (
            "blkid cannot read it",
            |h| {
                h.format_open("S1");
                h.shows(4, "", 0, "");
            },
            fails(&refused("an unreadable disk (blkid exit 4)")),
            false,
        ),
        (
            "wipefs warns",
            |h| {
                h.format_open("S1");
                h.says("wipefs.err", "warn\n");
                h.write_byte(4096);
            },
            fails(&refused("an unreadable disk (wipefs exit 0: warn)")),
            false,
        ),
        (
            "the disk cannot be opened",
            |h| {
                h.format_open("S1");
                fs::set_permissions(h.device(), fs::Permissions::from_mode(0o000)).unwrap();
            },
            fails(&refused(
                "an unreadable disk (Permission denied (os error 13))",
            )),
            false,
        ),
        (
            "a disk smaller than 2 MiB",
            |h| {
                h.format_open("S1");
                fs::File::create(h.device()).unwrap().set_len(MIB).unwrap();
                h.write_byte(4096);
            },
            fails(&refused("an unreadable disk (smaller than 2 MiB)")),
            false,
        ),
        (
            "mkfs.ext4 fails",
            |h| {
                h.format_open("S1");
                h.says(
                    "mkfs.err",
                    "mke2fs 1.47.0 (5-Feb-2023)\n/dev/vdb is in use\n",
                );
            },
            fails("storage: mkfs.ext4 failed: /dev/vdb is in use"),
            true,
        ),
        (
            "the format left open is another disk's",
            |h| {
                h.format_open("S2");
                h.write_byte(4096);
            },
            fails(&half_made("first")),
            false,
        ),
        (
            "no volume is requested",
            |h| {
                h.format_open("S1");
                let mut request = h.world.request();
                request["storage"] = serde_json::Value::Null;
                h.world.set_request(&request);
            },
            outcome(&[], &[], None),
            false,
        ),
    ];
    for (case, set_up, expected, formats) in rows {
        host.fresh();
        set_up(&host);

        let document = host.run(true);

        assert_eq!(document, expected, "{case}");
        assert_eq!(
            host.calls_to("mkfs.ext4").len(),
            usize::from(formats),
            "{case}"
        );
        assert!(journal.open_steps().unwrap().is_empty(), "{case}");
    }
}

#[test]
fn a_refused_disk_stops_the_run_before_any_other_phase() {
    let host = Host::new();
    host.shows(0, "TYPE=xfs\n", 0, "xfs\n");
    let before = host.world.snapshot();
    let rows: Vec<&str> = PHASES.iter().map(|phase| phase.name).collect();

    let document = host.world.document(&rows, true);

    let refusal = "storage: the disk has the signature xfs: drydock formats only a disk that shows no data at all and mounts only ext4";
    assert_eq!(document, outcome(&[], &[], Some(("storage", refusal))));
    assert_eq!(host.world.snapshot(), before);
}

#[test]
fn a_volume_formatted_before_is_mounted_and_grown_but_never_formatted() {
    let host = Host::new();
    let rows: Vec<(&str, SetUp, [&str; 2])> = vec![
        (
            "one ext4, not mounted",
            Host::shows_ext4,
            [MOUNT_CREATED, GROW_UNCHANGED],
        ),
        (
            "mounted from the disk the link names",
            Host::mounted,
            [MOUNT_UNCHANGED, GROW_UNCHANGED],
        ),
        (
            "mounted, and the disk grown",
            |h| {
                h.mounted();
                h.says(
                    "resize.out",
                    "Resizing the filesystem on /dev/vdb to 2048 (4k) blocks.\n",
                );
            },
            [MOUNT_UNCHANGED, GROW_CHANGED],
        ),
        (
            "mounted, the unit lost",
            |h| {
                h.mounted();
                fs::remove_file(h.unit_file()).unwrap();
            },
            [MOUNT_CREATED, GROW_UNCHANGED],
        ),
        (
            "mounted, the unit written with other options",
            |h| {
                h.mounted();
                let old = unit("u-1").replace(",nosuid,nodev", "");
                fs::write(h.unit_file(), old).unwrap();
            },
            [MOUNT_CREATED, GROW_UNCHANGED],
        ),
    ];
    // `/data` is made immutable only while nothing is mounted on it.
    let made_immutable = ["one ext4, not mounted"];
    for (case, set_up, steps) in rows {
        host.fresh();
        set_up(&host);

        let plan = host.run(false);
        let document = host.run(true);

        assert_eq!(plan, outcome(&[steps[0].to_owned()], &[], None), "{case}");

        assert_eq!(
            document,
            outcome(&steps.map(str::to_owned), &[], None),
            "{case}"
        );
        assert_eq!(host.calls_to("mkfs.ext4"), Vec::<String>::new(), "{case}");
        assert_eq!(
            !host.calls_to("chattr").is_empty(),
            made_immutable.contains(&case),
            "{case}"
        );
        assert_eq!(
            fs::read_to_string(host.unit_file()).unwrap(),
            unit("u-1"),
            "{case}"
        );
    }
}

#[test]
fn a_format_cut_short_on_this_server_is_made_again_over_the_data_it_left() {
    let host = Host::new();
    let journal = Journal::new(host.world.paths.journal());
    journal.start("storage-format S1").unwrap();
    host.write_byte(4096);

    let document = host.run(true);

    let steps = [FORMAT, MOUNT_CREATED, GROW_UNCHANGED].map(str::to_owned);
    assert_eq!(document, outcome(&steps, &[], None));
    let mkfs = format!("mkfs.ext4 [-E] [nodiscard] [{}]", host.disk().display());
    assert_eq!(host.calls_to("mkfs.ext4"), [mkfs]);
    assert_eq!(fs::read_to_string(host.unit_file()).unwrap(), unit("u-new"));
    assert!(journal.open_steps().unwrap().is_empty());
}

#[test]
fn an_apply_cut_after_the_format_mounts_the_new_filesystem_on_the_next_run_without_a_second_format()
{
    let host = Host::new();
    host.says("enable.err", "dependency failed\n");
    let cut = host.run(true);
    fs::remove_file(host.world.standins.dir.join("enable.err")).unwrap();
    host.world.clear_calls();

    let document = host.run(true);

    let failed = (
        "storage",
        "storage: /data was not mounted: dependency failed",
    );
    assert_eq!(cut, outcome(&[FORMAT.to_owned()], &[], Some(failed)));
    let steps = [MOUNT_CREATED, GROW_UNCHANGED].map(str::to_owned);
    assert_eq!(document, outcome(&steps, &[], None));
    assert_eq!(host.calls_to("mkfs.ext4"), Vec::<String>::new());
}

#[test]
fn a_plan_names_the_format_and_the_mount_and_changes_nothing() {
    let host = Host::new();
    let before = host.world.snapshot();

    let document = host.run(false);

    let steps = [FORMAT, MOUNT_CREATED].map(str::to_owned);
    assert_eq!(document, outcome(&steps, &[], None));
    let programs: Vec<String> = host
        .calls()
        .iter()
        .map(|c| c.split(' ').next().unwrap().to_owned())
        .collect();
    assert_eq!(programs, ["lsblk", "findmnt", "blkid", "wipefs"]);
    assert_eq!(host.world.snapshot(), before);
}

#[test]
fn with_no_volume_requested_nothing_runs_and_a_unit_left_behind_is_named() {
    let host = Host::new();
    let mut request = host.world.request();
    request["storage"] = json!(null);
    host.world.set_request(&request);
    let note = "storage: /data is mounted but no volume is recorded for this server";

    let bare = host.run(true);
    fs::create_dir_all(host.unit_file().parent().unwrap()).unwrap();
    fs::write(host.unit_file(), unit("u-1")).unwrap();
    let with_unit = (host.run(false), host.run(true));

    assert_eq!(bare, outcome(&[], &[], None));
    let named = outcome(&[], &[note], None);
    assert_eq!(with_unit, (named.clone(), named));
    assert!(
        host.calls().iter().all(|c| c == "id [-u]"),
        "{:?}",
        host.calls()
    );
}

/// A host with `/data` mounted and the apps `b` (uid 20002) and `a` (uid 20001).
fn host_with_apps() -> Host {
    let host = Host::new();
    host.world.add_account("app-b", 20002);
    host.world.add_account("app-a", 20001);
    host.mounted();
    host.world.clear_calls();
    host
}

/// `drydock-server storage-release`: its result and what it printed.
fn release(host: &Host) -> (Result<i32>, String) {
    command(host, &["storage-release"])
}

fn command(host: &Host, words: &[&str]) -> (Result<i32>, String) {
    let words: Vec<String> = words.iter().map(|&word| word.to_owned()).collect();
    let mut out = Vec::new();
    let result = run_with_exe(
        &host.world.exe,
        &words,
        &host.world.paths,
        &host.world.runner(),
        &mut Cursor::new(&b""[..]),
        &mut out,
    );
    (result, String::from_utf8(out).unwrap())
}

#[test]
fn a_release_stops_the_apps_then_syncs_then_unmounts_and_a_second_release_finds_it_unmounted() {
    let host = host_with_apps();
    let before = host.world.snapshot();

    let first = release(&host);
    let changes = host.changes();
    host.world.clear_calls();
    let second = release(&host);

    assert_eq!(first, (Ok(0), "storage: unmounted\n".to_owned()));
    assert_eq!(
        changes,
        [
            "systemctl [stop] [user@20001.service]",
            "systemctl [stop] [user@20002.service]",
            "sync",
            "systemctl [stop] [data.mount]",
        ]
    );
    assert_eq!(second, (Ok(0), "storage: already unmounted\n".to_owned()));
    assert_eq!(host.changes(), Vec::<String>::new());
    assert_eq!(host.world.snapshot(), before);
}

#[test]
fn a_release_of_a_busy_mount_fails_saying_what_holds_it() {
    let host = host_with_apps();
    host.says("busy", "");

    let (result, out) = release(&host);

    let busy = Error::failure("storage: /data is in use: target is busy");
    assert_eq!((result, out), (Err(busy), String::new()));
}

/// A move of `/data` from `pgdata` on the disk `S1` to `bigger` on `S2`, at `stage`.
fn moving(host: &Host, stage: &str) {
    let file = host.world.paths.move_step();
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    let step = json!({
        "from": {"volume": "pgdata", "serial": "S1"},
        "to": {"volume": "bigger", "serial": "S2"},
        "stage": stage,
    });
    fs::write(file, step.to_string()).unwrap();
}

const FINISH: &str = "storage: the move of /data from volume pgdata to bigger has not ended: drydock storage move pgdata bigger finishes it";

#[test]
fn an_apply_in_a_move_works_on_the_volume_at_data_or_refuses_and_changes_nothing() {
    const OUT_OF_DATE: &str = "storage: the data of volume pgdata was moved to bigger, and what is on it is out of date: drydock storage move pgdata bigger finishes the move";
    let host = Host::new();
    for (stage, refusal) in [
        ("preparing", None),
        ("formatting", None),
        ("copying", None),
        ("stopping", Some(FINISH)),
        ("last-copy", Some(FINISH)),
        ("comparing", Some(FINISH)),
        ("switching", Some(FINISH)),
        ("starting", Some(FINISH)),
        ("moved", Some(OUT_OF_DATE)),
        ("failed", None),
    ] {
        host.fresh();
        host.mounted();
        moving(&host, stage);

        let document = host.run(true);

        let expected = match refusal {
            Some(message) => outcome(&[], &[], Some(("storage", message))),
            None => outcome(
                &[MOUNT_UNCHANGED, GROW_UNCHANGED].map(str::to_owned),
                &[],
                None,
            ),
        };
        assert_eq!(document, expected, "{stage}");
        if refusal.is_some() {
            assert_eq!(host.changes(), Vec::<String>::new(), "{stage}");
        }
    }
}

#[test]
fn an_unfinished_copy_is_never_mounted_at_data_by_an_apply() {
    let host = Host::new();
    host.shows(0, "LABEL=drydock-copy\nUUID=u-2\nTYPE=ext4\n", 0, "ext4\n");

    let document = host.run(true);

    let message = "storage: volume pgdata holds an unfinished copy of another volume: storage move finishes it, or storage destroy then storage new";
    assert_eq!(document, outcome(&[], &[], Some(("storage", message))));
    assert_eq!(host.changes(), Vec::<String>::new());
}

#[test]
fn a_release_is_refused_until_the_move_has_ended_and_stops_no_app() {
    let host = host_with_apps();
    moving(&host, "copying");

    let during = release(&host);
    let changes = host.changes();
    moving(&host, "moved");
    let after = release(&host);

    assert_eq!(during, (Err(Error::failure(FINISH)), String::new()));
    assert_eq!(changes, Vec::<String>::new());
    assert_eq!(after, (Ok(0), "storage: unmounted\n".to_owned()));
}

#[test]
fn a_move_is_refused_beside_another_one_or_from_a_volume_that_is_not_at_data() {
    let host = Host::new();
    host.world.standin("rsync", "");
    let rows: [(&str, SetUp, [&str; 4], &str); 3] = [
        (
            "another move has not ended",
            |h| moving(h, "copying"),
            ["pgdata", "S1", "third", "S3"],
            FINISH,
        ),
        (
            "the old volume is not at /data",
            |_| (),
            ["bigger", "S2", "third", "S3"],
            "storage: /data is not mounted from volume bigger",
        ),
        (
            "both are one volume",
            |_| (),
            ["pgdata", "S1", "pgdata", "S1"],
            "storage: the two volumes are the same",
        ),
    ];
    for (case, set_up, volumes, message) in rows {
        host.fresh();
        host.mounted();
        // Without the refusal the move would wait for this disk.
        let third = host.disk().with_file_name("virtio-S3");
        let _ = fs::remove_file(&third);
        symlink(host.device(), third).unwrap();
        set_up(&host);
        let before = host.world.snapshot();

        let refused = command(&host, &[&["move", "start"][..], &volumes].concat());

        let expected = (Err(Error::failure(message)), String::new());
        assert_eq!(refused, expected, "{case}");
        assert_eq!(host.changes(), Vec::<String>::new(), "{case}");
        assert_eq!(host.world.snapshot(), before, "{case}");
    }
}

#[test]
fn a_volume_is_mounted_on_the_folder_that_a_move_marked_and_on_no_folder_with_more_in_it() {
    let host = Host::new();
    host.shows_ext4();
    let data = host.world.root.join("data");
    fs::create_dir_all(&data).unwrap();
    fs::write(data.join(NO_VOLUME_MARK), "").unwrap();
    fs::write(data.join("x"), "").unwrap();

    let with_more = host.run(true);
    fs::remove_file(data.join("x")).unwrap();
    let marked = host.run(true);

    let refusal = "storage: /data on the root disk is not empty";
    assert_eq!(with_more, outcome(&[], &[], Some(("storage", refusal))));
    let steps = [MOUNT_CREATED, GROW_UNCHANGED].map(str::to_owned);
    assert_eq!(marked, outcome(&steps, &[], None));
}
