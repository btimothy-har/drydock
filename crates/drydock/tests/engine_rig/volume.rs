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
//! - `volume-apply-fails`: an apply fails and leaves the state as it was.

use std::collections::BTreeSet;

use drydock::engine::VolumeAction;
use drydock::engine::event::{Ending, Event};
use drydock::engine::plan::Plan;
use drydock::store::{StateFile, VolumeRow, Want, Write};
use drydock_core::error::Error;
use drydock_core::types::{ServerName, VolumeKind, VolumeName};

use super::{World, made, orchard_name};

pub const TOFU_VOLUME: &str = r#"#!/bin/sh
d=${0%/*}
echo "$*" >>"$d/volume-calls"
state= out= copy= last= destroy= refresh= attach= ask= region= kind=
for a in "$@"; do case $a in
    -state=*) state=${a#-state=} ;; -out=*) out=${a#-out=} ;; -state-out=*) copy=${a#-state-out=} ;;
    -destroy) destroy=1 ;; -refresh-only) refresh=1 ;; -var=attached_to=*) attach=${a#-var=attached_to=} ;;
    -var=size_gb=*) ask=${a#-var=size_gb=} ;; -var=region=*) region=${a#-var=region=} ;; -var=kind=*) kind=${a#-var=kind=} ;;
esac; last=$a; done
out_of() { sed -n "s/.*\"$1\":{\"value\":\"\{0,1\}\([^\",}]*\)\"\{0,1\}}.*/\1/p" "$state" 2>/dev/null; }
on=$(out_of attached_to); size=$(out_of size_gb)
[ -n "$(out_of region)" ] && region=$(out_of region)
[ -n "$(out_of kind)" ] && kind=$(out_of kind)
n=$(sed -n 's/.*"serial":\([0-9]*\).*/\1/p' "$state" 2>/dev/null); n=$((${n:-0}+1))
line=$(sed -n 's/.*"lineage":"\([^"]*\)".*/\1/p' "$state" 2>/dev/null); line=${line:-volume-line}
# write <file> <attached to, or gone> <size>
write() {
    if [ "$2" = gone ]; then printf '{"serial":%s,"lineage":"%s","resources":[]}' "$n" "$line" >"$1"
    else printf '{"serial":%s,"lineage":"%s","outputs":{"id":{"value":"vol-1"},"mount_id":{"value":"sgp-0123456789abcd"},"attached_to":{"value":"%s"},"size_gb":{"value":%s},"region":{"value":"%s"},"kind":{"value":"%s"}},"resources":[{"mode":"managed","type":"vultr_block_storage","name":"volume","instances":[{}]}]}' "$n" "$line" "$2" "$3" "$region" "$kind" >"$1"; fi
}
case $1 in
plan)
    if [ -n "$destroy" ]; then act=delete; elif grep -q vultr_block_storage "$state" 2>/dev/null; then act=update; else act=create; fi
    [ -e "$d/plan-action" ] && act=$(cat "$d/plan-action")
    # `show` is given no state: the plan file carries what it held.
    echo "$act ${ask:-0} $region $kind ${size:-0} ${on:--} ${attach:--}" >"$out"
    echo "{\"type\":\"planned_change\",\"change\":{\"resource\":{\"addr\":\"vultr_block_storage.volume\"},\"action\":\"$act\"}}"
    echo '{"type":"change_summary","changes":{"add":0,"change":1,"remove":0}}' ;;
show)
    read -r act ask region kind size on to <"$last"
    [ "$on" = - ] && on=; [ "$to" = - ] && to=
    [ -e "$d/attached-since-refresh" ] && on=$(cat "$d/attached-since-refresh")
    [ "$act" = delete ] || [ -n "$to" ] || to=$on
    [ -e "$d/plan-attaches-to" ] && to=$(cat "$d/plan-attaches-to")
    [ -e "$d/plan-changes-size" ] && ask=$((${size:-0}+40))
    actions="\"$act\""; [ "$act" = replace ] && actions='"delete","create"'
    echo "{\"resource_changes\":[{\"type\":\"vultr_block_storage\",\"change\":{\"actions\":[$actions],\"before\":{\"attached_to_instance\":\"$on\",\"size_gb\":${size:-0}},\"after\":{\"attached_to_instance\":\"$to\",\"size_gb\":$ask}}}]}" ;;
apply)
    if [ -n "$refresh" ]; then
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
        read -r act ask region kind _ _ to <"$last"
        [ "$to" = - ] && to=
        [ -s "$state" ] && cp "$state" "$state.backup"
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
    VolumeAction::New {
        name: data(),
        size_gb,
        kind: VolumeKind::Performance,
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
    let (world, record, lineage) = made(world);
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
        let want = Want {
            states: BTreeSet::new(),
            volume_states: BTreeSet::from([data()]),
        };
        self.store().load(&want).unwrap().volumes.remove(&data())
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
