//! The settings and a server's record: the parts of the bundle (`files`) that `age` encrypts
//! whole. A name, port, key or vendor word is a type that cannot
//! be built from a value breaking its rule, so a loaded part is valid for those by
//! construction; `check` is what a save also asks of what no type can know alone.

pub mod age;
pub mod files;
pub(crate) mod private;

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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cloudflare: Option<Cloudflare>,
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

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Cloudflare {
    pub account: NonEmpty,
    pub domains: Vec<Zone>,
}

/// One server, named by its key in the bundle. `region`, `size` and `image` are what it was
/// made with, so changing the defaults never reaches an existing server.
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
    #[serde(deserialize_with = "apps")]
    pub apps: BTreeMap<AppName, App>,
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
// error naming it, so a copied block that was not renamed cannot drop the block it copied.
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

pub(crate) fn servers<'de, D: Deserializer<'de>>(
    d: D,
) -> std::result::Result<BTreeMap<ServerName, files::Part>, D::Error> {
    no_repeats(d, "server")
}

impl Settings {
    pub fn parse(json: &str) -> Result<Settings> {
        Ok(serde_json::from_str(json)?)
    }

    pub fn check(&self) -> Result<()> {
        if self
            .cloudflare
            .as_ref()
            .is_some_and(|cloudflare| cloudflare.domains.is_empty())
        {
            return Err(Error::failure("cloudflare.domains must not be empty"));
        }
        Ok(())
    }

    pub fn to_json(&self) -> String {
        pretty(self)
    }
}

fn pretty(value: &impl Serialize) -> String {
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

    pub fn check(&self, settings: &Settings) -> Result<()> {
        let domains: &[Zone] = settings
            .cloudflare
            .as_ref()
            .map_or(&[], |c| c.domains.as_slice());
        let (mut ports, mut private, mut public) =
            (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        for (name, app) in &self.apps {
            if app.private.is_none() && app.public.is_none() {
                return Err(Error::failure(format!(
                    "app {name} has neither a private nor a public name"
                )));
            }
            if let Some(host) = &app.public {
                let under_a_domain = host
                    .as_str()
                    .split_once('.')
                    .is_some_and(|(_, rest)| domains.iter().any(|d| d.as_str() == rest));
                if !under_a_domain {
                    return Err(Error::failure(format!(
                        "public name {host} of app {name} must be one label under a domain in the settings"
                    )));
                }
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
