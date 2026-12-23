//! Embeds what the binary carries: the OpenTofu recipes of a server (`../../recipe/server`) and of
//! a volume (`../../recipe/volume`), each the top-level files that tofu reads: the configuration,
//! the provider lock and, where it has them, its templates and `pins.json`; their tests, their checks and their notes
//! stay in the repository. And two trees, as `tree_walk` selects them: the server's
//! (`../../server`, with its links followed) and the toolchain's (`../../toolchain`).

use std::collections::BTreeSet;
use std::env;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

#[path = "src/release_input.rs"]
mod release_input;
#[path = "src/tree_walk.rs"]
mod tree_walk;

fn is_recipe_file(name: &str) -> bool {
    name.ends_with(".tf")
        || name.ends_with(".tftpl")
        || name == "pins.json"
        || name == ".terraform.lock.hcl"
}

fn main() {
    embed_recipe("recipe/server", "FILES", "recipe_files.rs");
    embed_recipe("recipe/volume", "VOLUME_FILES", "volume_files.rs");
    embed_tree("server", &tree_walk::LINKS, "server_tree_files.rs");
    embed_tree("toolchain", &[], "toolchain_tree_files.rs");
    embed_release();
}

// The hashes of the release's server programs, given by the build that releases drydock; a build
// from a clone gives none and installs the server by building its tree there.
fn embed_release() {
    let var = |name| {
        println!("cargo:rerun-if-env-changed={name}");
        env::var(name).ok()
    };
    let (x86_64, aarch64) = (
        var(release_input::X86_64_VAR),
        var(release_input::AARCH64_VAR),
    );
    let source = match release_input::parse(x86_64.as_deref(), aarch64.as_deref()) {
        Ok(Some((x86_64, aarch64))) => format!("Some(({x86_64:?}, {aarch64:?}))"),
        Ok(None) => "None".to_owned(),
        Err(e) => panic!("{e}"),
    };
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join("release_hashes.rs"),
        source,
    )
    .unwrap();
}

fn embed_recipe(folder: &str, constant: &str, out: &str) {
    let recipe = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../..")
        .join(folder);
    println!("cargo:rerun-if-changed={}", recipe.display());

    let mut names: Vec<String> = fs::read_dir(&recipe)
        .expect("the recipe folders are in `recipe/`, two folders above the crate")
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| is_recipe_file(name))
        .collect();
    names.sort();

    let mut source = format!("const {constant}: &[(&str, &[u8])] = &[\n");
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
        PathBuf::from(env::var("OUT_DIR").unwrap()).join(out),
        source,
    )
    .unwrap();
}

fn embed_tree(folder: &str, links: &[&str], out: &str) {
    let root = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap())
        .join("../..")
        .join(folder);
    let entries = tree_walk::walk(&root, links)
        .unwrap_or_else(|e| panic!("the {folder} tree, {}: {e}", root.display()));

    // A tree goes to a machine, readable by every account on it: a scratch file left in the
    // working copy, or a link that leaves it, must not ride along unseen. Sources with no git
    // (a tarball) have nothing to check against.
    let repository = root.join("..").canonicalize().unwrap();
    if repository.join(".git").exists() {
        let listed = Command::new("git")
            .arg("-C")
            .arg(&repository)
            .args(["ls-files", "-z"])
            .output()
            .unwrap_or_else(|e| panic!("git ls-files: {e}"));
        assert!(
            listed.status.success(),
            "git ls-files failed in {}",
            repository.display()
        );
        let stray = tree_walk::not_tracked(
            &entries,
            &repository,
            &String::from_utf8_lossy(&listed.stdout),
        );
        assert!(
            stray.is_empty(),
            "files of the {folder} tree that git does not track, or that lie outside the repository (git add them): {stray:?}"
        );
    }

    // A file added to a folder of the tree moves the folder's time, not a file's. A change of
    // only a file's mode moves no time Cargo watches: touch the file.
    let mut watched = BTreeSet::from([root]);
    let mut source = String::from("&[\n");
    for entry in &entries {
        watched.insert(entry.source.parent().unwrap().to_path_buf());
        watched.insert(entry.source.clone());
        source.push_str(&format!(
            "    File {{ path: {:?}, mode: {:#o}, bytes: include_bytes!({:?}) }},\n",
            entry.path, entry.mode, entry.source
        ));
    }
    source.push_str("]\n");
    for path in watched {
        println!("cargo:rerun-if-changed={}", path.display());
    }
    fs::write(
        PathBuf::from(env::var("OUT_DIR").unwrap()).join(out),
        source,
    )
    .unwrap();
}
