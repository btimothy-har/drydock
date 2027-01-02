//! The new-server form.

use std::collections::BTreeMap;

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::types::{Profile, ServerName, VendorWord, VolumeKind, VolumeName};

use crate::engine::Action;
use crate::engine::plan::StorageChoice;
use crate::model::Defaults;
use crate::vendor::Listed;

use super::check::profiles_words;
use super::choice_list::Choice;
use super::draw::{kind_word, right_aligned};
use super::{Step, VolumeRow, Wanted};

pub const LABELS: [&str; 5] = ["Name", "Region", "Size", "Storage", "Profiles"];

// The Storage row is a choice, not text: it is picked in a list, and digits set a new volume's size.
pub const STORAGE: usize = 3;
pub const PROFILES: usize = 4;

// What the first `new:` choice offers, and the least a volume is, in GB (Vultr says the limits
// of a kind, and the most); and the most digits a size is typed with, so that it is always a number.
// The new-volume form shares them.
pub(super) const FIRST_GB: &str = "40";
pub(super) const LEAST_GB: u32 = 10;
pub(super) const MOST_DIGITS: usize = 9;

/// What the Storage row holds: no volume, a new one of a kind, or one of the free volumes.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Storage {
    #[default]
    Off,
    New(VolumeKind),
    /// An index into the free volumes the form was opened with.
    Existing(usize),
}

#[derive(Default)]
pub struct NewServer {
    pub values: [String; 3],
    pub focus: usize,
    /// Why the last Enter was refused, until the next key.
    pub error: Option<String>,
    // The fields the person has changed since the form was filled, by typing or by picking.
    pub edited: [bool; 3],
    // What Region and Size were filled with.
    defaults: Option<Defaults>,
    // The description of the settings' network, which the list of regions is held against.
    network: Option<String>,
    // The regions no server can be made in, and why, as the last list read said.
    warnings: BTreeMap<String, String>,
    // The volumes no server holds, as Home listed them when the form opened.
    free: Vec<VolumeRow>,
    storage: Storage,
    // The profiles chosen in the list besides `base`; none until it is used.
    pub profiles: Option<Vec<Profile>>,
    // The size, in GB, of a new volume: what is typed, kept when its kind changes.
    gb: String,
}

impl NewServer {
    /// Region and Size start as the settings' defaults, when they are known; `free` are the
    /// volumes no server holds, of which the Storage row offers those of the chosen region.
    pub fn new(
        defaults: Option<Defaults>,
        network: Option<String>,
        free: Vec<VolumeRow>,
    ) -> NewServer {
        let values = match &defaults {
            Some(set) => [String::new(), set.region.to_string(), set.size.to_string()],
            None => Default::default(),
        };
        NewServer {
            values,
            defaults,
            network,
            free,
            gb: FIRST_GB.to_owned(),
            ..NewServer::default()
        }
    }

    /// Keeps what a read of Vultr's regions said of each.
    pub fn heard(&mut self, regions: &[Listed]) {
        self.warnings = (regions.iter())
            .filter_map(|region| Some((region.id.clone(), region.warning.clone()?)))
            .collect();
    }

    /// Why no server can be made in the region as the form stands.
    pub fn warning(&self) -> Option<&str> {
        self.warnings.get(&self.region()?).map(String::as_str)
    }

    // The region the server will be made in: the one typed, else the settings' default.
    fn region(&self) -> Option<String> {
        Some(self.values[1].clone())
            .filter(|typed| !typed.is_empty())
            .or_else(|| self.default_of(1))
    }

    // The choice as it stands: a free volume of another region than the one now typed is not
    // offered, so the row is off again.
    fn storage(&self) -> Storage {
        match self.storage {
            Storage::Existing(i) if self.region().as_deref() != Some(&self.free[i].region) => {
                Storage::Off
            }
            chosen => chosen,
        }
    }

    // Off, a new volume of each kind, then each free volume of the region.
    fn offered(&self) -> Vec<Storage> {
        let region = self.region();
        let here =
            (0..self.free.len()).filter(|i| region.as_deref() == Some(&self.free[*i].region));
        [
            Storage::Off,
            Storage::New(VolumeKind::Performance),
            Storage::New(VolumeKind::Standard),
        ]
        .into_iter()
        .chain(here.map(Storage::Existing))
        .collect()
    }

    /// The words of the Storage row.
    pub fn storage_shown(&self) -> String {
        self.words_of(self.storage())
    }

    fn words_of(&self, choice: Storage) -> String {
        match choice {
            Storage::Off => "off".to_owned(),
            Storage::New(kind) => {
                let gb = if self.gb.is_empty() { "_" } else { &self.gb };
                format!("new: {gb} GB {}", kind_word(kind))
            }
            Storage::Existing(i) => {
                let volume = &self.free[i];
                format!(
                    "use: {} ({} GB {})",
                    volume.name,
                    volume.size_gb,
                    kind_word(volume.kind)
                )
            }
        }
    }

    /// Whether the Storage row is in focus with a new volume chosen, where digits are its size.
    pub fn sizing(&self) -> bool {
        self.focus == STORAGE && matches!(self.storage(), Storage::New(_))
    }

