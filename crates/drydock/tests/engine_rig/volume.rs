//! A volume's stack in the world: the stand-in `tofu` hands every call made in the volume recipe
//! to `tofu-volume`, which keeps the volume's state as OpenTofu would and leaves each call's
//! arguments in `volume-calls`. A plan keeps its action, the instance it attaches to and the size
//! it asks in its plan file; `show` reads them back with what the state holds. Vultr is what the
//! state says, but for the knobs.
//!
//! Knobs (`World::set`):
//! - `attached-at-vultr`: the instance Vultr lists the volume on at a refresh (empty: free);
//! - `size-at-vultr`: the size Vultr lists the volume with at a refresh;
//! - `vultr-lost-it`: Vultr no longer lists the volume at a refresh; a destroy's apply sets it, a
//!   create's removes it;
//! - `plan-action`: the action the plan finds for the volume (`replace`, `create`, `delete`,
//!   `no-op`) instead of its own;
//! - `attached-since-refresh`: the instance the plan finds the volume on, when the console
//!   attached it after the refresh;
//! - `plan-attaches-to`: the instance the plan attaches the volume to instead of the one asked;
//! - `plan-changes-size`: the plan also changes the volume's size;
//! - `size-since-refresh`: the size the plan finds the volume at, when the console grew it after
//!   the refresh;
//! - `plan-changes`: the plan also changes this attribute (`label`, `region`, `block_type`) from
//!   what Vultr lists to drydock's value;
//! - `vultr-makes-size`: the size Vultr gives the volume at an apply that makes or changes it,
//!   whatever was asked;
//! - `volume-apply-fails`: an apply fails and leaves the state as it was;
//! - `refresh-fails`: a refresh fails and writes no copy.

use std::collections::BTreeSet;

use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::Plan;
use drydock::model::{ServerFile, VolumeFile};
use drydock::store::{StateFile, VolumeRow, Want, Write};
use drydock_core::error::Error;
use drydock_core::types::{ServerName, VolumeKind, VolumeName};

use super::{World, half_made, made, orchard_name};

pub const TOFU_VOLUME: &str = r#"#!/bin/sh
d=${0%/*}
echo "$*" >>"$d/volume-calls"
state= out= copy= last= destroy= refresh= attach= ask= region= kind= label=
for a in "$@"; do case $a in
    -state=*) state=${a#-state=} ;; -out=*) out=${a#-out=} ;; -state-out=*) copy=${a#-state-out=} ;;
    -destroy) destroy=1 ;; -refresh-only) refresh=1 ;; -var=attached_to=*) attach=${a#-var=attached_to=} ;;
    -var=size_gb=*) ask=${a#-var=size_gb=} ;; -var=region=*) region=${a#-var=region=} ;; -var=kind=*) kind=${a#-var=kind=} ;; -var=label=*) label=${a#-var=label=} ;;
esac; last=$a; done
out_of() { sed -n "s/.*\"$1\":{\"value\":\"\{0,1\}\([^\",}]*\)\"\{0,1\}}.*/\1/p" "$state" 2>/dev/null; }
on=$(out_of attached_to); size=$(out_of size_gb)
[ -n "$(out_of region)" ] && region=$(out_of region)
[ -n "$(out_of kind)" ] && kind=$(out_of kind)
id=$(out_of id); mount=$(out_of mount_id)
# The plan file of a volume that is not made yet carries its name.
[ "$1" = apply ] && [ -z "$refresh$id" ] && label=$(cut -d ' ' -f 8 "$last")
[ -n "$id" ] || { [ "$label" = data ] && id=vol-1 mount=sgp-0123456789abcd || id=vol-$label mount=sgp-$label; }
n=$(sed -n 's/.*"serial":\([0-9]*\).*/\1/p' "$state" 2>/dev/null); n=$((${n:-0}+1))
line=$(sed -n 's/.*"lineage":"\([^"]*\)".*/\1/p' "$state" 2>/dev/null); line=${line:-volume-line}
# write <file> <attached to, or gone> <size>
write() {
    if [ "$2" = gone ]; then printf '{"serial":%s,"lineage":"%s","resources":[]}' "$n" "$line" >"$1"
    else printf '{"serial":%s,"lineage":"%s","outputs":{"id":{"value":"%s"},"mount_id":{"value":"%s"},"attached_to":{"value":"%s"},"size_gb":{"value":%s},"region":{"value":"%s"},"kind":{"value":"%s"}},"resources":[{"mode":"managed","type":"vultr_block_storage","name":"volume","instances":[{}]}]}' "$n" "$line" "$id" "$mount" "$2" "$3" "$region" "$kind" >"$1"; fi
}
case $1 in
plan)
    if [ -n "$destroy" ]; then act=delete; elif grep -q vultr_block_storage "$state" 2>/dev/null; then act=update; else act=create; fi
    [ -e "$d/plan-action" ] && act=$(cat "$d/plan-action")
    # `show` is given no state: the plan file carries what it held.
    echo "$act ${ask:-0} $region $kind ${size:-0} ${on:--} ${attach:--} $label" >"$out"
    # `plan -json` spells it `noop`; only `show -json` says `no-op`.
    [ "$act" = no-op ] && said=noop || said=$act
    echo "{\"type\":\"planned_change\",\"change\":{\"resource\":{\"addr\":\"vultr_block_storage.volume\"},\"action\":\"$said\"}}"
    echo '{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}' ;;
