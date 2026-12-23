//! The settings and a server's record, the data a program keeps for its owner. A name, port,
//! key or vendor word is a type that cannot be built from a value breaking its rule, so a
//! loaded part is valid for those by construction; `check` is what a save also asks of what
//! no type can know alone.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt::{self, Display};
use std::marker::PhantomData;

use drydock_core::error::{Error, Result};
use drydock_core::types::*;
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Settings {
    pub tailnet: Hostname,
    pub tags: Tags,
    pub vultr: Vultr,
    pub defaults: Defaults,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tags {
    pub server: Tag,
    pub app: Tag,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Vultr {
    pub network: NonEmpty,
    pub os: NonEmpty,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Defaults {
    pub region: VendorWord,
    pub size: VendorWord,
}

/// One server's record, kept under its name in the store. `region`, `size` and `image` are what
/// it was made with, so changing the defaults never reaches an existing server.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerFile {
    pub region: VendorWord,
    pub size: VendorWord,
    pub image: NonEmpty,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub secret_service_account: Option<NonEmpty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host_key: Option<DeployKey>,
    /// The Tailscale node id of the machine the server joined the tailnet as, the one a removal
    /// may delete: a machine of the same name and tag can be another vault's. It is written once
    /// that machine has answered a login, and cleared when the machine is made again.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device_id: Option<NonEmpty>,
    /// The volume a destroy saw on the machine, written before the machine row: a rerun after the
    /// machine went, or after an apply cut once the outputs were gone, binds it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<SeenVolume>,
    /// The profiles a person chose for the server's toolchain, besides `base` and `private`,
    /// which every server has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    /// The extra packages of the server's toolchain.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Package>,
    #[serde(deserialize_with = "apps")]
    pub apps: BTreeMap<AppName, App>,
}

/// What the person is, the same on every machine: the item `personal`, filled in by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Personal {
    #[serde(default)]
    pub name: Option<PersonName>,
    #[serde(default)]
    pub email: Option<Email>,
    /// The public key 1Password signs commits with on a Mac; servers never sign.
    #[serde(default)]
    pub signing_key: Option<SigningKey>,
    /// Why the item cannot be read, with no field set: the profile `identity` raises it.
    #[serde(skip)]
    pub refused: Option<String>,
    /// Why the signing key cannot be read, with the name and email kept: only a Mac, which
    /// signs, raises it.
    #[serde(skip)]
    pub signing_refused: Option<String>,
}

/// The Mac's own record: the item `mac <name>`. drydock writes its lists; the person may edit them,
/// and sets the port and forwards of the profile `private`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacFile {
    /// The profiles a person chose, besides `base`, which every machine has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Package>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<SshPort>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
    /// Why the item cannot be read, with no field set: `drydock toolchain --mac` raises it.
    #[serde(skip)]
    pub refused: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SeenVolume {
    pub name: VolumeName,
    /// The instance the volume was on.
    pub instance: NonEmpty,
}

/// One volume's record, kept under its name in the store: what Home, the plans and the request
/// to a server need, read with no state. `region`, `size_gb` and `kind` are what Vultr said at
/// the last refresh; the volume is attached to the instance `instance` (and `server` is that
/// server's name, for display), and free when both are absent.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct VolumeFile {
    pub region: VendorWord,
    pub size_gb: u32,
    pub kind: VolumeKind,
    /// The serial the server sees the disk under.
    pub mount_id: DiskSerial,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub instance: Option<NonEmpty>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<ServerName>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub port: Port,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<ServiceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<Hostname>,
    pub secrets: BTreeSet<SecretName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_key: Option<DeployKey>,
}

// serde's map reading keeps the last of a repeated key and says nothing; a repeat here is an
// error naming it, so a block pasted a second time under the same key cannot drop the first.
fn no_repeats<'de, D, K, V>(
    d: D,
    what: &'static str,
) -> std::result::Result<BTreeMap<K, V>, D::Error>
where
    D: Deserializer<'de>,
    K: Deserialize<'de> + Ord + Display,
    V: Deserialize<'de>,
{
    struct Entries<K, V>(&'static str, PhantomData<(K, V)>);

    impl<'de, K, V> Visitor<'de> for Entries<K, V>
    where
        K: Deserialize<'de> + Ord + Display,
        V: Deserialize<'de>,
    {
        type Value = BTreeMap<K, V>;

        fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
            write!(f, "a map of {}s", self.0)
        }

        fn visit_map<A: MapAccess<'de>>(
            self,
            mut map: A,
        ) -> std::result::Result<Self::Value, A::Error> {
            let mut entries = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<K, V>()? {
                if entries.contains_key(&key) {
                    return Err(de::Error::custom(format!(
                        "{} {key} is listed twice",
                        self.0
                    )));
                }
                entries.insert(key, value);
            }
            Ok(entries)
        }
    }

    d.deserialize_map(Entries(what, PhantomData))
}

fn apps<'de, D: Deserializer<'de>>(d: D) -> std::result::Result<BTreeMap<AppName, App>, D::Error> {
    no_repeats(d, "app")
}

impl Settings {
    pub fn parse(json: &str) -> Result<Settings> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn to_json(&self) -> String {
        pretty(self)
    }
}

pub(crate) fn pretty(value: &impl Serialize) -> String {
    let mut json = serde_json::to_string_pretty(value).expect("these types serialise");
    json.push('\n');
    json
}

// Records `value` for `owner`; two owners of one value are an error naming both.
fn unique<'a, T: Ord + Display>(
    seen: &mut BTreeMap<T, &'a AppName>,
    what: &str,
    value: T,
    owner: &'a AppName,
) -> Result<()> {
    match seen.get(&value) {
        Some(first) => Err(Error::failure(format!(
            "{what} {value} is used by apps {first} and {owner}"
        ))),
        None => {
            seen.insert(value, owner);
            Ok(())
        }
    }
}

impl ServerFile {
    pub fn parse(json: &str) -> Result<ServerFile> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn check(&self) -> Result<()> {
        let (mut ports, mut private, mut public) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        for (name, app) in &self.apps {
            if app.private.is_none() && app.public.is_none() {
                return Err(Error::failure(format!(
                    "app {name} has neither a private nor a public name"
                )));
            }
            if let Some(host) = &app.public {
                unique(&mut public, "public name", host.as_str(), name)?;
            }
            if let Some(service) = &app.private {
                unique(&mut private, "private name", service.as_str(), name)?;
            }
            unique(&mut ports, "port", u32::from(app.port), name)?;
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        pretty(self)
    }
}
