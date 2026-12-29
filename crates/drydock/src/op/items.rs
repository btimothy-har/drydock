//! The calls the 1Password store makes: the vault's own items read in a batch (a list, the
//! items the list names, the files of some of them) and one item written per call. The rules
//! of the real `op` live here: a file's content goes through `Cmd::input_file` and never
//! through standard input, which `op item edit` reads as a template and wipes the fields it
//! does not name; a Server item takes `URL=`, not `--url`; a new text field is `name[text]=`.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, INPUT_FILE, Program, Secret};
use serde_json::Value;

use super::{OpClient, not_there, succeeded};
use crate::private::random_chars;

/// The tag of every item drydock makes, which tells them from the rest of the vault.
pub const TAG: &str = "drydock";

/// Whether an item as `op item list` prints it carries `TAG`.
pub fn is_tagged(listed: &Value) -> bool {
    listed["tags"]
        .as_array()
        .is_some_and(|tags| tags.iter().any(|tag| tag == TAG))
}

/// The name of the attachment that holds a server's state.
pub const STATE_FIELD: &str = "state";

/// One change to the fields of an item.
pub enum Assign<'a> {
    Text {
        section: &'a str,
        label: &'a str,
        value: &'a str,
    },
    Delete {
        section: &'a str,
        label: &'a str,
    },
    /// The built-in URL of a Server item.
    Url(&'a str),
}

impl Assign<'_> {
    fn arg(&self) -> String {
        match self {
            Assign::Text {
                section,
                label,
                value,
            } => format!("{section}.{label}[text]={value}"),
            Assign::Delete { section, label } => format!("{section}.{label}[delete]"),
            Assign::Url(url) => format!("URL={url}"),
        }
    }
}

/// The id of the item that `op item create` printed.
pub(super) fn made_id(printed: &[u8]) -> Result<String> {
    serde_json::from_slice::<Value>(printed)
        .ok()
        .and_then(|made| made["id"].as_str().map(str::to_owned))
        .ok_or_else(|| Error::failure("op item create did not print the item it made"))
}

fn not_items() -> Error {
    Error::failure("op item get did not print items")
}

// `op item get -` prints one JSON object per item, or an array when it is given one.
fn values_of(stdout: &[u8]) -> Result<Vec<Value>> {
    let mut items = Vec::new();
    for value in serde_json::Deserializer::from_slice(stdout).into_iter::<Value>() {
        match value.map_err(|_| not_items())? {
            Value::Array(list) => items.extend(list),
            item => items.push(item),
        }
    }
    Ok(items)
}