show)
    read -r act ask region kind size on to _ <"$last"
    [ "$on" = - ] && on=; [ "$to" = - ] && to=
    [ -e "$d/attached-since-refresh" ] && on=$(cat "$d/attached-since-refresh")
    [ -e "$d/size-since-refresh" ] && size=$(cat "$d/size-since-refresh")
    [ "$act" = delete ] || [ -n "$to" ] || to=$on
    [ -e "$d/plan-attaches-to" ] && to=$(cat "$d/plan-attaches-to")
    [ -e "$d/plan-changes-size" ] && ask=$((${size:-0}+40))
    label= relabel=; [ -e "$d/plan-changes" ] && a=$(cat "$d/plan-changes") && label="\"$a\":\"console\"," relabel="\"$a\":\"drydock\","
    actions="\"$act\""; [ "$act" = replace ] && actions='"delete","create"'
    echo "{\"resource_changes\":[{\"type\":\"vultr_block_storage\",\"change\":{\"actions\":[$actions],\"before\":{$label\"attached_to_instance\":\"$on\",\"size_gb\":${size:-0}},\"after\":{$relabel\"attached_to_instance\":\"$to\",\"size_gb\":$ask}}}]}" ;;
apply)
    if [ -n "$refresh" ]; then
        if [ -e "$d/refresh-fails" ]; then
            echo '{"type":"diagnostic","diagnostic":{"severity":"error","summary":"Vultr did not answer"}}'
            exit 1
        fi
        [ -e "$d/at-vultr.$id" ] && on=$(cat "$d/at-vultr.$id")
        [ -e "$d/attached-at-vultr" ] && on=$(cat "$d/attached-at-vultr")
        [ -e "$d/size-at-vultr" ] && size=$(cat "$d/size-at-vultr")
        # A refresh reads back only what the state holds, as OpenTofu's does.
        if [ -e "$d/vultr-lost-it" ] || ! grep -q vultr_block_storage "$state"; then write "$copy" gone
        else write "$copy" "$on" "$size"; fi
    else
        if [ -e "$d/volume-apply-fails" ]; then
            echo '{"type":"diagnostic","diagnostic":{"severity":"error","summary":"Vultr refused the change"}}'
            exit 1
        fi
        read -r act ask region kind _ _ to _ <"$last"
        [ "$to" = - ] && to=
        [ -e "$d/vultr-makes-size" ] && ask=$(cat "$d/vultr-makes-size")
        [ -s "$state" ] && cp "$state" "$state.backup"
        rm -f "$d/at-vultr.$id"; echo "${to:-$on}" >"$d/vultr.$id"; [ "$act" = delete ] && rm "$d/vultr.$id"
        if [ "$act" = delete ]; then write "$state" gone; touch "$d/vultr-lost-it"
        else write "$state" "${to:-$on}" "$ask"; rm -f "$d/vultr-lost-it"; fi
    fi
    echo '{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}' ;;
esac
exit 0
"#;

/// What one volume action did.
pub struct VolumeRan {
    pub plan: Plan,
    pub events: Vec<Event>,
    pub ending: Ending,
}

pub fn data() -> VolumeName {
    VolumeName::try_from("data".to_owned()).unwrap()
}

