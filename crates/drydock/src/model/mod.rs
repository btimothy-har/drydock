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
    /// Set from the server's first write until the `server new` that makes it ends done; a
    /// record without it is a made server.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub making: bool,
    #[serde(deserialize_with = "apps")]
    pub apps: BTreeMap<AppName, App>,
}

/// The Mac's own record, kept in a file on that Mac: drydock writes its lists, and the person may
/// edit them and set the address, port and forwards of the profile `private`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MacFile {
    /// The profiles a person chose, besides `base`, which every machine has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Package>,
    /// The address of the Mac's sshd; Tailscale's when it is not set.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub address: Option<ListenAddress>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub port: Option<SshPort>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub forwards: Vec<Forward>,
}

/// Where a server's lists are kept, on the server.
pub(crate) const LISTS_FILE: &str = "~/.config/drydock/toolchain.json";

/// Fields of a record or an item that once held a server's lists: lists are kept on the server,
/// so these are dropped when a record is read and deleted when an item is written, and never
/// written.
pub(crate) const RETIRED_LISTS: [&str; 2] = ["profiles", "packages"];

/// A server's lists, kept in admin's `LISTS_FILE` on that server: drydock
/// writes them, and the person may edit them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerLists {
    /// The profiles a person chose, besides `base` and `private`, which every server has.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub profiles: Vec<Profile>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub packages: Vec<Package>,
}

impl ServerLists {
    /// The lists a person gave, as a server keeps them: `base` and `private` are every
    /// server's and never kept, and nothing is kept twice.
    pub(crate) fn kept(profiles: &[Profile], packages: &[Package]) -> ServerLists {
        ServerLists {
            profiles: Self::kept_profiles(profiles),
            packages: unique(packages),
        }
    }

    pub(crate) fn kept_profiles(given: &[Profile]) -> Vec<Profile> {
        unique(given)
            .into_iter()
            .filter(|p| !matches!(p, Profile::Base | Profile::Private))
            .collect()
    }
}

/// `given` without the repeats, in its order.
pub(crate) fn unique<T: PartialEq + Clone>(given: &[T]) -> Vec<T> {
    let mut kept: Vec<T> = Vec::new();
    for item in given {
        if !kept.contains(item) {
            kept.push(item.clone());
        }
    }
    kept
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
/// server's name, for display), and free when `instance` is absent. A free volume with a `server`
/// was on that server before.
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

impl VolumeFile {
    /// The server a free volume was on before: what it held there is still on it.
    pub fn was_on(&self) -> Option<&ServerName> {
        self.server.as_ref().filter(|_| self.instance.is_none())
    }

    /// What holds the volume: its server's name, or `instance <id>` when the record names no
    /// server; none when it is free, whatever server name the record kept.
    pub fn holder(&self) -> Option<String> {
        match (&self.server, &self.instance) {
            (Some(server), Some(_)) => Some(server.to_string()),
            (None, Some(instance)) => Some(format!("instance {instance}")),
            (_, None) => None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct App {
    pub port: Port,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<ServiceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<Hostname>,
    /// The app's services, each with an address of its own beside the app's.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub services: BTreeMap<ServiceLabel, AppService>,
    pub secrets: BTreeSet<SecretName>,
    /// The 1Password Environment the server reads the app's secrets from.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub environment: Option<EnvironmentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub login_key: Option<DeployKey>,
}

/// A part of an app that people open at an address of its own, `<app>-<service>` both private and
/// public. All else it shares with its app, which may give several addresses one port.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppService {
    pub port: Port,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub private: Option<ServiceName>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub public: Option<Hostname>,
}

/// One address of an app, its own or a service's.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Address<'a> {
    /// `None` for the app's own.
    pub service: Option<&'a ServiceLabel>,
    pub port: Port,
    pub private: Option<&'a ServiceName>,
    pub public: Option<&'a Hostname>,
}

impl Address<'_> {
    /// The name of the address, private and public alike, of an address of `app`.
    pub fn name(&self, app: &AppName) -> String {
        match self.service {
            None => app.to_string(),
            Some(service) => format!("{app}-{service}"),
        }
    }
}

impl App {
    /// The app's own address, then its services' by their names.
    pub fn addresses(&self) -> impl Iterator<Item = Address<'_>> {
        let own = Address {
            service: None,
            port: self.port,
            private: self.private.as_ref(),
            public: self.public.as_ref(),
        };
        std::iter::once(own).chain(self.services.iter().map(|(label, service)| Address {
            service: Some(label),
            port: service.port,
            private: service.private.as_ref(),
            public: service.public.as_ref(),
        }))
    }

    /// The public hosts of the app and its services.
    pub fn hosts(&self) -> impl Iterator<Item = &Hostname> {
        self.addresses().filter_map(|address| address.public)
    }
}