    /// Whether `key` opens the list of the row in focus: Space on Storage or Profiles.
    pub fn opens_list(&self, key: &KeyEvent) -> bool {
        let plain = !key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        matches!(self.focus, STORAGE | PROFILES) && plain && key.code == KeyCode::Char(' ')
    }

    /// The words of the Profiles row.
    pub fn profiles_shown(&self) -> String {
        profiles_words(self.profiles.as_deref().unwrap_or_default())
    }

    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.error = None;
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        match key.code {
            KeyCode::Tab | KeyCode::Down => self.focus = (self.focus + 1) % LABELS.len(),
            KeyCode::BackTab | KeyCode::Up => {
                self.focus = (self.focus + LABELS.len() - 1) % LABELS.len();
            }
            // The Profiles row is a choice made in the list; nothing is typed into it.
            KeyCode::Backspace | KeyCode::Char(_) if self.focus == PROFILES => {}
            KeyCode::Backspace if self.focus == STORAGE => {
                if self.sizing() {
                    self.gb.pop();
                }
            }
            KeyCode::Char(c) if self.focus == STORAGE => {
                if self.sizing() && c.is_ascii_digit() && !held && self.gb.len() < MOST_DIGITS {
                    self.gb.push(c);
                }
            }
            KeyCode::Backspace => {
                self.values[self.focus].pop();
                self.edited[self.focus] = true;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Char(' ') if matches!(self.focus, 1 | 2) && !held => return self.list(),
            KeyCode::Char(c) if !held && !c.is_control() => {
                self.values[self.focus].push(c);
                self.edited[self.focus] = true;
            }
            _ => {}
        }
        Step::Stay
    }

    // Vultr's list for the field in focus. The sizes are those of the region as the field stands,
    // else the settings' region.
    fn list(&mut self) -> Step {
        match self.focus {
            1 => Step::List(Wanted::Regions {
                network: self.network.clone(),
            }),
            2 => {
                let region = self.region();
                match region {
                    Some(region) => Step::List(Wanted::Sizes { region }),
                    None => {
                        self.error = Some("Give a region first: the sizes depend on it".to_owned());
                        Step::Stay
                    }
                }
            }
            _ => Step::Stay,
        }
    }

    /// What the settings default a field to, when they are known.
    pub fn default_of(&self, field: usize) -> Option<String> {
        let set = self.defaults.as_ref()?;
        match field {
            1 => Some(set.region.to_string()),
            2 => Some(set.size.to_string()),
            _ => None,
        }
    }

    // The first field the types refuse is named, in the order of the form, and given the focus.
    fn submit(&mut self) -> Step {
        let [name, region, size] = &self.values;
        // A field the person left as it was filled goes on as no value: the engine takes the
        // server's own or the settings' default. One they edited goes on as typed, so the engine
        // can refuse a value that is not the server's.
        let word = |value: &String, edited: bool| {
            if value.is_empty() {
                return Ok(None);
            }
            VendorWord::try_from(value.clone()).map(|word| edited.then_some(word))
        };
        let [_, edited_region, edited_size] = self.edited;
        let made = ServerName::try_from(name.clone())
            .map_err(|_| {
                (
                    0,
                    "Server name: lowercase letters, digits, dashes; a letter first, 31 at most"
                        .to_owned(),
                )
            })
            .and_then(|name| {
                let region = word(region, edited_region).map_err(|why| (1, why))?;
                let size = word(size, edited_size).map_err(|why| (2, why))?;
                let storage = self.chosen().map_err(|why| (STORAGE, why))?;
                Ok(Action::New {
                    name,
                    region,
                    size,
                    storage,
                    profiles: self.profiles.clone(),
                    packages: None,
                })
            });
        match made {
            Ok(action) => Step::PlanServer(action),
            Err((focus, why)) => {
                self.focus = focus;
                self.error = Some(why);
                Step::Stay
            }
        }
    }

    // What the Storage row asks the engine for. A size under the least Vultr takes is refused
    // here; its other limits (the most, for one) are said by Vultr when the plan is made.
    fn chosen(&self) -> Result<Option<StorageChoice>, String> {
        match self.storage() {
            Storage::Off => Ok(None),
            Storage::New(kind) => match self.gb.parse::<u32>() {
                Ok(size_gb) if size_gb >= LEAST_GB => {
                    Ok(Some(StorageChoice::New { size_gb, kind }))
                }
                _ => Err(format!("Storage: a new volume is {LEAST_GB} GB or more")),
            },
            Storage::Existing(i) => VolumeName::try_from(self.free[i].name.clone())
                .map(|name| Some(StorageChoice::Existing(name)))
                .map_err(|why| format!("Storage: {why}")),
        }
    }
}

// The Storage row's list: off, a new volume of each kind, then each free volume of the region.
impl Choice for NewServer {
    fn list_header(&self) -> String {
        right_aligned(" drydock ─ storage", "new server")
    }

    fn list_note(&self) -> &'static str {
        "Enter chooses the storage; a new volume's size is typed on its row."
    }

    fn choices(&self) -> Vec<String> {
        (self.offered().into_iter())
            .map(|c| self.words_of(c))
            .collect()
    }

    fn choice_at(&self) -> usize {
        let now = self.storage();
        self.offered().iter().position(|c| *c == now).unwrap_or(0)
    }

    fn choose(&mut self, at: usize) {
        self.storage = self.offered()[at];
    }
}