pub fn new_data(size_gb: u32) -> VolumeAction {
    new_named(data(), size_gb, VolumeKind::Performance)
}

pub fn new_named(name: VolumeName, size_gb: u32, kind: VolumeKind) -> VolumeAction {
    VolumeAction::New {
        name,
        size_gb,
        kind,
        region: None,
    }
}

pub fn attach_data_to(server: &str) -> VolumeAction {
    VolumeAction::Attach {
        name: data(),
        server: ServerName::try_from(server.to_owned()).unwrap(),
    }
}

pub fn grow_data(size_gb: u32) -> VolumeAction {
    VolumeAction::Grow {
        name: data(),
        size_gb,
    }
}

pub fn destroy_data() -> VolumeAction {
    VolumeAction::Destroy { name: data() }
}

/// A world whose server orchard was made on the instance `inst-orchard`, its store in memory.
pub fn with_orchard() -> World {
    orchard_on_its_instance(World::in_memory())
}

/// `world` once its server orchard was made on the instance `inst-orchard`.
pub fn orchard_on_its_instance(world: World) -> World {
    on_its_instance(made(world))
}

/// `with_orchard` for a server whose first run stopped after its install, so that `server new`
/// finishes it.
pub fn with_half_made_orchard() -> World {
    on_its_instance(half_made(World::in_memory()))
}

fn on_its_instance((world, record, lineage): (World, ServerFile, String)) -> World {
    let serial = world.row().unwrap().state_serial + 1;
    let state = format!(
        r#"{{"serial":{serial},"lineage":"{lineage}","outputs":{{"instance_id":{{"value":"inst-orchard"}}}},"resources":[{{"mode":"managed","type":"vultr_instance","name":"server","instances":[{{}}]}}]}}"#
    );
    world
        .store()
        .write(Write {
            server: orchard_name(),
            record,
            state: Some(StateFile::parse(state.into_bytes()).unwrap()),
        })
        .unwrap();
    world
}

/// orchard holding the volume `data`, ready to be destroyed; Vultr shows the volume free once the
/// machine is gone.
pub fn holding_data() -> World {
    holding_data_on(with_orchard())
}

/// `world`, the one of a server orchard on `inst-orchard`, once it holds the volume `data`.
pub fn holding_data_on(world: World) -> World {
    world.volume(&new_data(40)).unwrap();
    world.volume(&attach_data_to("orchard")).unwrap();
    world.set("attached-at-vultr", "");
    world.ready_to_destroy()
}

impl World {
    /// `action` from its plan to its end, or the error that refused it.
    pub fn volume(&self, action: &VolumeAction) -> Result<VolumeRan, Error> {
        let engine = self.engine();
        let plan = engine.plan_volume(action)?;
        let mut events = Vec::new();
        let ending = engine.run_volume(action, &plan, &mut |e| events.push(e), &|| false)?;
        Ok(VolumeRan {
            plan,
            events,
            ending,
        })
    }

    /// The store's row of the volume `data`, with its state.
    pub fn data_row(&self) -> Option<VolumeRow> {
        self.item_of(&data())
    }

    /// The store's row of the volume `name`, with its state.
    pub fn item_of(&self, name: &VolumeName) -> Option<VolumeRow> {
        let want = Want {
            states: BTreeSet::new(),
            volume_states: BTreeSet::from([name.clone()]),
        };
        self.store().load(&want).unwrap().volumes.remove(name)
    }

    /// How many applies the volume's stack had that change Vultr; a refresh is not one.
    pub fn volume_applies(&self) -> usize {
        self.recorded("volume-calls")
            .lines()
            .filter(|l| l.starts_with("apply -json"))
            .count()
    }