/// How a person knows the address of `app` that is its own, or `service`'s.
pub fn owner_words(app: &AppName, service: Option<&ServiceLabel>) -> String {
    match service {
        None => format!("app {app}"),
        Some(service) => format!("service {service} of app {app}"),
    }
}

/// The first name that an app or a service of `app` shares with one of `others`, when one of the
/// two is a service's, with the words of both. A service's name is taken whether it is private or
/// public; two apps of one name on two servers are told apart by their addresses.
pub(crate) fn shared_name(
    (name, app): (&AppName, &App),
    others: &BTreeMap<AppName, App>,
) -> Option<(String, String, String)> {
    let names = |name: &AppName, app: &App| -> Vec<(String, bool, String)> {
        let of = |it: Address| {
            let words = owner_words(name, it.service);
            (it.name(name), it.service.is_some(), words)
        };
        app.addresses().map(of).collect()
    };
    let own = names(name, app);
    others.iter().find_map(|(other, held)| {
        names(other, held)
            .into_iter()
            .find_map(|(theirs, service, words)| {
                let (_, _, ours) = (own.iter())
                    .find(|(ours, ours_is, _)| *ours == theirs && (service || *ours_is))?;
                Some((theirs, ours.clone(), words))
            })
    })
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

// Records `value` for `owner`; two apps that own one value are an error naming both.
fn claim<'a, T: Ord + Display>(
    seen: &mut BTreeMap<T, &'a AppName>,
    what: &str,
    value: T,
    owner: &'a AppName,
) -> Result<()> {
    match seen.get(&value) {
        Some(first) if *first != owner => Err(Error::failure(format!(
            "{what} {value} is used by apps {first} and {owner}"
        ))),
        _ => {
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
            for address in app.addresses() {
                let full = match address.service {
                    Some(service) => Some(name_of_service(name, service).map_err(Error::failure)?),
                    None => None,
                };
                if let (Some(full), None, None) = (&full, address.private, address.public) {
                    return Err(Error::failure(format!(
                        "service {full} has neither a private nor a public name"
                    )));
                }
                // Within an app the names alone keep the addresses apart.
                let named = |it: &str| full.as_ref().is_none_or(|full| it == full.as_str());
                let host = address.public.map(|host| host.as_str());
                let label = host.map(|host| host.split('.').next().unwrap_or_default());
                if let Some(wrong) = (address.private.map(ServiceName::as_str).into_iter())
                    .chain(label)
                    .find(|it| !named(it))
                {
                    return Err(Error::failure(format!(
                        "{} is called {wrong}, which is not its name",
                        owner_words(name, address.service)
                    )));
                }
                if let Some(host) = host {
                    claim(&mut public, "public name", host, name)?;
                }
                if let Some(service) = address.private {
                    claim(&mut private, "private name", service.as_str(), name)?;
                }
                claim(&mut ports, "port", u32::from(address.port), name)?;
            }
            let mut others = self.apps.clone();
            others.remove(name);
            if let Some((shared, one, other)) = shared_name((name, app), &others) {
                return Err(Error::failure(format!(
                    "{one} and {other} are both called {shared}"
                )));
            }
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        pretty(self)
    }
}
