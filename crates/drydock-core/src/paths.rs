//! The paths and names the programs share, and the exit codes they promise.

use std::path::{Path, PathBuf};

use crate::types::{AppName, DiskSerial, Uid};

// Users and group.
pub const PLATFORM_USER: &str = "drydock";
pub const DRYDOCK_GROUP: &str = "drydock";
pub const ADMIN_USER: &str = "admin";
pub const APP_USER_PREFIX: &str = "app-";
pub const APP_UID_BASE: u32 = 20000;
pub const DRYDOCK_HOME: &str = "/home/drydock";

// Server paths.
pub const BUNDLE_DIR: &str = "/usr/local/lib/drydock";
pub const STATE_FILE: &str = "/var/lib/drydock/state.json";
pub const STAGE_DIR: &str = "/var/lib/drydock/stage";
pub const TOOL_LINK: &str = "/var/lib/drydock/server";
pub const GCROOT_LINK: &str = "/nix/var/nix/gcroots/drydock-server";
pub const NIX_BIN: &str = "/nix/var/nix/profiles/default/bin/nix";
pub const NIX_STORE: &str = "/nix/store";
pub const KEYS_DIR: &str = "/etc/ssh/drydock-keys";
pub const SSHD_DROPIN: &str = "/etc/ssh/sshd_config.d/10-drydock.conf";
pub const SSHD_TRIES_DROPIN: &str = "/etc/ssh/sshd_config.d/05-drydock-tries.conf";
pub const TMPFILES: &str = "/etc/tmpfiles.d/drydock.conf";
pub const SECRETS_DIR: &str = "/run/drydock/secrets";
pub const APP_PROFILE: &str = "/nix/var/nix/profiles/drydock-app";
/// systemd reads the files of `environment.d` in the order of their names, and the last one wins.
/// This one comes after Ubuntu's `99-environment.conf`, which stands for `/etc/environment` and
/// sets a whole PATH.
pub const ENVIRONMENT_D: &str = "/etc/environment.d/99-zz-drydock.conf";
/// The name of the file up to drydock 0.9.0, which `/etc/environment` came after.
pub const OLD_ENVIRONMENT_D: &str = "/etc/environment.d/10-drydock.conf";
pub const CONTAINERS_DIR: &str = "/etc/containers";
pub const APPARMOR_DIR: &str = "/etc/apparmor.d";
pub const HOST_ENV: &str = "/etc/drydock/host.env";
/// A file per app: the token of the service account that reads the app's 1Password Environment.
pub const APP_TOKENS_DIR: &str = "/home/drydock/.config/drydock/app-tokens";
pub const TUNNEL_TOKEN: &str = "/home/drydock/.config/drydock/tunnel-token";
pub const PASSWD: &str = "/etc/passwd";
pub const GROUP: &str = "/etc/group";
pub const SUBUID: &str = "/etc/subuid";
pub const SUBGID: &str = "/etc/subgid";
pub const TUNNEL_UNIT: &str = "/etc/systemd/user/drydock-tunnel.service";
/// Where the volume is mounted, by the unit of that name.
pub const DATA_DIR: &str = "/data";
/// A file in the folder that the volume is mounted on, seen only while no volume is. A move of the
/// data leaves it for good: a drydock that knows no moves mounts nothing on a folder that is not
/// empty, and so never puts the old volume there again.
pub const NO_VOLUME_MARK: &str = "no-volume-is-mounted-here";
pub const DATA_UNIT: &str = "/etc/systemd/system/data.mount";
/// What drydock sets for apt; its name sorts after every other file of that folder.
pub const APT_SETTINGS: &str = "/etc/apt/apt.conf.d/zz-drydock";
/// Where the update of Ubuntu's packages stands, and the packages it unpacks again after a cut.
pub const UBUNTU_STEP: &str = "/var/lib/drydock/system/ubuntu.json";
pub const HALF_UNPACKED: &str = "/var/lib/drydock/system/half-unpacked";
/// apt's own copy of what the repositories have.
pub const PACKAGE_LISTS: &str = "/var/lib/apt/lists";
pub const TEMP_DIR: &str = "/tmp";
/// The step that moves Tailscale to another version: where it stands, and the packages it may need
/// with nobody connected.
pub const TAILSCALE_STEP: &str = "/var/lib/drydock/system/tailscale.json";
pub const TAILSCALE_PACKAGES: &str = "/var/lib/drydock/system/packages";
pub const SYSTEM_UNIT: &str = "/etc/systemd/system/drydock-system.service";
/// The unit that looks at the tailnet after each of Ubuntu's daily upgrades.
pub const TAILNET_UNIT: &str = "/etc/systemd/system/drydock-tailnet.service";
/// The link that keeps the program `SYSTEM_UNIT` runs in the Nix store, and that it runs it by: a
/// step that is under way keeps its program whatever `TOOL_LINK` is moved to.
pub const SYSTEM_TOOL_LINK: &str = "/nix/var/nix/gcroots/drydock-system";
/// The move of `/data` to another volume: where it stands, the unit that does it, and the link that
/// keeps the unit's program, as `SYSTEM_TOOL_LINK` does.
pub const MOVE_STEP: &str = "/var/lib/drydock/move.json";
pub const MOVE_UNIT: &str = "/etc/systemd/system/drydock-move.service";
pub const MOVE_TOOL_LINK: &str = "/nix/var/nix/gcroots/drydock-move";
/// Where a move mounts its two volumes, for root alone. A restart of the server clears it.
pub const MOVE_DIR: &str = "/run/drydock-move";
/// There while a move keeps the apps stopped: no app's user manager starts while it exists.
pub const APPS_STOPPED: &str = "/run/drydock-move/apps-stopped";
/// Units and their drop-ins that a restart of the server clears.
pub const RUNTIME_UNITS: &str = "/run/systemd/system";
/// A file per account whose user manager starts with the server.
pub const LINGER_DIR: &str = "/var/lib/systemd/linger";
/// Ubuntu's mark that a restart is due, and the packages that asked for it.
pub const RESTART_REQUIRED: &str = "/run/reboot-required";
pub const RESTART_PACKAGES: &str = "/run/reboot-required.pkgs";
pub const BOOT_DIR: &str = "/boot";
/// The release of the running kernel.
pub const KERNEL_RELEASE: &str = "/proc/sys/kernel/osrelease";
/// A virtio disk by its serial: this, then the serial.
pub const DISK_BY_ID: &str = "/dev/disk/by-id/virtio-";

