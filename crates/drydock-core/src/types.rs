//! The strings and numbers of the contracts that have a rule. Each is a type that cannot
//! be built from a value breaking its rule, so a loaded record, request or state is valid
//! by construction and no later code checks it again. Every rule matches the whole string.

use std::fmt;
use std::net::IpAddr;

use serde::{Deserialize, Deserializer, Serialize};

use crate::paths::{PORT_MAX, PORT_MIN};

// Defines a type holding a String that passes `$ok`; `$rule` words the rule for the error.
macro_rules! string_type {
    ($name:ident, $what:literal, $rule:literal, $ok:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
        #[serde(try_from = "String", into = "String")]
        pub struct $name(String);

        impl $name {
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl TryFrom<String> for $name {
            type Error = String;

            fn try_from(value: String) -> Result<Self, String> {
                if $ok(&value) {
                    Ok(Self(value))
                } else {
                    Err(format!("{} {:?} {}", $what, value, $rule))
                }
            }
        }

        // Lets a map keyed by this type be looked up with a plain `&str`.
        impl std::borrow::Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl From<$name> for String {
            fn from(value: $name) -> String {
                value.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

// A lowercase letter, then lowercase letters, digits and dashes, at most `max` bytes in all.
fn slug(s: &str, max: usize) -> bool {
    let mut chars = s.chars();
    s.len() <= max
        && chars.next().is_some_and(|c| c.is_ascii_lowercase())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

// One dot-separated part of a hostname: lowercase letters, digits and dashes, no dash at
// either end.
fn dns_label(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && !s.ends_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

fn dns_name(s: &str) -> bool {
    s.split('.').count() >= 2 && s.split('.').all(dns_label)
}

fn lower_hex(s: &str, len: usize) -> bool {
    s.len() == len && s.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn cloudflare_hash(s: &str) -> bool {
    s.strip_prefix("sha256:").is_some_and(|h| lower_hex(h, 64))
}

// `<algorithm> <base64 key>[ <comment>]`: the comment is free text but one line.
fn deploy_key(s: &str) -> bool {
    let Some((algorithm, rest)) = s.split_once(' ') else {
        return false;
    };
    let (key, comment) = rest.split_once(' ').unwrap_or((rest, ""));
    let body = key.trim_end_matches('=');
    matches!(
        algorithm,
        "ssh-ed25519" | "ecdsa-sha2-nistp256" | "ecdsa-sha2-nistp384" | "ecdsa-sha2-nistp521"
    ) && !body.is_empty()
        && body
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'+' || b == b'/')
        && !comment.contains('\n')
}

// A short label that is a folder name: a lowercase letter or digit, then lowercase letters,
// digits and dashes, at most 31 bytes in all.
fn workspace_label(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 31
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c.is_ascii_digit())
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

// The host goes to `ssh` as an argument: no space, and no leading dash that would make it
// an option.
fn host_address(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('-')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b':' | b'-'))
}

// A login name as useradd takes it.
fn admin_user(s: &str) -> bool {
    let mut chars = s.chars();
    s.len() <= 32
        && chars
            .next()
            .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '-')
}

fn stage_dir(s: &str) -> bool {
    s.len() > 1
        && s.starts_with('/')
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'/' | b'-'))
        && !s.split('/').any(|part| part == "..")
}

fn non_empty(s: &str) -> bool {
    !s.is_empty()
}

// Not empty and no control character: these names are arguments of `op`.
fn plain_text(s: &str) -> bool {
    !s.is_empty() && !s.chars().any(char::is_control)
}

string_type!(
    AppName,
    "app name",
    "must match [a-z][a-z0-9-]{0,20}",
    |s: &str| slug(s, 21)
);
string_type!(
    ServerName,
    "server name",
    "must match [a-z][a-z0-9-]{0,30}",
    |s: &str| slug(s, 31)
);
string_type!(
    ServiceName,
    "service name",
    "must match [a-z][a-z0-9-]{0,30}",
    |s: &str| slug(s, 31)
);
string_type!(
    ServiceLabel,
    "service",
    "must match [a-z][a-z0-9-]{0,28} and not end with a dash",
    |s: &str| slug(s, 29) && !s.ends_with('-')
);

/// The name of an app's service, private and public alike: `<app>-<service>`.
pub fn name_of_service(app: &AppName, service: &ServiceLabel) -> Result<ServiceName, String> {
    let name = format!("{app}-{service}");
    let length = name.len();
    ServiceName::try_from(name.clone())
        .map_err(|_| format!("the name {name} has {length} characters, and a name has at most 31"))
}

string_type!(
    RouteLabel,
    "route label",
    "must match [a-z][a-z0-9-]* and not be secrets",
    |s: &str| slug(s, usize::MAX) && s != "secrets"
);
string_type!(
    Hostname,
    "hostname",
    "must be lowercase labels of letters, digits and dashes joined by dots",
    dns_name
);
string_type!(
    Zone,
    "zone",
    "must be lowercase labels of letters, digits and dashes joined by dots",
    dns_name
);
string_type!(
    DeployKey,
    "deploy key",
    "must be ssh-ed25519 or ecdsa-sha2-nistp256|384|521, a base64 key and an optional comment",
    deploy_key
);
string_type!(
    CommitSha,
    "commit",
    "must be 40 lowercase hex digits",
    |s: &str| lower_hex(s, 40)
);
string_type!(
    Sha256,
    "sha-256",
    "must be 64 lowercase hex digits",
    |s: &str| lower_hex(s, 64)
);
string_type!(
    ReleaseVersion,
    "release version",
    "must match [0-9A-Za-z.+-]{1,64}",
    |s: &str| (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'+' | b'-'))
);
string_type!(
    TailscaleVersion,
    "Tailscale version",
    "must be three numbers joined by dots",
    |s: &str| s.split('.').count() == 3
        && s.split('.')
            .all(|n| (1..=6).contains(&n.len()) && n.bytes().all(|b| b.is_ascii_digit()))
);

/// The server program of a release: the version its tag and assets carry and the SHA-256 of the
/// program for each CPU a server can have.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerRelease {
    pub version: ReleaseVersion,
    pub sha256_x86_64: Sha256,
    pub sha256_aarch64: Sha256,
}

