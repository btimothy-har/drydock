//! The two ends of a move of `/data`, as stand-ins: `drydock-server move` on the server, and
//! Vultr's list of volumes with its detach. Knobs (`World::set`):
//! - `data-needs`: how many bytes a volume needs for what `/data` holds (30 GB when none);
//! - `move-goes`: how a move that is started goes on, a line for each look at it: `offline`, or its
//!   stage, the bytes done and of how many, and why it gave up; the last line stays (`GOES_WELL`
//!   when none);
//! - `move-was`: the last move, as `<from> <its serial> <to> <its serial>`; `move-now`: what is left
//!   of its `move-goes`;
//! - `move-refused`: the server refuses the start with these words; `start-unheard`: the first start
//!   is taken, and its answer is lost; `old-in-use`: the old volume is still mounted somewhere;
//! - `knows-no-moves`: the server's program is an older one, until the next build;
//! - `not-back`: the JSON list of the containers that do not run again;
//! - `vultr.<id>` and `at-vultr.<id>`: the instance a volume is on, as its last apply left it, and
//!   as something else than OpenTofu left it since;
//! - `detach-fails`: Vultr refuses the detach; `detach-unheard`: it does it, and its answer is lost;
//!   `detach-does-nothing`: it says yes, and the volume stays where it is.
//!
//! Each start is a line of `move-starts`, and each detach the arguments of its call in `detaches`.

use drydock::engine::VolumeAction;
use drydock::model::{SeenVolume, VolumeFile};
use drydock_core::types::{VolumeKind, VolumeName};

use super::World;
use super::volume::{data, data_attached, new_named, with_orchard};

pub const GOES_WELL: &str = "preparing\nformatting\ncopying 10000000000 40000000000\nstopping\nlast-copy 40000000000 40000000000\ncomparing 20000000000 40000000000\nswitching\nstarting\nmoved\n";

pub const SERVER: &str = r#"#!/bin/sh
d=${0%/*}; asked=$1
unreachable() { echo "ssh: connect to host orchard port 22: Operation timed out" >&2; exit 255; }
[ -e "$d/server-offline" ] && unreachable
[ -e "$d/knows-no-moves" ] && { echo "usage: drydock-server" >&2; exit 2; }
case $asked in
*"move start"*)
    [ -e "$d/move-refused" ] && { cat "$d/move-refused" >&2; exit 1; }
    set -f; set -- $asked; shift $(($# - 4))
    echo "$*" >>"$d/move-starts"; echo "$*" >"$d/move-was"
    if [ -e "$d/move-goes" ]; then cp "$d/move-goes" "$d/move-now"; else cp "$d/move-goes-well" "$d/move-now"; fi
    [ -e "$d/start-unheard" ] && { rm "$d/start-unheard"; unreachable; }
    echo "move: started"; exit 0 ;;
esac
needs=$(cat "$d/data-needs" 2>/dev/null || echo 30000000000)
[ -e "$d/move-was" ] || { echo "{\"version\":1,\"step\":null,\"old_may_leave\":false,\"needs\":$needs}"; exit 0; }
line=$(sed -n 1p "$d/move-now")
[ "$(grep -c '' "$d/move-now")" -gt 1 ] && { sed 1d "$d/move-now" >"$d/move-next"; mv "$d/move-next" "$d/move-now"; }
[ "$line" = offline ] && unreachable
set -f; set -- $line; stage=$1; done=$2; of=$3; [ $# -gt 3 ] && shift 3 || set --; why=$*
[ -n "$done" ] && progress="{\"done\":$done,\"of\":$of}" || progress=null
[ -n "$why" ] && why="\"$why\"" || why=null
leave=false; [ "$stage" = moved ] && [ ! -e "$d/old-in-use" ] && leave=true
read -r from from_serial to to_serial <"$d/move-was"
echo "{\"version\":1,\"step\":{\"from\":{\"volume\":\"$from\",\"serial\":\"$from_serial\"},\"to\":{\"volume\":\"$to\",\"serial\":\"$to_serial\"},\"stage\":\"$stage\",\"not_back\":$(cat "$d/not-back" 2>/dev/null || echo '[]'),\"why\":$why},\"old_may_leave\":$leave,\"progress\":$progress,\"needs\":$needs}"
"#;

pub const VULTR: &str = r#"#!/bin/sh
d=${0%/*}
for a in "$@"; do url=$a; done
case $url in
*/detach)
    echo "$*" >>"$d/detaches"
    [ -e "$d/detach-fails" ] && exit 22
    id=${url%/detach}; id=${id##*/}
    [ -e "$d/detach-does-nothing" ] || : >"$d/at-vultr.$id"
    [ -e "$d/detach-unheard" ] && exit 28
    exit 0 ;;
esac
list=
for f in "$d"/vultr.*; do
    [ -e "$f" ] || continue
    id=${f##*/vultr.}; on=$(cat "$f"); [ -e "$d/at-vultr.$id" ] && on=$(cat "$d/at-vultr.$id")
    list="$list${list:+,}{\"id\":\"$id\",\"attached_to_instance\":\"$on\"}"
done
echo "{\"blocks\":[$list]}"
"#;

pub fn bigger() -> VolumeName {
    VolumeName::try_from("bigger".to_owned()).unwrap()
}

pub fn move_data() -> VolumeAction {
    VolumeAction::Move {
        name: data(),
        to: bigger(),
    }
}

/// orchard with the volume `data` at `/data`, and a new volume `bigger` of 80 GB, never used.
pub fn ready_to_move() -> World {
    ready_to_move_in(with_orchard())
}

/// `world`, the one of a server orchard on `inst-orchard`, with the same two volumes.
pub fn ready_to_move_in(world: World) -> World {
    data_attached(&world);
    world
        .volume(&new_named(bigger(), 80, VolumeKind::Performance))
        .unwrap();
    world.set("move-goes-well", GOES_WELL);
    world
}

/// The same once a move of `data` to `bigger` got as far as `goes` on the server, with both
/// volumes attached and recorded.
pub fn in_a_move(world: World, goes: &str) -> World {
    let world = ready_to_move_in(world);
    world.set("move-goes", goes);
    world.set("old-in-use", "");
    let engine = {
        let mut engine = world.engine();
        engine.update_window = std::time::Duration::ZERO;
        engine
    };
    let plan = engine.plan_volume(&move_data()).unwrap();
    // The person leaves once the server has begun.
    let begun = || !world.recorded("move-starts").is_empty();
    engine
        .run_volume(&move_data(), &plan, &mut |_| (), &begun)
        .unwrap();
    world.unset("old-in-use");
    world.set("move-now", goes);
    world
}

impl World {
    pub fn record_of(&self, name: &VolumeName) -> VolumeFile {
        self.item_of(name).unwrap().record
    }

    /// The volume that orchard's record names as its `/data`.
    pub fn at_data(&self) -> Option<SeenVolume> {
        self.row().unwrap().record.volume
    }
}