/// The journal: one line per start and finish of a step that a rerun must be able to complete.
pub const JOURNAL: &str = "/var/lib/drydock/journal";
/// What the secrets program remembers of its requests to 1Password.
pub const SECRETS_GUARD_DIR: &str = "/home/drydock/.local/state/drydock";
pub const APPLIED_COMMIT: &str = "/home/drydock/.config/drydock/applied-commit";

// The text is a macro so `concat!` can build the remote command from it as a literal. A script
// runs under the server's lock and looks at the stage again first: the Mac's probe ran before the
// lock was taken, and another run may have finished the work since.
macro_rules! stage_script {
    () => {
        "set -eu; d=/var/lib/drydock; if [ -x \"$d/stage/result/bin/drydock-server\" ] && [ \"$(cat \"$d/stage/COMMIT\" 2>/dev/null)\" = \"$1\" ]; then cat >/dev/null; exit 0; fi; install -d -m 0755 -o root -g root \"$d\"; rm -rf \"$d/stage\"; mkdir -m 0755 \"$d/stage\" \"$d/stage/tree\"; tar -x -C \"$d/stage/tree\"; printf \"%s\\n\" \"$1\" >\"$d/stage/COMMIT\""
    };
}
pub(crate) use stage_script;

/// The fixed text the Mac runs as root to replace the stage with the tree on standard input
/// and the commit in `$1`, unless the stage holds a build of that commit. It holds no single
/// quote, so it is quoted whole into `sh -c '..'`.
pub const STAGE_SCRIPT: &str = stage_script!();

macro_rules! build_script {
    () => {
        "set -eu; if [ -x /var/lib/drydock/stage/result/bin/drydock-server ]; then exit 0; fi; nix=/nix/var/nix/profiles/default/bin/nix; [ -x \"$nix\" ] || { echo \"nix is not installed on this server yet: cloud-init may still be running\" >&2; exit 1; }; avail=$(awk \"/^MemAvailable:/ {print \\$2}\" /proc/meminfo); [ \"$avail\" -ge 700000 ] || { echo \"not enough free memory to build: ${avail} kB available, 700000 kB needed\" >&2; exit 1; }; free=$(df -Pk /nix | awk \"NR==2 {print \\$4}\"); [ \"$free\" -ge 4000000 ] || { echo \"not enough free space on /nix to build: ${free} kB free, 4000000 kB needed\" >&2; exit 1; }; exec \"$nix\" build --cores 1 --max-jobs 1 --no-update-lock-file --out-link /var/lib/drydock/stage/result path:/var/lib/drydock/stage/tree#drydock-server"
    };
}
pub(crate) use build_script;