string_type!(
    CloudflareHash,
    "cloudflare hash",
    "must be sha256: and 64 lowercase hex digits",
    cloudflare_hash
);
string_type!(
    HostAddress,
    "server host",
    "must be letters, digits, dots, colons and dashes, not starting with a dash",
    host_address
);
string_type!(
    AdminUser,
    "admin user",
    "must match [a-z_][a-z0-9_-]{0,31}",
    admin_user
);
string_type!(
    StageDir,
    "stage folder",
    "must be an absolute path of letters, digits and . _ - / without ..",
    stage_dir
);
string_type!(
    TunnelAccount,
    "tunnel account",
    "must not be empty",
    non_empty
);
string_type!(TunnelId, "tunnel id", "must not be empty", non_empty);
string_type!(
    VaultName,
    "vault",
    "must not be empty or hold a control character",
    plain_text
);
string_type!(
    ItemTitle,
    "item title",
    "must not be empty or hold a control character",
    plain_text
);
// ASSUMPTION, from documentation only (a real account must confirm): the id of a 1Password
// Environment is letters and digits, as `6ijsqfxvdxlwjcpsx7yrzs3tka` is.
string_type!(
    EnvironmentId,
    "Environment id",
    "must match [A-Za-z0-9]{1,64}",
    |s: &str| (1..=64).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_alphanumeric())
);
string_type!(
    WorkspaceLabel,
    "workspace label",
    "must match [a-z0-9][a-z0-9-]{0,30}",
    workspace_label
);
string_type!(PathRule, "route path", "must not be empty", non_empty);
string_type!(
    StepName,
    "step name",
    "must match [a-z][a-z0-9-]{0,30}",
    |s: &str| slug(s, 31)
);
string_type!(
    SecretName,
    "secret name",
    "must match [A-Z][A-Z0-9_]{0,63}",
    |s: &str| {
        s.len() <= 64
            && s.bytes().next().is_some_and(|b| b.is_ascii_uppercase())
            && s.bytes()
                .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit() || b == b'_')
    }
);
string_type!(
    Tag,
    "tag",
    "must be tag: and a lowercase name",
    |s: &str| s.strip_prefix("tag:").is_some_and(|n| slug(n, usize::MAX))
);
// Vultr's words for a region or a size.
string_type!(
    VendorWord,
    "vendor word",
    "must be lowercase letters, digits and dashes",
    |s: &str| !s.is_empty()
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
);
// The serial a virtio disk shows under `/dev/disk/by-id`: its own limit is 20 characters.
string_type!(
    DiskSerial,
    "disk serial",
    "must match [A-Za-z0-9_-]{1,20}",
    |s: &str| (1..=20).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
);
string_type!(
    VolumeName,
    "volume name",
    "must match [a-z][a-z0-9-]{0,31}",
    |s: &str| slug(s, 32)
);

