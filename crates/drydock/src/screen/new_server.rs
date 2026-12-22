//! The new-server form.

use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use drydock_core::types::{ServerName, VendorWord};

use crate::engine::Action;
use crate::model::Defaults;

use super::{Step, Wanted};

pub const LABELS: [&str; 3] = ["Name", "Region", "Size"];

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
}

impl NewServer {
    /// Region and Size start as the settings' defaults, when they are known.
    pub fn new(defaults: Option<Defaults>) -> NewServer {
        let values = match &defaults {
            Some(set) => [String::new(), set.region.to_string(), set.size.to_string()],
            None => Default::default(),
        };
        NewServer {
            values,
            defaults,
            ..NewServer::default()
        }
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
            KeyCode::Backspace => {
                self.values[self.focus].pop();
                self.edited[self.focus] = true;
            }
            KeyCode::Enter => return self.submit(),
            KeyCode::Char('l') if key.modifiers.contains(KeyModifiers::CONTROL) => {
                return self.list();
            }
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
            1 => Step::List(Wanted::Regions),
            2 => {
                let region = Some(&self.values[1])
                    .filter(|typed| !typed.is_empty())
                    .cloned()
                    .or_else(|| self.default_of(1));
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
                Ok(Action::New {
                    name,
                    region,
                    size,
                    storage: None,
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
}