    /// Each call of the volume's stack so far: its command, with `-refresh-only`, `-destroy` and
    /// a `-var=attached_to=` it was given, in order.
    pub fn volume_calls(&self) -> Vec<String> {
        self.recorded("volume-calls")
            .lines()
            .map(|line| {
                let words: Vec<&str> = line.split(' ').collect();
                let marks = words[1..].iter().filter(|w| {
                    ["-refresh-only", "-destroy"].contains(w) || w.starts_with("-var=attached_to=")
                });
                std::iter::once(&words[0])
                    .chain(marks)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .collect()
    }
}

// The volume `data` as `storage new data <size_gb>` makes it: free, in the default region.
pub fn free_data(size_gb: u32) -> VolumeFile {
    VolumeFile {
        region: "sgp".to_owned().try_into().unwrap(),
        size_gb,
        kind: VolumeKind::Performance,
        mount_id: "sgp-0123456789abcd".to_owned().try_into().unwrap(),
        instance: None,
        server: None,
    }
}

pub fn data_on_orchard(size_gb: u32) -> VolumeFile {
    VolumeFile {
        instance: Some("inst-orchard".to_owned().try_into().unwrap()),
        server: Some(orchard_name()),
        ..free_data(size_gb)
    }
}

// `data` on an instance no server of drydock's has, as Vultr's console leaves it.
pub fn data_on_grove(size_gb: u32) -> VolumeFile {
    VolumeFile {
        instance: Some("inst-grove".to_owned().try_into().unwrap()),
        ..free_data(size_gb)
    }
}

// The worlds a test starts from, orchard made on `inst-orchard` in each.
pub fn no_volume(_: &World) {}

pub fn data_free(world: &World) {
    world.volume(&new_data(40)).unwrap();
}

pub fn data_attached(world: &World) {
    data_free(world);
    world.volume(&attach_data_to("orchard")).unwrap();
}

// `data` recorded on `instance` with no server's name: grown after the console attached it.
pub fn data_moved_to(world: &World, instance: &str) {
    data_free(world);
    world.set("attached-at-vultr", instance);
    world.volume(&grow_data(45)).unwrap();
    world.unset("attached-at-vultr");
}

pub fn data_moved_to_grove(world: &World) {
    data_moved_to(world, "inst-grove");
}

// `data` free, and a volume `logs` on orchard.
pub fn data_free_and_logs_on_orchard(world: &World) {
    let logs = VolumeName::try_from("logs".to_owned()).unwrap();
    world
        .volume(&VolumeAction::New {
            name: logs.clone(),
            size_gb: 10,
            kind: VolumeKind::Performance,
            region: None,
        })
        .unwrap();
    world
        .volume(&VolumeAction::Attach {
            name: logs,
            server: orchard_name(),
        })
        .unwrap();
    data_free(world);
}

// `data` free in 1Password, and gone from the newer state a run left in the folder.
pub fn data_lost_in_the_folder_alone(world: &World) {
    data_free(world);
    let row = world.data_row().unwrap();
    let lineage = row.state.unwrap().lineage().to_owned();
    let folder = world.work.join("volumes/data");
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(
        folder.join("terraform.tfstate"),
        format!(
            r#"{{"serial":{},"lineage":"{lineage}","resources":[]}}"#,
            row.state_serial + 1
        ),
    )
    .unwrap();
}

// `volume`, free in 1Password, attached to orchard in the newer state a run killed before its
// store left in the folder.
pub fn attached_in_the_folder_alone(world: &World, volume: &str) {
    let volume = VolumeName::try_from(volume.to_owned()).unwrap();
    let want = Want {
        states: BTreeSet::new(),
        volume_states: BTreeSet::from([volume.clone()]),
    };
    let row = world
        .store()
        .load(&want)
        .unwrap()
        .volumes
        .remove(&volume)
        .unwrap();
    let state = String::from_utf8(row.state.unwrap().bytes().to_vec())
        .unwrap()
        .replace(
            &format!("\"serial\":{}", row.state_serial),
            &format!("\"serial\":{}", row.state_serial + 1),
        )
        .replace(
            "\"attached_to\":{\"value\":\"\"}",
            "\"attached_to\":{\"value\":\"inst-orchard\"}",
        );
    let folder = world.work.join("volumes").join(volume.as_str());
    std::fs::create_dir_all(&folder).unwrap();
    std::fs::write(folder.join("terraform.tfstate"), state).unwrap();
}

pub fn data_attached_in_the_folder_alone(world: &World) {
    data_free(world);
    attached_in_the_folder_alone(world, "data");
}

// `data` free, and a volume `logs` that a killed attach left on orchard in its folder alone.
pub fn data_free_and_logs_on_orchard_in_the_folder_alone(world: &World) {
    world
        .volume(&VolumeAction::New {
            name: VolumeName::try_from("logs".to_owned()).unwrap(),
            size_gb: 10,
            kind: VolumeKind::Performance,
            region: None,
        })
        .unwrap();
    attached_in_the_folder_alone(world, "logs");
    data_free(world);
}
