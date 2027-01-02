//! The small forms of a volume's action: a new volume, the server a free one is attached to, and
//! the volume that a server's data moves to.
//! Each ends in the `VolumeAction` the `drydock storage` command of that name takes.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::types::{ServerName, VendorWord, VolumeKind, VolumeName};

use crate::engine::VolumeAction;

use super::draw::kind_word;
use super::new_server::{FIRST_GB, LEAST_GB, MOST_DIGITS};
use super::{Home, Step, VolumeRow};

pub enum Shape {
    New {
        name: String,
        gb: String,
        kind: VolumeKind,
        /// The region as typed, filled with the settings' default when that is known.
        region: String,
        /// That default, which is not asked for.
        default: Option<String>,
    },
    /// `servers` are those Home lists with no volume, never empty; `at` is the one shown.
    Attach {
        name: VolumeName,
        volume: VolumeRow,
        servers: Vec<ServerName>,
        at: usize,
    },
    /// The volume is any one Home lists; `gb` its new size as typed.
    Grow {
        name: VolumeName,
        volume: VolumeRow,
        gb: String,
    },
    /// The volume is one on a server Home lists; `targets` are those its data can go to, in the
    /// order they are offered, and `at` the one shown. None when there is none in its region.
    Move {
        name: VolumeName,
        volume: VolumeRow,
        targets: Vec<VolumeRow>,
        at: usize,
    },
}

pub struct VolumeForm {
    pub shape: Shape,
    pub focus: usize,
    /// Why the last Enter was refused, until the next key.
    pub error: Option<String>,
}

// The fields of a new volume, in the order of the form.
const NAME: usize = 0;
pub(super) const SIZE: usize = 1;
pub(super) const KIND: usize = 2;
const REGION: usize = 3;

impl Home {
    /// The volume row of `name`, when the mark is on a volume no server Home lists holds: a free
    /// one, or one whose record names a server or an instance Home does not know. Vultr is read
    /// again before a run acts on it.
    pub(super) fn unheld(&self, name: &VolumeName) -> Option<&VolumeRow> {
        let volume = self.volumes.iter().find(|v| v.name == name.as_str())?;
        let held = (volume.server.as_ref())
            .is_some_and(|server| self.servers.iter().any(|row| row.name == *server));
        (!held).then_some(volume)
    }

    /// The volume row of `name`, when it is on a server Home lists.
    pub(super) fn held(&self, name: &VolumeName) -> Option<&VolumeRow> {
        let volume = self.volumes.iter().find(|v| v.name == name.as_str())?;
        self.unheld(name).is_none().then_some(volume)
    }

    /// The volumes that what is on `volume` can be moved to: one that is on the same server
    /// already, since a move that was cut, then the free ones of its region, those that were on a
    /// server before last.
    pub(super) fn targets_of(&self, volume: &VolumeRow) -> Vec<VolumeRow> {
        let mut targets: Vec<VolumeRow> = (self.volumes.iter())
            .filter(|other| other.name != volume.name && other.region == volume.region)
            .filter(|other| other.server.is_none() || other.server == volume.server)
            .cloned()
            .collect();
        targets.sort_by_key(|other| (other.server.is_none(), other.was_on.is_some()));
        targets
    }

    /// The servers Home lists that hold no volume: those a volume can be attached to.
    pub(super) fn servers_without_volume(&self) -> Vec<ServerName> {
        (self.servers.iter())
            .filter(|row| {
                !self
                    .volumes
                    .iter()
                    .any(|v| v.server.as_ref() == Some(&row.name))
            })
            .filter_map(|row| ServerName::try_from(row.name.clone()).ok())
            .collect()
    }
}

impl VolumeForm {
    pub fn new_volume(default: Option<String>) -> VolumeForm {
        VolumeForm::of(Shape::New {
            name: String::new(),
            gb: FIRST_GB.to_owned(),
            kind: VolumeKind::Performance,
            region: default.clone().unwrap_or_default(),
            default,
        })
    }

    pub fn attach(name: VolumeName, volume: VolumeRow, servers: Vec<ServerName>) -> VolumeForm {
        VolumeForm::of(Shape::Attach {
            name,
            volume,
            servers,
            at: 0,
        })
    }

    pub fn grow(name: VolumeName, volume: VolumeRow) -> VolumeForm {
        VolumeForm::of(Shape::Grow {
            name,
            volume,
            gb: String::new(),
        })
    }

    pub fn move_to(name: VolumeName, volume: VolumeRow, targets: Vec<VolumeRow>) -> VolumeForm {
        VolumeForm::of(Shape::Move {
            name,
            volume,
            targets,
            at: 0,
        })
    }

    fn of(shape: Shape) -> VolumeForm {
        VolumeForm {
            shape,
            focus: 0,
            error: None,
        }
    }

