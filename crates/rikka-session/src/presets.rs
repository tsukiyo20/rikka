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
    #[serde(default)]
    pub(super) pinned: bool,
    #[serde(default)]
    selected: bool,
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
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct Owner {
    remote: Id,
    on_peer: bool,
    elsewhere: bool,
}
fn ids(list: &[DisplayInfo]) -> BTreeSet<Id> {
    list.iter().map(|d| d.id.clone()).collect()
}
impl Hub {
    pub(super) fn workspace(
        &mut self,
        local: &Id,
        cmd: Command,
    ) -> std::result::Result<(), SessionNotice> {
        let revoke = cmd.restricts();
        let v = self.prepare_workspace(local, cmd)?;
        self.commit(v, revoke)
            .map_err(|_| SessionNotice::WorkspaceNotSaved)
    }
    pub(super) fn prepare_workspace(
        &self,
        local: &Id,
        cmd: Command,
    ) -> std::result::Result<Vault, SessionNotice> {
        let mut v = self.vault.clone();
        match cmd {
            Command::SetRelay(target) => {
                if target
                    .as_ref()
                    .is_some_and(|id| !v.trusted.contains_key(id))
                {
                    return Err(SessionNotice::PairTarget);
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
                    return Err(SessionNotice::InvalidNewPreset);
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
                let pinned = v.presets.values().filter(|p| p.pinned).count() < 3;
                for p in v.presets.values_mut() {
                    p.selected = false;
                }
                v.presets.insert(
                    name.into(),
                    Preset {
                        windows: vec![],
                        slot: 0,
                        pinned,
                        selected: true,
                        screens: ids(&self.local_displays),
                        hidden: v.local_hidden_displays.clone(),
                        devices,
                    },
                );
            }
            Command::PinPreset(name, pin) => {
                if pin && v.presets.values().filter(|p| p.pinned).count() >= 3 {
                    return Err(SessionNotice::PinLimit);
                }
                v.presets
                    .get_mut(&name)
                    .ok_or(SessionNotice::PresetGone)?
                    .pinned = pin;
            }
            Command::RenamePreset(old, new) => {
                let new = new.trim();
                if new.is_empty()
                    || new.chars().any(char::is_control)
                    || new.chars().count() > 48
                    || v.presets.contains_key(new)
                {
                    return Err(SessionNotice::InvalidPresetName);
                }
                let preset = v.presets.remove(&old).ok_or(SessionNotice::PresetGone)?;
                v.presets.insert(new.into(), preset);
                for rule in &mut v.options.rules {
                    if rule.preset == old {
                        rule.preset = new.to_owned();
                    }
                }
            }
            Command::BindPreset(name, slot) => {
                if slot > 9
                    || (slot != 0 && v.presets.iter().any(|(n, p)| *n != name && p.slot == slot))
                {
                    return Err(SessionNotice::ShortcutUnavailable);
                }
                v.presets
                    .get_mut(&name)
                    .ok_or(SessionNotice::PresetGone)?
                    .slot = slot;
            }
            Command::DeletePreset(name) => {
                v.presets.remove(&name);
            }
            Command::ActivatePreset(ref name) if !self.same_inputs(name) => {
                return Err(SessionNotice::CheckInputs);
            }
            Command::ActivatePreset(name) | Command::ApplyPreset(name) => {
                for (key, p) in &mut v.presets {
                    p.selected = key == &name;
                }
                let preset = v
                    .presets
                    .get(&name)
                    .ok_or(SessionNotice::PresetGone)?
                    .clone();
                let changed = SessionNotice::SetupChanged;
                if self
                    .shares
                    .values()
                    .any(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                {
                    return Err(SessionNotice::ReturnFirst);
                }
                if ids(&self.local_displays) != preset.screens
                    || preset.devices.len() != v.trusted.len()
                {
                    return Err(changed);
                }
                v.local_hidden_displays = preset.hidden;
                for (id, placement) in preset.devices {
                    let d = v.trusted.get_mut(&id).ok_or(changed)?;
                    if ids(&d.displays) != placement.outputs
                        || v.panels.get(&id).map_or(0, |p| p.links.len()) != placement.owners.len()
                    {
                        return Err(changed);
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
                    }
                    v.sync_placement(local, &id);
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

// Selecting an ordinary layout cannot silently change physical ownership.
// Check again in the actor because a menu can outlive the discovery snapshot.
impl Hub {
    pub(super) fn same_inputs(&self, name: &str) -> bool {
        let Some(p) = self.vault.presets.get(name) else {
            return false;
        };
        p.screens == ids(&self.local_displays)
            && p.devices.len() == self.vault.trusted.len()
            && p.devices.iter().all(|(id, placement)| {
                let links = self
                    .vault
                    .panels
                    .get(id)
                    .map_or(&[][..], |plan| plan.links.as_slice());
                self.vault
                    .trusted
                    .get(id)
                    .is_some_and(|d| placement.outputs == ids(&d.displays))
                    && placement.owners.len() == links.len()
                    && links.iter().all(|l| {
                        placement.owners.get(&l.local).is_some_and(|o| {
                            o.remote == l.remote
                                && o.on_peer == l.on_peer
                                && o.elsewhere == l.elsewhere
                        })
                    })
            })
    }

    pub(super) fn current_preset(&self) -> Option<String> {
        let (name, p) = self.vault.presets.iter().find(|(_, p)| p.selected)?;
        (self.same_inputs(name)
            && p.hidden == self.vault.local_hidden_displays
            && p.devices.iter().all(|(id, pos)| {
                let d = &self.vault.trusted[id];
                (pos.edge, pos.pos, pos.hidden) == (d.edge, d.pos, d.hidden)
            }))
        .then(|| name.clone())
    }

    // Only deliberate local edits update a named layout. Discovery, remote
    // sync, and transient changes during DDC recovery must not rewrite it.
    pub(super) fn persist_arrangement(&mut self, mut next: Vault) -> Result<()> {
        if let Some(name) = self.current_preset()
            && let Some(p) = next.presets.get_mut(&name)
        {
            p.hidden.clone_from(&next.local_hidden_displays);
            for (id, pos) in &mut p.devices {
                let d = &next.trusted[id];
                (pos.edge, pos.pos, pos.hidden) = (d.edge, d.pos, d.hidden);
            }
        }
        self.persist(next)
    }
}
