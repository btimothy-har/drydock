//! The calls the 1Password store makes: the vault's items read in a batch (a list, the items
//! the list names, the files of some of them) and one item written per call. Never a secret
//! in an argument: a file's content goes through `Cmd::input_file`, and nothing is ever
//! piped into `op item edit`, which reads standard input as a template and wipes the fields
//! it does not name.

use drydock_core::error::{Error, Result};
use drydock_core::process::{Cmd, INPUT_FILE, Program, Secret};
use serde_json::Value;

use super::{OpClient, not_there, succeeded};

/// What `op inject` reads between the files it is asked for: a byte JSON text cannot hold.
const SEPARATOR: char = '\u{1e}';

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
    pub fn list_items(&self) -> Result<Vec<Value>> {
        let args = ["item", "list", "--vault", self.vault(), "--format", "json"];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(Vec::new());
        }
        serde_json::from_slice(&succeeded(&args, out)?.stdout)
            .map_err(|_| Error::failure("op item list did not print a list of items"))
    }

    /// The items `listed` names, with every field's value: one call for all of them.
    pub fn get_items(&self, listed: &[Value]) -> Result<Vec<Value>> {
        let args = ["item", "get", "-", "--format", "json", "--reveal"];
        let list = serde_json::to_vec(listed)?;
        let cmd = || Ok(Cmd::new(Program::Op).args(args).stdin_bytes(list.clone()));
        let out = self.call_with(&cmd, &mut |_| {})?;
        values_of(&succeeded(&args, out)?.stdout)
    }

    /// The content of the file field `field` of each item in `ids`, in that order, byte for byte:
    /// one `op inject` call over a template of references. The template holds only ids.
    pub fn read_files(&self, ids: &[&str], field: &str) -> Result<Vec<Vec<u8>>> {
        let vault = self.vault();
        let template: String = ids
            .iter()
            .enumerate()
            .map(|(n, id)| format!("{SEPARATOR}{n}\n{{{{ op://{vault}/{id}/{field} }}}}\n"))
            .collect();
        let args = ["inject"];
        let cmd = || {
            Ok(Cmd::new(Program::Op)
                .args(args)
                .stdin_bytes(template.clone().into_bytes()))
        };
        let out = self.call_with(&cmd, &mut |_| {})?;
        let printed = succeeded(&args, out)?.stdout;
        split_files(&printed, ids.len())
            .ok_or_else(|| Error::failure("op inject did not print the files asked for"))
    }

    /// Makes an item of `category` titled `title` with the fields `assignments` name
    /// (`section.label[text]=value`), tagged `drydock`. `file`, when there is one, is attached
    /// as the field `state`.
    pub fn create_record(
        &self,
        category: &str,
        title: &str,
        assignments: &[String],
        file: Option<&dyn Fn() -> Secret>,
    ) -> Result<()> {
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
            "drydock",
        ];
        self.write_record(&args, assignments, file)
    }

    /// Changes the item titled `title`: sets the fields `assignments` name, deletes those
    /// that end in `[delete]`, and replaces the attachment `state` when `file` is given.
    pub fn edit_record(
        &self,
        title: &str,
        assignments: &[String],
        file: Option<&dyn Fn() -> Secret>,
    ) -> Result<()> {
        let args = ["item", "edit", title, "--vault", self.vault()];
        self.write_record(&args, assignments, file)
    }

    fn write_record(
        &self,
        args: &[&str],
        assignments: &[String],
        file: Option<&dyn Fn() -> Secret>,
    ) -> Result<()> {
        let attach = format!("state[file]={INPUT_FILE}");
        let cmd = || {
            let cmd = Cmd::new(Program::Op).args(args).args(assignments);
            Ok(match file {
                Some(secret) => cmd.arg(&attach).input_file(secret()),
                None => cmd,
            })
        };
        let out = self.call_with(&cmd, &mut |_| {})?;
        succeeded(args, out).map(drop)
    }

    /// Removes the item titled `title`; one that is not there is as good as removed.
    pub fn remove_record(&self, title: &str) -> Result<()> {
        let args = ["item", "delete", title, "--vault", self.vault()];
        let out = self.call(&args, &mut |_| {})?;
        if out.status != 0 && not_there(&out.stderr) {
            return Ok(());
        }
        succeeded(&args, out).map(drop)
    }
}

// The pieces of what `op inject` printed for a template of `count` files: each follows its
// marker line and ends before the newline the template put after its reference.
fn split_files(printed: &[u8], count: usize) -> Option<Vec<Vec<u8>>> {
    let marker = |n: usize| format!("{SEPARATOR}{n}\n").into_bytes();
    let find = |from: usize, needle: &[u8]| {
        printed
            .get(from..)?
            .windows(needle.len())
            .position(|w| w == needle)
            .map(|at| from + at)
    };
    let mut files = Vec::with_capacity(count);
    let mut start = 0;
    for n in 0..count {
        let begins = find(start, &marker(n))? + marker(n).len();
        let ends = match n + 1 < count {
            true => find(begins, &marker(n + 1))?,
            false => printed.len(),
        };
        files.push(printed.get(begins..ends)?.strip_suffix(b"\n")?.to_vec());
        start = ends;
    }
    Some(files)
}
