//! The OpenTofu recipe the binary carries, its name and its unpacking.

use std::fs;
use std::os::unix::fs::PermissionsExt;
use std::path::Path;

use drydock::private::PrivateDir;
use drydock::recipe::{self, RecipeHash};
use drydock::workdir::Workdir;

const RECIPE_FILES: [&str; 10] = [
    ".terraform.lock.hcl",
    "apps.tf",
    "cloud-init.yaml.tftpl",
    "main.tf",
    "outputs.tf",
    "pins.json",
    "public.tf",
    "services.tf",
    "variables.tf",
    "versions.tf",
];

const VOLUME_RECIPE_FILES: [&str; 6] = [
    ".terraform.lock.hcl",
    "main.tf",
    "outputs.tf",
    "pins.json",
    "variables.tf",
    "versions.tf",
];

fn recipe_folder(name: &str) -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .join(name)
}

type Embedded = &'static [(&'static str, &'static [u8])];

#[test]
fn each_embedded_recipe_is_the_recipe_files_of_its_folder_byte_for_byte_and_nothing_else() {
    let rows: [(&str, &str, Embedded, &[&str]); 2] = [
        ("the server's", "recipe", recipe::files(), &RECIPE_FILES),
        (
            "the volume's",
            "recipe-volume",
            recipe::volume_files(),
            &VOLUME_RECIPE_FILES,
        ),
    ];

    for (case, folder, embedded, expected) in rows {
        let names: Vec<&str> = embedded.iter().map(|(name, _)| *name).collect();
        assert_eq!(names, expected, "{case}");
        for (name, bytes) in embedded {
            assert_eq!(
                fs::read(recipe_folder(folder).join(name)).unwrap(),
                *bytes,
                "{case} {name}"
            );
        }
        let left_out: Vec<String> = fs::read_dir(recipe_folder(folder))
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|name| name.ends_with(".tf") || name.ends_with(".tftpl"))
            .filter(|name| !names.contains(&name.as_str()))
            .collect();
        assert_eq!(left_out, Vec::<String>::new(), "{case}");
    }
}

#[test]
fn the_hash_of_a_recipe_changes_with_any_name_or_byte_and_with_where_a_file_ends() {
    type Files<'a> = Vec<(&'a str, &'a [u8])>;
    let base: Files = vec![("a.tf", b"one"), ("b.tf", b"two")];
    let rows: [(&str, Files, Files); 5] = [
        (
            "a changed byte",
            base.clone(),
            vec![("a.tf", b"onE"), ("b.tf", b"two")],
        ),
        (
            "a file under another name",
            base.clone(),
            vec![("c.tf", b"one"), ("b.tf", b"two")],
        ),
        ("a file less", base.clone(), vec![("a.tf", b"one")]),
        (
            "a name run into the content",
            base.clone(),
            vec![("a.t", b"fone"), ("b.tf", b"two")],
        ),
        (
            "a file run into the one before it",
            vec![("a.tf", b"x"), ("b.tf", b"y")],
            vec![("a.tf", b"xb.tf\0y")],
        ),
    ];

    for (case, left, right) in rows {
        assert_ne!(RecipeHash::of(&left), RecipeHash::of(&right), "{case}");
    }
    assert_eq!(RecipeHash::of(&base), RecipeHash::of(&base.clone()));
}

#[test]
fn the_recipe_is_unpacked_private_into_the_folder_of_its_hash_and_unpacking_again_restores_it() {
    let scratch = PrivateDir::new("drydock-recipe-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));

    let lock = workdir.lock().unwrap();

    let folder = workdir.unpack_recipe(&lock).unwrap();
    fs::write(folder.join("main.tf"), "changed by hand").unwrap();
    let again = workdir.unpack_recipe(&lock).unwrap();

    assert_eq!(
        folder,
        scratch.path(&format!(
            "state/recipe/{}",
            RecipeHash::of(recipe::files()).as_str()
        ))
    );
    assert_eq!(again, folder);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&folder), 0o700);
    assert_eq!(mode(folder.parent().unwrap()), 0o700);
    for (name, bytes) in recipe::files() {
        assert_eq!(&fs::read(folder.join(name)).unwrap(), bytes, "{name}");
        assert_eq!(mode(&folder.join(name)), 0o600, "{name}");
    }
}

#[test]
fn the_volume_recipe_is_unpacked_private_into_the_folder_of_its_own_hash_beside_the_servers() {
    let scratch = PrivateDir::new("drydock-recipe-test").unwrap();
    let workdir = Workdir::new(scratch.path("state"));
    let lock = workdir.lock().unwrap();

    let server = workdir.unpack_recipe(&lock).unwrap();
    let volume = workdir.unpack_volume_recipe(&lock).unwrap();

    assert_eq!(
        volume,
        scratch.path(&format!(
            "state/recipe/{}",
            RecipeHash::of(recipe::volume_files()).as_str()
        ))
    );
    assert_ne!(volume, server);
    let mode = |path: &Path| fs::metadata(path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode(&volume), 0o700);
    for (name, bytes) in recipe::volume_files() {
        assert_eq!(&fs::read(volume.join(name)).unwrap(), bytes, "{name}");
        assert_eq!(mode(&volume.join(name)), 0o600, "{name}");
    }
}

#[test]
fn the_embedded_recipe_holds_every_file_its_configuration_reads() {
    let names: Vec<&str> = recipe::files().iter().map(|(name, _)| *name).collect();
    let mut reads = Vec::new();
    for (reader, bytes) in recipe::files()
        .iter()
        .filter(|(name, _)| name.ends_with(".tf"))
    {
        for piece in String::from_utf8_lossy(bytes)
            .split("${path.module}/")
            .skip(1)
        {
            reads.push((*reader, piece.split('"').next().unwrap().to_owned()));
        }
    }

    assert!(!reads.is_empty());
    for (reader, file) in reads {
        assert!(names.contains(&file.as_str()), "{reader} reads {file}");
    }
}

#[test]
fn a_recipe_hash_is_64_lower_case_hex_digits_and_names_a_folder_of_the_state_folder() {
    let hash = "0123456789abcdef".repeat(4);

    let parsed = RecipeHash::parse(&hash).unwrap();

    assert_eq!(
        Workdir::new("state").recipe_dir(&parsed),
        Path::new(&format!("state/recipe/{hash}"))
    );
    for (case, text) in [
        ("a path", "../../etc".to_owned()),
        ("too short", hash[1..].to_owned()),
        ("too long", format!("{hash}0")),
        ("upper case", hash.to_uppercase()),
        ("not hex", "g".repeat(64)),
        ("empty", String::new()),
    ] {
        assert!(RecipeHash::parse(&text).is_err(), "{case}");
    }
}
