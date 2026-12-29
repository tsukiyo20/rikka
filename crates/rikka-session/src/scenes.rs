//! Apply physical input changes sequentially, reusing the single-panel protocol.
//! Each completed step is durable. Compensation runs in reverse order.
use super::*;

#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Scene {
    pub(super) name: String,
    pub(super) steps: Vec<Step>,
}
impl Scene {
    /// Each planned source change, expressed as display and destination names.
    pub fn destinations(&self, snapshot: &Snapshot) -> Vec<(String, String)> {
        self.steps
            .iter()
            .filter_map(|step| {
                let display = snapshot
                    .local_displays
                    .iter()
                    .find(|d| d.id == step.link.local)?;
                let destination = if step.link.on_peer {
                    &snapshot.name
                } else {
                    &snapshot.devices.iter().find(|d| d.id == step.peer)?.name
                };
                Some((display.name.clone(), destination.clone()))
            })
            .collect()
    }

    pub fn count(&self) -> usize {
        self.steps.len()
    }
}
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub(super) struct Step {
    pub peer: Id,
    pub generation: u64,
    pub version: (u64, bool),
    pub link: PanelLink,
}
#[derive(Clone, Debug, PartialEq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct Progress {
    pub name: String,
    pub index: usize,
    pub total: usize,
    pub recovering: bool,
}
type Positions = BTreeMap<Id, (Edge, Option<(i32, i32)>)>;
pub(super) struct Batch {
    scene: Scene,
    next: usize,
    done: Vec<Step>,
    running: Option<Step>,
    recovering: bool,
    uncertain: bool,
    positions: Positions,
    wait: Option<Instant>,
}
impl Batch {
    pub fn progress(&self) -> Progress {
        Progress {
            name: self.scene.name.clone(),
            total: self.scene.count(),
            index: if self.recovering {
                self.done.len() + usize::from(self.running.is_some())
            } else {
                (self.next + usize::from(self.running.is_none())).min(self.scene.count())
            },
            recovering: self.recovering,
        }
    }
    fn fail(&mut self, uncertain: bool) {
        self.uncertain |= uncertain || self.recovering;
        self.recovering = true;
    }
}
impl Hub {
    pub(super) fn start_scene(&mut self, local: &Id, scene: Scene) {
        if self.scenes().get(&scene.name) != Some(&scene)
            || self
                .prepare_workspace(local, Command::ApplyPreset(scene.name.clone()))
                .is_err()
        {
            self.switch_status = SwitchStatus::Failed;
            return;
        }
        let positions = scene
            .steps
            .iter()
            .map(|s| {
                let d = &self.vault.trusted[&s.peer];
                (s.peer.clone(), (d.edge, d.pos))
            })
            .collect();
        self.scene = Some(Batch {
            scene,
            next: 0,
            done: vec![],
            running: None,
            recovering: false,
            uncertain: false,
            positions,
            wait: None,
        });
        self.switch_status = SwitchStatus::Pending;
    }

    fn restore_positions(&mut self, local: &Id, b: &Batch) -> Result<()> {
        let mut v = self.vault.clone();
        for (id, &(edge, pos)) in &b.positions {
            let d = v.trusted.get_mut(id).ok_or("device removed")?;
            if (d.edge, d.pos) != (edge, pos) {
                d.edge = edge;
                d.pos = pos;
                v.sync_placement(local, id);
            }
        }
        self.persist(v)
    }

    pub(super) fn advance_scene(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        if self.switch_job.is_some() {
            return;
        }
        let Some(mut b) = self.scene.take() else {
            return;
        };
        if let Some(step) = b.running.take() {
            if self.switch_status == SwitchStatus::Verified {
                if !b.recovering {
                    b.done.push(step)
                }
            } else {
                b.fail(self.switch_status == SwitchStatus::CheckMonitor);
            }
        }
        loop {
            let step = if b.recovering {
                b.done.last()
            } else {
                b.scene.steps.get(b.next)
            };
            let Some(step) = step.cloned() else {
                if b.recovering {
                    self.switch_status =
                        if b.uncertain || self.restore_positions(&local.id, &b).is_err() {
                            SwitchStatus::CheckMonitor
                        } else if b.next == 0
                            || (b.next == 1 && self.switch_status == SwitchStatus::Failed)
                        {
                            SwitchStatus::Failed
                        } else {
                            SwitchStatus::Restored
                        };
                    return;
                }
                let result =
                    self.prepare_workspace(&local.id, Command::ApplyPreset(b.scene.name.clone()));
                // Never use a logical apply to conceal a concurrent ownership edit.
                if let Ok(v) = result
                    && v.panels.iter().all(|(id, p)| {
                        self.vault
                            .panels
                            .get(id)
                            .is_some_and(|old| old.links == p.links)
                    })
                    && self.persist(v).is_ok()
                {
                    self.switch_status = SwitchStatus::Verified;
                    self.window_command(local, b.scene.name, WindowAction::Restore, tasks);
                    return;
                }
                b.fail(false);
                continue;
            };
            let mut expected = step.link.clone();
            expected.on_peer ^= b.recovering;
            let channel = self
                .live
                .get(&step.peer)
                .filter(|a| a.generation == step.generation && a.state == State::Connected);
            let plan = self
                .vault
                .panels
                .get(&step.peer)
                .filter(|p| p.links.contains(&expected));
            let ready = if let (Some(a), Some(p)) = (channel, plan) {
                if a.ddc.ready(p, &expected) {
                    true
                } else if b
                    .wait
                    .get_or_insert_with(|| {
                        // A peer can be slow to mirror the previous assignment.
                        tasks.spawn(async {
                            tokio::time::sleep(Duration::from_millis(4100)).await;
                            Event::SceneWake
                        });
                        Instant::now()
                    })
                    .elapsed()
                    < Duration::from_secs(4)
                {
                    self.scene = Some(b);
                    return;
                } else {
                    false
                }
            } else {
                false
            };
            b.wait = None;
            if b.recovering {
                b.done.pop();
            }
            if !ready {
                b.fail(true);
                continue;
            }
            if !b.recovering {
                b.next += 1;
            }
            self.seq += 1;
            self.begin(step.peer.clone(), expected, self.seq, tasks);
            b.running = Some(step);
            self.scene = Some(b);
            return;
        }
    }
}