/// The kind of a block-storage volume, in the words drydock shows it in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum VolumeKind {
    Performance,
    Standard,
}

// A nixpkgs attribute path: names of letters, digits, `_`, `'` and `-`, not starting with a
// digit, dash or quote, joined by dots.
fn package(s: &str) -> bool {
    s.len() <= 100
        && s.split('.').all(|name| {
            name.bytes()
                .next()
                .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'\'' | b'-'))
        })
}

fn email(s: &str) -> bool {
    s.split_once('@').is_some_and(|(user, domain)| {
        !user.is_empty() && !domain.is_empty() && !domain.contains('@')
    }) && !s.chars().any(|c| c.is_whitespace() || c.is_control())
}

string_type!(
    Package,
    "package",
    "must be nixpkgs attribute names joined by dots",
    package
);
string_type!(
    Email,
    "email",
    "must be one @ with text on both sides and no space",
    email
);
string_type!(
    PersonName,
    "name",
    "must not be empty or hold a control character",
    plain_text
);

// A literal host and a port or `*`, as sshd's PermitOpen takes them; the port in digits only, as
// the profile `private` checks it (a `+` that Rust's parse takes would fail the switch).
fn forward(s: &str) -> bool {
    s.rsplit_once(':').is_some_and(|(host, port)| {
        !host.is_empty()
            && !host
                .chars()
                .any(|c| c == '*' || c.is_whitespace() || c.is_control())
            && (port == "*"
                || (port.bytes().all(|b| b.is_ascii_digit())
                    && port.parse::<u16>().is_ok_and(|p| p > 0)))
    })
}

string_type!(
    Forward,
    "forward",
    "must be host:port or host:*, with a literal host",
    forward
);

/// The port of the Mac's own sshd, a number in the file of the Mac's lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u16")]
pub struct SshPort(u16);

impl TryFrom<u32> for SshPort {
    type Error = String;

    fn try_from(value: u32) -> Result<Self, String> {
        match u16::try_from(value) {
            Ok(port) if port > 0 => Ok(SshPort(port)),
            _ => Err(format!(
                "port {value} must be a whole number from 1 to 65535"
            )),
        }
    }
}

impl From<SshPort> for u16 {
    fn from(port: SshPort) -> u16 {
        port.0
    }
}

/// The address of the Mac's own sshd, as the file of the Mac's lists gives it: one specific IPv4
/// or IPv6 address.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ListenAddress(IpAddr);

