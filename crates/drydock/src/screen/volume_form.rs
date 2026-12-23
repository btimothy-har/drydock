//! The small forms of a volume's action. Each ends in the `VolumeAction` the `drydock storage`
//! command of that name takes.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::types::{VolumeKind, VolumeName};

use crate::engine::VolumeAction;

use super::draw::kind_word;
use super::new_server::{FIRST_GB, LEAST_GB, MOST_DIGITS};

pub enum Shape {
    New {
        name: String,
        gb: String,
        kind: VolumeKind,
        /// Where `storage new` makes it: the settings' default region, when known.
        region: Option<String>,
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
const SIZE: usize = 1;
const KIND: usize = 2;

impl VolumeForm {
    pub fn new_volume(region: Option<String>) -> VolumeForm {
        VolumeForm::of(Shape::New {
            name: String::new(),
            gb: FIRST_GB.to_owned(),
            kind: VolumeKind::Performance,
            region,
        })
    }

    fn of(shape: Shape) -> VolumeForm {
        VolumeForm {
            shape,
            focus: 0,
            error: None,
        }
    }

    pub fn header(&self) -> String {
        match &self.shape {
            Shape::New { .. } => " drydock ─ new volume".to_owned(),
        }
    }

    /// Each row's label and what it shows, the text in focus followed by `_`.
    pub fn fields(&self) -> Vec<(&'static str, String)> {
        let cursor = |field: usize| if self.focus == field { "_" } else { "" };
        match &self.shape {
            Shape::New { name, gb, kind, .. } => vec![
                ("Name", format!("{name}{}", cursor(NAME))),
                ("Size", format!("{gb}{} GB", cursor(SIZE))),
                ("Kind", kind_word(*kind).to_owned()),
            ],
        }
    }

    /// The keys of the field in focus.
    pub fn bar(&self) -> &'static str {
        match (&self.shape, self.focus) {
            (Shape::New { .. }, SIZE) => {
                "Tab next field   0-9 size in GB   Enter review   Esc cancel"
            }
            (Shape::New { .. }, KIND) => {
                "Tab next field   Space/←/→ pick   Enter review   Esc cancel"
            }
            (Shape::New { .. }, _) => "Tab next field   Enter review   Esc cancel",
        }
    }

    /// What a key does to the form; the action when it was an Enter the form takes.
    pub fn key(&mut self, key: &KeyEvent) -> Option<VolumeAction> {
        self.error = None;
        let held = key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT);
        let fields = match self.shape {
            Shape::New { .. } => 3,
        };
        let pick = matches!(
            key.code,
            KeyCode::Right | KeyCode::Left | KeyCode::Char(' ')
        ) && !held;
        match (&mut self.shape, key.code) {
            (_, KeyCode::Enter) => return self.submit(),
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
            (Shape::New { name, .. }, KeyCode::Backspace) if self.focus == NAME => {
                name.pop();
            }
            (Shape::New { name, .. }, KeyCode::Char(c))
                if self.focus == NAME && !held && !c.is_control() =>
            {
                name.push(c);
            }
            _ => {}
        }
        None
    }

    // The first field the types refuse is named and given the focus.
    fn submit(&mut self) -> Option<VolumeAction> {
        let made = match &self.shape {
            Shape::New { name, gb, kind, .. } => VolumeName::try_from(name.clone())
                .map_err(|why| (NAME, format!("Name: {why}")))
                .and_then(|name| match gb.parse::<u32>() {
                    Ok(size_gb) if size_gb >= LEAST_GB => Ok(VolumeAction::New {
                        name,
                        size_gb,
                        kind: *kind,
                    }),
                    _ => Err((SIZE, format!("Size: a new volume is {LEAST_GB} GB or more"))),
                }),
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