impl OpClient {
    /// The vault's items as `op item list` gives them (id, title, category, tags: never a
    /// value). None when the vault is not there yet, which is the first start.
    pub fn list_own_items(&self) -> Result<Vec<Value>> {
        let args = ["item", "list", "--vault", self.vault(), "--format", "json"];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&succeeded(&args, out)?.stdout)
            .map_err(|_| Error::failure("op item list did not print a list of items"))
    }

    /// The items `listed` names, with every field's value: one call for all of them.
    pub fn get_own_items(&self, listed: &[Value]) -> Result<Vec<Value>> {
        let args = ["item", "get", "-", "--format", "json", "--reveal"];
        let list = serde_json::to_vec(listed)?;
        let cmd = || Ok(Cmd::new(Program::Op).args(args).stdin_bytes(list.clone()));
        let out = self.call_with(&cmd, &mut |_| {})?;
        values_of(&succeeded(&args, out)?.stdout)
    }

    /// The state attachment of each item in `ids`, in that order, byte for byte: one
    /// `op inject` call over a template of references. The template holds only ids, and a
    /// marker line with a value made for the call before each reference: `op inject` drops
    /// control bytes, so a byte that JSON text cannot hold is no separator. A file that holds
    /// the value is refused, not cut short.
    pub fn read_state_files(&self, ids: &[&str]) -> Result<Vec<Vec<u8>>> {
        let vault = self.vault();
        let nonce = random_chars(32)?;
        let template: String = ids
            .iter()
            .enumerate()
            .map(|(n, id)| {
                format!(
                    "{}{{{{ op://{vault}/{id}/{STATE_FIELD} }}}}\n",
                    marker(n, &nonce)
                )
            })
            .collect();
        let args = ["inject"];
        let cmd = || {
            Ok(Cmd::new(Program::Op)
                .args(args)
                .stdin_bytes(template.clone().into_bytes()))
        };
        let out = self.call_with(&cmd, &mut |_| {})?;
        let printed = succeeded(&args, out)?.stdout;
        split_files(&printed, &nonce, ids.len())
            .ok_or_else(|| Error::failure("op inject did not print the files asked for"))
    }

    /// Makes an item of `category` titled `title`, tagged `TAG`, with the fields
    /// `assignments` change, and returns its id. `state`, when there is one, is attached as
    /// `STATE_FIELD`.
    pub fn create_own_item(
        &self,
        category: &str,
        title: &str,
        assignments: &[Assign],
        state: Option<&Secret>,
    ) -> Result<String> {
        let args = [
            "item",
            "create",
            "--category",
            category,
            "--title",
            title,
            "--vault",
            self.vault(),
            "--tags",
            TAG,
            "--format",
            "json",
        ];
        let printed = self.write_item(&args, assignments, state)?;
        made_id(&printed)
    }

    /// Changes the item with the id `id` as `assignments` say, and replaces its attachment
    /// `STATE_FIELD` when `state` is given. An id, never a title: a title may be an item the
    /// owner made.
    pub fn edit_own_item(
        &self,
        id: &str,
        assignments: &[Assign],
        state: Option<&Secret>,
    ) -> Result<()> {
        let args = ["item", "edit", id, "--vault", self.vault()];
        self.write_item(&args, assignments, state).map(drop)
    }

    // What the call printed.
    fn write_item(
        &self,
        args: &[&str],
        assignments: &[Assign],
        state: Option<&Secret>,
    ) -> Result<Vec<u8>> {
        let attach = format!("{STATE_FIELD}[file]={INPUT_FILE}");
        let cmd = || {
            let cmd = Cmd::new(Program::Op)
                .args(args)
                .args(assignments.iter().map(Assign::arg));
            Ok(match state {
                Some(state) => cmd.arg(&attach).input_file(state),
                None => cmd,
            })
        };
        let out = self.call_with(&cmd, &mut |_| {})?;
        succeeded(args, out).map(|out| out.stdout)
    }

    /// Removes the item with the id `id`; one that is not there is as good as removed.
    pub fn remove_own_item(&self, id: &str) -> Result<()> {
        let args = ["item", "delete", id, "--vault", self.vault()];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(());
        }
        succeeded(&args, out).map(drop)
    }
}

// The files of what `op inject` printed for a template of `count` files: each follows its
// marker line and ends before the newline the template put after its reference. A file that
// holds the call's random value could be mistaken for a marker, so it is refused.
fn split_files(printed: &[u8], nonce: &str, count: usize) -> Option<Vec<Vec<u8>>> {
    let mut files: Vec<Vec<u8>> = Vec::new();
    for line in printed.split_inclusive(|b| *b == b'\n') {
        if line == marker(files.len(), nonce).as_bytes() {
            files.push(Vec::new());
        } else if line
            .windows(nonce.len())
            .any(|part| part == nonce.as_bytes())
        {
            return None;
        } else {
            files.last_mut()?.extend_from_slice(line);
        }
    }
    let files: Vec<Vec<u8>> = files
        .into_iter()
        .map(|file| file.strip_suffix(b"\n").map(<[u8]>::to_vec))
        .collect::<Option<_>>()?;
    (files.len() == count).then_some(files)
}

// The line before the n-th file, with a newline: printable, so `op inject` leaves it as it is.
fn marker(n: usize, nonce: &str) -> String {
    format!("drydock-state {n} {nonce}\n")
}