impl TryFrom<String> for ListenAddress {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        match value.parse::<IpAddr>() {
            Ok(address) if address.is_unspecified() => Err(format!(
                "address {value:?} must be one specific address, not 0.0.0.0 or ::"
            )),
            // The profile `private` takes an IPv6 address in its colon form only.
            Ok(IpAddr::V6(address)) if address.to_ipv4_mapped().is_some() => Err(format!(
                "address {value:?} must not be an IPv4-mapped IPv6 address: give the IPv4 address"
            )),
            Ok(address) => Ok(ListenAddress(address)),
            Err(_) => Err(format!("address {value:?} must be an IPv4 or IPv6 address")),
        }
    }
}

impl From<ListenAddress> for String {
    fn from(address: ListenAddress) -> String {
        address.0.to_string()
    }
}

impl From<ListenAddress> for IpAddr {
    fn from(address: ListenAddress) -> IpAddr {
        address.0
    }
}

impl fmt::Display for ListenAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// One self-contained piece of a machine's toolchain.
// Read through `TryFrom<String>` rather than serde's own words, so a refused profile quotes its
// text as the other values do, which is how a person finds it in a lists file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub enum Profile {
    Base,
    /// Set by drydock itself, git's name and email in `~/.gitconfig`: no file of the tree.
    Identity,
    Development,
    Desk,
    Private,
    Runtime,
    Agents,
}

impl Profile {
    /// Every profile, in the order the screen lists them.
    pub const ALL: [Profile; 7] = [
        Profile::Base,
        Profile::Identity,
        Profile::Development,
        Profile::Desk,
        Profile::Private,
        Profile::Runtime,
        Profile::Agents,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Profile::Base => "base",
            Profile::Identity => "identity",
            Profile::Development => "development",
            Profile::Desk => "desk",
            Profile::Private => "private",
            Profile::Runtime => "runtime",
            Profile::Agents => "agents",
        }
    }
}

impl TryFrom<String> for Profile {
    type Error = String;

    fn try_from(value: String) -> Result<Self, String> {
        Profile::ALL
            .into_iter()
            .find(|profile| profile.as_str() == value)
            .ok_or_else(|| {
                let all: Vec<&str> = Profile::ALL.into_iter().map(Profile::as_str).collect();
                format!("profile {value:?} must be one of {}", all.join(", "))
            })
    }
}

impl From<Profile> for String {
    fn from(profile: Profile) -> String {
        profile.as_str().to_owned()
    }
}

string_type!(NonEmpty, "value", "must not be empty", non_empty);

/// A port an app listens on, inside the range the record's rules fix.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Port(u16);

impl TryFrom<u32> for Port {
    type Error = String;

    fn try_from(n: u32) -> Result<Self, String> {
        match u16::try_from(n) {
            Ok(port) if (PORT_MIN..=PORT_MAX).contains(&n) => Ok(Port(port)),
            _ => Err(format!("port {n} must be {PORT_MIN}-{PORT_MAX}")),
        }
    }
}

impl From<Port> for u32 {
    fn from(port: Port) -> u32 {
        port.0.into()
    }
}

impl fmt::Display for Port {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// The user id of an app.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Uid(u32);

impl TryFrom<u32> for Uid {
    type Error = String;

    fn try_from(n: u32) -> Result<Self, String> {
        if (20000..=59999).contains(&n) {
            Ok(Uid(n))
        } else {
            Err(format!("uid {n} must be 20000-59999"))
        }
    }
}

impl From<Uid> for u32 {
    fn from(uid: Uid) -> u32 {
        uid.0
    }
}

impl fmt::Display for Uid {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A field that must be present but may be null. Serde would otherwise take a missing key
/// for null.
pub fn required<'de, D, T>(deserializer: D) -> Result<Option<T>, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de>,
{
    Option::deserialize(deserializer)
}

/// A field that must be present and null: `()` is what serde reads null as.
pub fn must_be_null<'de, D: Deserializer<'de>>(deserializer: D) -> Result<(), D::Error> {
    <()>::deserialize(deserializer)
}
