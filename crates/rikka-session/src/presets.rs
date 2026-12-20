//! Presets are local shortcuts. Applying one announces the resulting layout,
//! never the names of other devices, keyboard permissions or relay permissions.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Preset {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) windows: Vec<windows::Saved>,
    #[serde(default)]
    pub(super) slot: u8,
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
        let v = self.prepare_workspace(local, cmd)?;
        self.persist(v)
    }
    pub(super) fn prepare_workspace(&self, local: &Id, cmd: Command) -> Result<Vault> {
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
                        windows: vec![],
                        slot: 0,
                        screens: ids(&self.local_displays),
                        hidden: v.local_hidden_displays.clone(),
                        devices,
                    },
                );
            }
            Command::BindPreset(name, slot) => {
                if slot > 9
                    || (slot != 0 && v.presets.iter().any(|(n, p)| *n != name && p.slot == slot))
                {
                    return Err("快捷键已被其他工作空间使用。".into());
                }
                v.presets.get_mut(&name).ok_or("工作空间已删除。")?.slot = slot;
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
        Ok(v)
    }
}

impl Hub {
    pub(super) fn scenes(&self) -> BTreeMap<String, Scene> {
        if self.scene.is_some() || self.switch_job.is_some() {
            return BTreeMap::new();
        }
        self.vault
            .presets
            .iter()
            .filter_map(|(name, preset)| {
                let mut steps = vec![];
                if preset.screens != ids(&self.local_displays)
                    || preset.devices.len() != self.vault.trusted.len()
                {
                    return None;
                }
                for (id, placement) in &preset.devices {
                    let d = self.vault.trusted.get(id)?;
                    let links = self
                        .vault
                        .panels
                        .get(id)
                        .map_or(&[][..], |p| p.links.as_slice());
                    if placement.outputs != ids(&d.displays)
                        || placement.owners.len() != links.len()
                    {
                        return None;
                    }
                    for l in links {
                        let owner = placement.owners.get(&l.local)?;
                        if owner.remote != l.remote || owner.elsewhere != l.elsewhere {
                            return None;
                        }
                        if owner.on_peer == l.on_peer {
                            continue;
                        }
                        let a = self.live.get(id)?;
                        let p = self.vault.panels.get(id)?;
                        if l.elsewhere || a.state != State::Connected || !a.ddc.ready(p, l) {
                            return None;
                        }
                        steps.push(scenes::Step {
                            peer: id.clone(),
                            generation: a.generation,
                            version: p.version,
                            link: l.clone(),
                        });
                    }
                }
                // Acquire local screens before giving up a visible one.
                steps.sort_by_key(|s| (!s.link.on_peer, s.link.local.clone()));
                (!steps.is_empty()).then(|| {
                    (
                        name.clone(),
                        Scene {
                            name: name.clone(),
                            steps,
                        },
                    )
                })
            })
            .collect()
    }
}
