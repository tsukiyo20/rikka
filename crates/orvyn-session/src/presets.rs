//! Presets are local shortcuts. Applying one announces the resulting layout,
//! never the names of other devices, keyboard permissions or relay permissions.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Preset {
    screens: BTreeSet<Id>,
    hidden: BTreeSet<Id>,
    pub(super) devices: BTreeMap<Id, Placement>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Placement {
    edge: Edge,
    pos: Option<(i32, i32)>,
    hidden: bool,
    outputs: BTreeSet<Id>,
    owners: BTreeMap<Id, Owner>,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Owner {
    remote: Id,
    on_peer: bool,
    elsewhere: bool,
}
fn ids(list: &[DisplayInfo]) -> BTreeSet<Id> {
    list.iter().map(|d| d.id.clone()).collect()
}
impl Hub {
    pub(super) fn workspace(&mut self, local: &Id, cmd: Command) -> Result<()> {
        let mut v = self.vault.clone();
        match cmd {
            Command::SetRelay(target) => {
                if target
                    .as_ref()
                    .is_some_and(|id| !v.trusted.contains_key(id))
                {
                    return Err("请先配对目标设备。".into());
                }
                v.relay_outputs = if target.is_some() {
                    ids(&self.local_displays)
                } else {
                    BTreeSet::new()
                };
                v.relay = target;
            }
            Command::SavePreset(name) => {
                let name = name.trim();
                if name.is_empty()
                    || name.chars().any(char::is_control)
                    || name.chars().count() > 48
                    || v.presets.len() >= 64
                    || v.presets.contains_key(name)
                {
                    return Err("请使用不重复的工作空间名称（1–48 个字符，最多 64 份）。".into());
                }
                let devices = v
                    .trusted
                    .iter()
                    .map(|(id, d)| {
                        let owners = v
                            .panels
                            .get(id)
                            .into_iter()
                            .flat_map(|p| &p.links)
                            .map(|l| {
                                (
                                    l.local.clone(),
                                    Owner {
                                        remote: l.remote.clone(),
                                        on_peer: l.on_peer,
                                        elsewhere: l.elsewhere,
                                    },
                                )
                            })
                            .collect();
                        (
                            id.clone(),
                            Placement {
                                edge: d.edge,
                                pos: d.pos,
                                hidden: d.hidden,
                                outputs: ids(&d.displays),
                                owners,
                            },
                        )
                    })
                    .collect();
                v.presets.insert(
                    name.into(),
                    Preset {
                        screens: ids(&self.local_displays),
                        hidden: v.local_hidden_displays.clone(),
                        devices,
                    },
                );
            }
            Command::DeletePreset(name) => {
                v.presets.remove(&name);
            }
            Command::ApplyPreset(name) => {
                let preset = v.presets.get(&name).ok_or("工作空间已删除。")?.clone();
                let changed = "设备或接线已变化，请核对后重新保存工作空间。";
                if self
                    .shares
                    .values()
                    .any(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                {
                    return Err("请先将控制权移回本机。".into());
                }
                if ids(&self.local_displays) != preset.screens
                    || preset.devices.len() != v.trusted.len()
                {
                    return Err(changed.into());
                }
                v.local_hidden_displays = preset.hidden;
                for (id, placement) in preset.devices {
                    let d = v.trusted.get_mut(&id).ok_or(changed)?;
                    if ids(&d.displays) != placement.outputs
                        || v.panels.get(&id).map_or(0, |p| p.links.len()) != placement.owners.len()
                    {
                        return Err(changed.into());
                    }
                    d.edge = placement.edge;
                    d.pos = placement.pos;
                    d.hidden = placement.hidden;
                    if let Some(plan) = v.panels.get_mut(&id) {
                        for link in &mut plan.links {
                            let owner = placement
                                .owners
                                .get(&link.local)
                                .filter(|o| o.remote == link.remote)
                                .ok_or(changed)?;
                            link.on_peer = owner.on_peer;
                            link.elsewhere = owner.elsewhere;
                        }
                        v.sync_placement(local, &id);
                    }
                }
            }
            _ => unreachable!(),
        }
        self.persist(v)
    }
}
