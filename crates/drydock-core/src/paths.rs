//! The paths and names the programs share, and the exit codes they promise.

use std::path::{Path, PathBuf};

// Users and group.
pub const PLATFORM_USER: &str = "drydock";
pub const DRYDOCK_GROUP: &str = "drydock";
pub const ADMIN_USER: &str = "admin";
pub const APP_USER_PREFIX: &str = "app-";
pub const APP_UID_BASE: u32 = 20000;
pub const DRYDOCK_HOME: &str = "/home/drydock";

// Server paths.
pub const BUNDLE_DIR: &str = "/usr/local/lib/drydock";
pub const BUNDLE_BIN: &str = "/usr/local/lib/drydock/server/bin";
pub const STATE_FILE: &str = "/var/lib/drydock/state.json";
pub const STAGE_DIR: &str = "/var/lib/drydock/stage";
pub const TOOL_LINK: &str = "/var/lib/drydock/server";
pub const GCROOT_LINK: &str = "/nix/var/nix/gcroots/drydock-server";
pub const NIX_BIN: &str = "/nix/var/nix/profiles/default/bin/nix";
pub const NIX_STORE: &str = "/nix/store";
pub const KEYS_DIR: &str = "/etc/ssh/drydock-keys";
pub const SSHD_DROPIN: &str = "/etc/ssh/sshd_config.d/10-drydock.conf";
pub const TMPFILES: &str = "/etc/tmpfiles.d/drydock.conf";
pub const SECRETS_DIR: &str = "/run/drydock/secrets";
pub const APP_PROFILE: &str = "/nix/var/nix/profiles/drydock-app";
pub const ENVIRONMENT_D: &str = "/etc/environment.d/10-drydock.conf";
pub const CONTAINERS_DIR: &str = "/etc/containers";
pub const APPARMOR_DIR: &str = "/etc/apparmor.d";
pub const HOST_ENV: &str = "/etc/drydock/host.env";
pub const OP_ENV: &str = "/home/drydock/.config/drydock/op.env";
pub const TUNNEL_TOKEN: &str = "/home/drydock/.config/drydock/tunnel-token";
pub const PASSWD: &str = "/etc/passwd";
pub const TUNNEL_UNIT: &str = "/etc/systemd/user/drydock-tunnel.service";

/// The journal: one line per start and finish of a step that a rerun must be able to complete.
pub const JOURNAL: &str = "/var/lib/drydock/journal";
pub const LEDGER: &str = "/home/drydock/.local/state/drydock/ledger";
pub const APPLIED_COMMIT: &str = "/home/drydock/.config/drydock/applied-commit";
pub const OP_CHECKED: &str = "/home/drydock/.config/drydock/op-checked";

// The text is a macro so `concat!` can build the remote command from it as a literal.
macro_rules! stage_script {
    () => {
        "set -eu; d=/var/lib/drydock; install -d -m 0755 -o root -g root \"$d\"; rm -rf \"$d/stage\"; mkdir -m 0755 \"$d/stage\" \"$d/stage/tree\"; tar -x -C \"$d/stage/tree\"; printf \"%s\\n\" \"$1\" >\"$d/stage/COMMIT\""
    };
}
pub(crate) use stage_script;

/// The fixed text the Mac runs as root to replace the stage with the tree on standard input
/// and the commit in `$1`. It holds no single quote, so it is quoted whole into `sh -c '..'`.
pub const STAGE_SCRIPT: &str = stage_script!();

macro_rules! build_script {
    () => {
        "set -eu; nix=/nix/var/nix/profiles/default/bin/nix; [ -x \"$nix\" ] || { echo \"nix is not installed on this server yet: cloud-init may still be running\" >&2; exit 1; }; avail=$(awk \"/^MemAvailable:/ {print \\$2}\" /proc/meminfo); [ \"$avail\" -ge 700000 ] || { echo \"not enough free memory to build: ${avail} kB available, 700000 kB needed\" >&2; exit 1; }; free=$(df -Pk /nix | awk \"NR==2 {print \\$4}\"); [ \"$free\" -ge 4000000 ] || { echo \"not enough free space on /nix to build: ${free} kB free, 4000000 kB needed\" >&2; exit 1; }; exec \"$nix\" build --cores 1 --max-jobs 1 --no-write-lock-file --out-link /var/lib/drydock/stage/result path:/var/lib/drydock/stage/tree#drydock-server"
    };
}
pub(crate) use build_script;

/// The fixed text the Mac runs as root to check the server can build, then build the tool.
/// It holds no single quote, so it is quoted whole into `sh -c '..'`.
pub const BUILD_SCRIPT: &str = build_script!();

pub const PORT_MIN: u32 = 10000;
pub const PORT_MAX: u32 = 19999;

/// The secrets unit is waiting for 1Password's budget; the unit retries. It is the unit's exit
/// status, which `apply` turns into a failure of the step `secrets`.
pub const EXIT_WAITING: i32 = 75;
/// The secrets program could not fetch an app's secrets for a reason waiting does not cure:
/// the app's secrets folder is missing, its item has no field that can be written, or the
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

    pub fn bundle_bin(&self) -> PathBuf {
        self.under(BUNDLE_BIN)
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

    pub fn op_env(&self) -> PathBuf {
        self.under(OP_ENV)
    }

    pub fn tunnel_token(&self) -> PathBuf {
        self.under(TUNNEL_TOKEN)
    }

    pub fn ledger(&self) -> PathBuf {
        self.under(LEDGER)
    }

    pub fn passwd(&self) -> PathBuf {
        self.under(PASSWD)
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

    pub fn op_checked(&self) -> PathBuf {
        self.under(OP_CHECKED)
    }
}