/// The fixed text the Mac runs as root to build the tool, unless the stage holds a build, after
/// checking that the server can build. It holds no single quote, so it is quoted whole into
/// `sh -c '..'`.
pub const BUILD_SCRIPT: &str = build_script!();

/// Where the release's server programs are downloaded from: `<this>/v<version>/<asset>`.
macro_rules! release_downloads {
    () => {
        "https://github.com/btimothy-har/drydock/releases/download"
    };
}
pub(crate) use release_downloads;

pub const RELEASE_DOWNLOADS: &str = release_downloads!();

// Every failure is `exit 1` with a sentence of its own, whatever status the program that failed
// ended with: the Mac gives a meaning to 99 (the lock) and 255 (ssh) and to no other status.
macro_rules! fetch_script {
    () => {
        concat!(
            "set -eu; die() { echo \"$1\" >&2; exit 1; }; ",
            "if [ -x /var/lib/drydock/stage/result/bin/drydock-server ]; then exit 0; fi; ",
            "nix=/nix/var/nix/profiles/default/bin/nix; ",
            "[ -x \"$nix\" ] || die \"nix is not installed on this server yet: cloud-init may still be running\"; ",
            "cpu=$(uname -m); ",
            "case \"$cpu\" in x86_64) sha=$2;; aarch64) sha=$3;; ",
            "*) die \"no server program for $cpu: the release has programs for x86_64 and aarch64 only\";; esac; ",
            "url=\"",
            $crate::paths::release_downloads!(),
            "/v$1/drydock-server-$cpu-linux\"; ",
            "t=$(mktemp -d) || die \"could not make a scratch folder for the download\"; ",
            "trap \"rm -rf $t\" EXIT; ",
            "mkdir -p \"$t/p/bin\" || die \"could not make a scratch folder for the download\"; ",
            "status=0; curl --fail --silent --show-error --location --proto =https --tlsv1.2 --max-time 120 ",
            "--output \"$t/p/bin/drydock-server\" \"$url\" || status=$?; ",
            "if [ \"$status\" -eq 22 ]; then die \"GitHub answered with an error for $url\"; ",
            "elif [ \"$status\" -ne 0 ]; then die \"the server program could not be downloaded from $url: GitHub may be unreachable\"; fi; ",
            "printf \"%s  %s\\n\" \"$sha\" \"$t/p/bin/drydock-server\" | sha256sum -c - >/dev/null 2>&1 || ",
            "die \"the server program downloaded for $cpu does not match the hash this drydock was released with; ",
            "the server holds no program yet: run the same command again, or build drydock from a clone\"; ",
            "chmod 0755 \"$t/p/bin/drydock-server\" || die \"could not make a scratch folder for the download\"; ",
            "store=$(\"$nix\" store add --name drydock-server \"$t/p\") || ",
            "die \"the server program could not be put in the Nix store\"; ",
            "\"$nix\" build --out-link /var/lib/drydock/stage/result \"$store\" || ",
            "die \"the server program could not be put in the Nix store\""
        )
    };
}
pub(crate) use fetch_script;

/// The fixed text the Mac runs as root to install the release's server program: `$1` is the
/// version, `$2` and `$3` the SHA-256 of the x86_64 and the aarch64 program. It holds no single
/// quote, so it is quoted whole into `sh -c '..'`.
pub const FETCH_SCRIPT: &str = fetch_script!();

// The lock on the server: a stage, a build and an apply run one at a time, as root, under it.
// A caller that finds it taken does not wait: `flock -n` exits `EXIT_LOCK_BUSY` at once, so
// nothing queues on the server to run after its caller has gone; no program of the server exits
// with that status. The lock file is made, in `/run`, which always exists, with a umask that
// makes it private to root, as any other account that could open it could hold it; the command
// runs under the umask it was started with. `-o` keeps the lock out of the programs the command
// starts, so one left running cannot hold it. Macros, as the scripts are, for `concat!`.
macro_rules! lock_file {
    () => {
        "/run/drydock-stage.lock"
    };
}
macro_rules! exit_lock_busy {
    () => {
        99
    };
}
macro_rules! locked {
    ($($text:expr),+) => {
        concat!(
            "sudo sh -c '(umask 077; : >>",
            $crate::paths::lock_file!(),
            "); exec flock \"$@\"' sh -o -n -E ",
            $crate::paths::exit_lock_busy!(),
            " ",
            $crate::paths::lock_file!(),
            " ",
            $($text),+
        )
    };
}
pub(crate) use {exit_lock_busy, lock_file, locked};

