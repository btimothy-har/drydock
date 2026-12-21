//! Where the engine has OpenTofu work: the state file in the server's folder, and the recipe
//! folder as its working directory, which holds nothing but the recipe.

mod common;
mod engine_rig;
mod support;

use engine_rig::{World, orchard};

#[test]
fn tofu_keeps_its_state_in_the_servers_folder_of_the_work_folder() {
    let world = World::in_memory();

    world.go(&|| false);

    let state = world.work.join("servers/orchard/terraform.tfstate");
    assert_eq!(
        world.tofu_states(),
        [state.display().to_string()].into(),
        "every plan and apply names that file"
    );
}

#[test]
fn tofu_runs_in_the_unpacked_recipe_folder() {
    let world = World::in_memory();

    world.engine().plan(&orchard()).unwrap();

    assert_eq!(
        world.tofu_cwds(),
        [world.recipe_dir().display().to_string()].into()
    );
}

#[test]
fn the_recipe_folder_holds_only_the_recipe_after_a_clean_run_and_after_a_failing_apply() {
    for (case, fails) in [("a clean run", false), ("a failing apply", true)] {
        let world = World::in_memory();
        if fails {
            world.set("apply-fails", "the vendor said no");
        }

        world.go(&|| false);

        let (found, recipe) = world.recipe_files();
        assert_eq!(found, recipe, "{case}");
    }
}
