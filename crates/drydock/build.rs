//! Embeds the OpenTofu recipe: the top-level files of `../../recipe` that tofu reads (the
//! configuration, its templates, `pins.json` and the provider lock). Its tests, its checks and
//! its notes stay in the repository, not in the binary.

use std::env;
use std::fs;
use std::path::PathBuf;

fn is_recipe_file(name: &str) -> bool {
    name.ends_with(".tf")
        || name.ends_with(".tftpl")
        || name == "pins.json"
        || name == ".terraform.lock.hcl"
}

fn main() {
    let recipe = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap()).join("../../recipe");
    println!("cargo:rerun-if-changed={}", recipe.display());

    let mut names: Vec<String> = fs::read_dir(&recipe)
        .expect("the recipe folder is two folders above the crate")
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| is_recipe_file(name))
        .collect();
    names.sort();

    let mut source = String::from("const FILES: &[(&str, &[u8])] = &[\n");
    for name in &names {
        let path = recipe.join(name);
        println!("cargo:rerun-if-changed={}", path.display());
        source.push_str(&format!(
            "    ({name:?}, include_bytes!({:?})),\n",
            path.canonicalize().unwrap()
        ));
    }
    source.push_str("];\n");
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("recipe_files.rs"),
        source,
    )
    .unwrap();
}