/// The file on the server that the lock is taken on.
pub const LOCK_FILE: &str = lock_file!();
/// What a stage, a build or an apply exits with, at once, when another run holds the lock.
pub const EXIT_LOCK_BUSY: i32 = exit_lock_busy!();

pub const PORT_MIN: u32 = 10000;
pub const PORT_MAX: u32 = 19999;

/// The secrets unit is waiting for 1Password; the unit retries. It is the unit's exit status,
/// which `apply` turns into a note for each app that has no secrets yet.
pub const EXIT_WAITING: i32 = 75;
/// The secrets program could not fetch an app's secrets for a reason waiting does not cure:
/// the app's secrets folder or its token is missing, the answer cannot be understood, or the
/// file cannot be written.
pub const EXIT_SECRETS_FAILED: i32 = 74;

/// The server paths under one root, `/` on a server and a scratch folder in tests.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    root: PathBuf,
}

impl Paths {
    pub fn new(root: impl Into<PathBuf>) -> Self {
        Paths { root: root.into() }
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    /// The root is `DRYDOCK_ROOT`, or `/` when it is unset or empty.
    pub fn from_env() -> Self {
        let root = std::env::var_os("DRYDOCK_ROOT").filter(|root| !root.is_empty());
        Paths::new(root.unwrap_or_else(|| "/".into()))
    }

    fn under(&self, absolute: &str) -> PathBuf {
        self.root.join(absolute.trim_start_matches('/'))
    }

    pub fn drydock_home(&self) -> PathBuf {
        self.under(DRYDOCK_HOME)
    }

    pub fn bundle_dir(&self) -> PathBuf {
        self.under(BUNDLE_DIR)
    }

    pub fn state_file(&self) -> PathBuf {
        self.under(STATE_FILE)
    }

    pub fn stage_dir(&self) -> PathBuf {
        self.under(STAGE_DIR)
    }

    pub fn tool_link(&self) -> PathBuf {
        self.under(TOOL_LINK)
    }

    pub fn gcroot_link(&self) -> PathBuf {
        self.under(GCROOT_LINK)
    }

    pub fn nix_bin(&self) -> PathBuf {
        self.under(NIX_BIN)
    }

    pub fn nix_store(&self) -> PathBuf {
        self.under(NIX_STORE)
    }

    pub fn keys_dir(&self) -> PathBuf {
        self.under(KEYS_DIR)
    }

    pub fn sshd_dropin(&self) -> PathBuf {
        self.under(SSHD_DROPIN)
    }

    pub fn sshd_tries_dropin(&self) -> PathBuf {
        self.under(SSHD_TRIES_DROPIN)
    }

    /// drydock's drop-in for one account's user manager. Its name sorts after `timeout.conf`,
    /// with which Ubuntu gives a manager 5 seconds to stop: of two drop-ins the later name wins.
    pub fn user_manager_dropin(&self, uid: Uid) -> PathBuf {
        self.under("/etc/systemd/system")
            .join(format!("user@{}.service.d", u32::from(uid)))
            .join("zz-drydock.conf")
    }

    pub fn tmpfiles(&self) -> PathBuf {
        self.under(TMPFILES)
    }

    pub fn secrets_dir(&self) -> PathBuf {
        self.under(SECRETS_DIR)
    }

    pub fn app_profile(&self) -> PathBuf {
        self.under(APP_PROFILE)
    }

    pub fn environment_d(&self) -> PathBuf {
        self.under(ENVIRONMENT_D)
    }

    pub fn old_environment_d(&self) -> PathBuf {
        self.under(OLD_ENVIRONMENT_D)
    }

    pub fn containers_dir(&self) -> PathBuf {
        self.under(CONTAINERS_DIR)
    }

    pub fn apparmor_dir(&self) -> PathBuf {
        self.under(APPARMOR_DIR)
    }

    pub fn apparmor_profile(&self) -> PathBuf {
        self.apparmor_dir().join("drydock-podman")
    }

    pub fn host_env(&self) -> PathBuf {
        self.under(HOST_ENV)
    }

    pub fn app_tokens_dir(&self) -> PathBuf {
        self.under(APP_TOKENS_DIR)
    }

    pub fn app_token(&self, app: &AppName) -> PathBuf {
        self.app_tokens_dir().join(app.as_str())
    }

    pub fn tunnel_token(&self) -> PathBuf {
        self.under(TUNNEL_TOKEN)
    }

    pub fn secrets_guard_dir(&self) -> PathBuf {
        self.under(SECRETS_GUARD_DIR)
    }

    /// The times 1Password was asked for the app's secrets in the last day.
    pub fn secrets_tries(&self, app: &AppName) -> PathBuf {
        self.secrets_guard_dir().join(format!("tries-{app}"))
    }

    pub fn passwd(&self) -> PathBuf {
        self.under(PASSWD)
    }

    pub fn group(&self) -> PathBuf {
        self.under(GROUP)
    }

    pub fn subuid(&self) -> PathBuf {
        self.under(SUBUID)
    }

    pub fn subgid(&self) -> PathBuf {
        self.under(SUBGID)
    }

    pub fn tunnel_unit(&self) -> PathBuf {
        self.under(TUNNEL_UNIT)
    }

    pub fn journal(&self) -> PathBuf {
        self.under(JOURNAL)
    }

    pub fn applied_commit(&self) -> PathBuf {
        self.under(APPLIED_COMMIT)
    }

    pub fn data_dir(&self) -> PathBuf {
        self.under(DATA_DIR)
    }

    pub fn data_unit(&self) -> PathBuf {
        self.under(DATA_UNIT)
    }

    pub fn apt_settings(&self) -> PathBuf {
        self.under(APT_SETTINGS)
    }

    pub fn ubuntu_step(&self) -> PathBuf {
        self.under(UBUNTU_STEP)
    }

    pub fn half_unpacked(&self) -> PathBuf {
        self.under(HALF_UNPACKED)
    }

    pub fn package_lists(&self) -> PathBuf {
        self.under(PACKAGE_LISTS)
    }

    pub fn temp_dir(&self) -> PathBuf {
        self.under(TEMP_DIR)
    }

    pub fn tailnet_unit(&self) -> PathBuf {
        self.under(TAILNET_UNIT)
    }

    pub fn tailscale_step(&self) -> PathBuf {
        self.under(TAILSCALE_STEP)
    }

    pub fn tailscale_packages(&self) -> PathBuf {
        self.under(TAILSCALE_PACKAGES)
    }

    pub fn system_unit(&self) -> PathBuf {
        self.under(SYSTEM_UNIT)
    }

    pub fn system_tool_link(&self) -> PathBuf {
        self.under(SYSTEM_TOOL_LINK)
    }

    pub fn move_step(&self) -> PathBuf {
        self.under(MOVE_STEP)
    }

    pub fn move_unit(&self) -> PathBuf {
        self.under(MOVE_UNIT)
    }

    pub fn move_tool_link(&self) -> PathBuf {
        self.under(MOVE_TOOL_LINK)
    }

    pub fn move_dir(&self) -> PathBuf {
        self.under(MOVE_DIR)
    }

    pub fn apps_stopped(&self) -> PathBuf {
        self.under(APPS_STOPPED)
    }

    /// The drop-in that keeps the user manager of `uid` from starting while `APPS_STOPPED` is there.
    pub fn manager_condition(&self, uid: u32) -> PathBuf {
        self.under(RUNTIME_UNITS)
            .join(format!("user@{uid}.service.d/drydock-move.conf"))
    }

    pub fn linger(&self, account: &str) -> PathBuf {
        self.under(LINGER_DIR).join(account)
    }

    pub fn proc_dir(&self) -> PathBuf {
        self.under("/proc")
    }

    pub fn block_devices(&self) -> PathBuf {
        self.under("/sys/class/block")
    }

    pub fn lock_file(&self) -> PathBuf {
        self.under(LOCK_FILE)
    }

    pub fn restart_required(&self) -> PathBuf {
        self.under(RESTART_REQUIRED)
    }

    pub fn restart_packages(&self) -> PathBuf {
        self.under(RESTART_PACKAGES)
    }

    pub fn boot_dir(&self) -> PathBuf {
        self.under(BOOT_DIR)
    }

    pub fn kernel_release(&self) -> PathBuf {
        self.under(KERNEL_RELEASE)
    }

    pub fn disk(&self, serial: &DiskSerial) -> PathBuf {
        self.under(&format!("{DISK_BY_ID}{serial}"))
    }
}