    /// Each row's label and what it shows, the text in focus followed by `_`.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let cursor = |field: usize| if self.focus == field { "_" } else { "" };
        match &self.shape {
            Shape::New {
                name,
                gb,
                kind,
                region,
                ..
            } => vec![
                ("Name", format!("{name}{}", cursor(NAME))),
                ("Size", format!("{gb}{} GB", cursor(SIZE))),
                ("Kind", kind_word(*kind).to_owned()),
                ("Region", format!("{region}{}", cursor(REGION))),
            ],
            Shape::Attach {
                volume,
                servers,
                at,
                ..
            } => vec![
                ("Volume", described(volume, &volume.region)),
                ("Server", servers[*at].to_string()),
            ],
            Shape::Grow { volume, gb, .. } => {
                vec![
                    ("Volume", described(volume, &place(volume))),
                    ("New size", format!("{gb}_ GB")),
                ]
            }
            Shape::Move {
                volume,
                targets,
                at,
                ..
            } => vec![
                ("From", described(volume, &place(volume))),
                (
                    "To",
                    targets
                        .get(*at)
                        .map_or("none".to_owned(), |to| described(to, &place(to))),
                ),
            ],
        }
    }

    /// What a key does to the form: `Step::PlanVolume` for an Enter the form takes.
    pub fn key(&mut self, key: &KeyEvent) -> Step {
        self.error = None;
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let fields = match self.shape {
            Shape::New { .. } => 4,
            Shape::Attach { .. } | Shape::Grow { .. } | Shape::Move { .. } => 1,
        };
        let pick = matches!(
            key.code,
            KeyCode::Right | KeyCode::Left | KeyCode::Char(' ')
        ) && !held;
        let forward = key.code != KeyCode::Left;
        match (&mut self.shape, key.code) {
            (_, KeyCode::Enter) => return self.submit().map_or(Step::Stay, Step::PlanVolume),
            (_, KeyCode::Tab | KeyCode::Down) => self.focus = (self.focus + 1) % fields,
            (_, KeyCode::BackTab | KeyCode::Up) => self.focus = (self.focus + fields - 1) % fields,
            (Shape::New { kind, .. }, _) if self.focus == KIND && pick => {
                *kind = match kind {
                    VolumeKind::Performance => VolumeKind::Standard,
                    VolumeKind::Standard => VolumeKind::Performance,
                };
            }
            (Shape::New { gb, .. }, KeyCode::Backspace) if self.focus == SIZE => {
                gb.pop();
            }
            (Shape::New { gb, .. }, KeyCode::Char(c)) if self.focus == SIZE => {
                if c.is_ascii_digit() && !held && gb.len() < MOST_DIGITS {
                    gb.push(c);
                }
            }
            (Shape::Grow { gb, .. }, KeyCode::Backspace) => {
                gb.pop();
            }
            (Shape::Grow { gb, .. }, KeyCode::Char(c)) => {
                if c.is_ascii_digit() && !held && gb.len() < MOST_DIGITS {
                    gb.push(c);
                }
            }
            (Shape::New { region, .. }, KeyCode::Backspace) if self.focus == REGION => {
                region.pop();
            }
            (Shape::New { region, .. }, KeyCode::Char(c))
                if self.focus == REGION && !held && !c.is_control() =>
            {
                region.push(c);
            }
            (Shape::New { name, .. }, KeyCode::Backspace) if self.focus == NAME => {
                name.pop();
            }
            (Shape::New { name, .. }, KeyCode::Char(c))
                if self.focus == NAME && !held && !c.is_control() =>
            {
                name.push(c);
            }
            (Shape::Attach { servers, at, .. }, _) if pick => {
                let step = if forward { 1 } else { servers.len() - 1 };
                *at = (*at + step) % servers.len();
            }
            (Shape::Move { targets, at, .. }, _) if pick && !targets.is_empty() => {
                let step = if forward { 1 } else { targets.len() - 1 };
                *at = (*at + step) % targets.len();
            }
            _ => {}
        }
        Step::Stay
    }

    // The first field the types refuse is named and given the focus.
    fn submit(&mut self) -> Option<VolumeAction> {
        let made = match &self.shape {
            Shape::New {
                name,
                gb,
                kind,
                region,
                default,
            } => VolumeName::try_from(name.clone())
                .map_err(|why| (NAME, format!("Name: {why}")))
                .and_then(|name| match gb.parse::<u32>() {
                    Ok(size_gb) if size_gb >= LEAST_GB => Ok((name, size_gb)),
                    _ => Err((SIZE, format!("Size: a new volume is {LEAST_GB} GB or more"))),
                })
                .and_then(|(name, size_gb)| {
                    // The default, and a row left empty, go on as no region.
                    let asked = Some(region)
                        .filter(|typed| !typed.is_empty() && default.as_ref() != Some(*typed));
                    let region = asked
                        .map(|typed| VendorWord::try_from(typed.clone()))
                        .transpose()
                        .map_err(|why| (REGION, format!("Region: {why}")))?;
                    Ok(VolumeAction::New {
                        name,
                        size_gb,
                        kind: *kind,
                        region,
                    })
                }),
            Shape::Attach {
                name, servers, at, ..
            } => Ok(VolumeAction::Attach {
                name: name.clone(),
                server: servers[*at].clone(),
            }),
            Shape::Grow { name, gb, .. } => match gb.parse::<u32>() {
                Ok(size_gb) if size_gb > 0 => Ok(VolumeAction::Grow {
                    name: name.clone(),
                    size_gb,
                }),
                _ => Err((0, "New size: a whole number of GB".to_owned())),
            },
            // With no volume to go to, the page says so already.
            Shape::Move {
                name, targets, at, ..
            } => VolumeName::try_from(targets.get(*at)?.name.clone())
                .map(|to| VolumeAction::Move {
                    name: name.clone(),
                    to,
                })
                .map_err(|why| (0, format!("To: {why}"))),
        };
        match made {
            Ok(action) => Some(action),
            Err((focus, why)) => {
                self.focus = focus;
                self.error = Some(why);
                None
            }
        }
    }
}

fn place(volume: &VolumeRow) -> String {
    match (&volume.server, &volume.was_on) {
        (Some(server), _) => format!("on {server}"),
        (None, Some(server)) => format!("was on {server}"),
        (None, None) => "free".to_owned(),
    }
}

// A volume in the forms' words: `data1 (40 GB, performance, <place>)`.
fn described(volume: &VolumeRow, place: &str) -> String {
    format!(
        "{} ({} GB, {}, {place})",
        volume.name,
        volume.size_gb,
        kind_word(volume.kind)
    )
}
