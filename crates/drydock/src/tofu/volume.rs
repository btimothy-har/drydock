//! What the volume's recipe needs to make, attach, grow or remove one block-storage volume.

use drydock_core::error::Result;
use drydock_core::types::{VolumeKind, VolumeName};

use super::Inputs;
use crate::op::Item;

/// The type of the volume's one resource in its recipe.
pub const VOLUME_TYPE: &str = "vultr_block_storage";

/// The values of the description's variables. `attached_to` `None` states no opinion: the
/// volume stays attached where it is, or free.
pub struct Volume<'a> {
    pub name: &'a VolumeName,
    pub region: &'a str,
    pub size_gb: u32,
    pub kind: VolumeKind,
    pub attached_to: Option<&'a str>,
}

/// The kind in the one pair of words drydock shows and the recipe takes.
pub fn kind_word(kind: VolumeKind) -> &'static str {
    match kind {
        VolumeKind::Performance => "performance",
        VolumeKind::Standard => "standard",
    }
}

/// The kind `kind_word` names, as the recipe's `kind` output gives it back.
pub fn kind_of(word: &str) -> Option<VolumeKind> {
    [VolumeKind::Performance, VolumeKind::Standard]
        .into_iter()
        .find(|kind| kind_word(*kind) == word)
}

/// The variables as arguments and Vultr's key as an environment secret: the only credential the
/// volume's stack reads.
pub fn inputs<'a>(volume: &Volume, item: &'a Item) -> Result<Inputs<'a>> {
    let mut vars = vec![
        ("label", volume.name.to_string()),
        ("region", volume.region.to_owned()),
        ("size_gb", volume.size_gb.to_string()),
        ("kind", kind_word(volume.kind).to_owned()),
    ];
    if let Some(instance) = volume.attached_to {
        vars.push(("attached_to", instance.to_owned()));
    }
    Ok(Inputs {
        vars,
        secrets: vec![("VULTR_API_KEY", item.field("vultr api key")?)],
        rendered: Vec::new(),
    })
}
