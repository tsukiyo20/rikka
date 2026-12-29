//! Single-monitor (and multi-host) software KVM orchestration.
//!
//! Coordinates DDC/CI input switching across 2..N computers sharing a physical
//! monitor while keeping keyboard/mouse relay state in sync (and staying
//! transparent when the monitor also has a built-in hardware USB KVM).
use super::*;

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct KvmHost {
    pub id: Id,
    pub name: String,
    pub is_local: bool,
    pub active: bool,
    pub ready: bool,
    pub port: Option<u16>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub struct KvmState {
    pub screen_id: String,
    pub screen_name: String,
    pub single_display: bool,
    /// `None` when this computer currently owns the shared monitor; `Some(peer)`
    /// when a connected peer owns it.
    pub owner: Option<Id>,
    /// Deterministic ring order (sorted by device ID) across all hosts sharing
    /// this monitor so every computer cycles in the exact same order.
    pub hosts: Vec<KvmHost>,
    pub auto_relay: bool,
    pub ready: bool,
}

#[derive(Clone, Debug)]
pub(super) struct DelegateJob {
    pub(super) owner: Id,
    pub(super) generation: u64,
    pub(super) screen: String,
    pub(super) target: Id,
    pub(super) token: u64,
    pub(super) fallback_to_local: bool,
    pub(super) started: Instant,
}

impl Hub {
    /// Identify the primary shared monitor group (if any) and compute the
    /// deterministic host ring across 2, 3, 4+ computers wired to it.
    pub(super) fn kvm_state(&self, local: &Local) -> Option<KvmState> {
        let single_display = self.local_displays.len() == 1;
        let mut best: Option<(usize, usize, &DisplayInfo)> = None;
        for screen in &self.local_displays {
            let mut linked_peers = 0usize;
            let mut ready_peers = 0usize;
            for (peer_id, plan) in &self.vault.panels {
                if !self.vault.trusted.contains_key(peer_id) {
                    continue;
                }
                let Some(link) = plan.links.iter().find(|l| l.local == screen.id) else {
                    continue;
                };
                linked_peers += 1;
                if self
                    .live
                    .get(peer_id)
                    .is_some_and(|a| a.state == State::Connected && a.ddc.ready(plan, link))
                {
                    ready_peers += 1;
                }
            }
            if linked_peers == 0 {
                continue;
            }
            let replace = match best {
                None => true,
                Some((best_ready, best_linked, best_screen)) => {
                    (ready_peers, linked_peers, &best_screen.id)
                        > (best_ready, best_linked, &screen.id)
                }
            };
            if replace {
                best = Some((ready_peers, linked_peers, screen));
            }
        }
        let (_, _, screen) = best?;

        let mut owner: Option<Id> = None;
        let mut local_port: Option<u16> = None;
        let mut peer_links: Vec<(&Id, &PanelPlan, &PanelLink)> = Vec::new();
        for (peer_id, plan) in &self.vault.panels {
            if !self.vault.trusted.contains_key(peer_id) {
                continue;
            }
            let Some(link) = plan.links.iter().find(|l| l.local == screen.id) else {
                continue;
            };
            if local_port.is_none() {
                local_port = link.wiring.here;
            }
            if link.on_peer && owner.is_none() {
                owner = Some(peer_id.clone());
            }
            peer_links.push((peer_id, plan, link));
        }

        let owner_ready_for_local = owner.as_ref().is_some_and(|owner_id| {
            self.vault.panels.get(owner_id).is_some_and(|plan| {
                plan.links
                    .iter()
                    .find(|l| l.local == screen.id)
                    .is_some_and(|link| {
                        self.live
                            .get(owner_id)
                            .is_some_and(|a| a.state == State::Connected && a.ddc.ready(plan, link))
                    })
            })
        });

        let mut hosts = Vec::with_capacity(peer_links.len() + 1);
        hosts.push(KvmHost {
            id: local.id.clone(),
            name: local.name.clone(),
            is_local: true,
            active: owner.is_none(),
            ready: owner.is_none() || owner_ready_for_local,
            port: local_port,
        });

        for (peer_id, plan, link) in peer_links {
            let Some(trusted) = self.vault.trusted.get(peer_id) else {
                continue;
            };
            let connected = self
                .live
                .get(peer_id)
                .is_some_and(|a| a.state == State::Connected);
            let is_owner = owner.as_ref() == Some(peer_id);
            let ready = if is_owner {
                connected
            } else if owner.is_none() {
                // Local owns the monitor: we can switch directly to any peer
                // whose bilateral DDC channel is ready.
                self.live
                    .get(peer_id)
                    .is_some_and(|a| a.state == State::Connected && a.ddc.ready(plan, link))
            } else {
                // Another peer currently owns the monitor (3+ host setup):
                // switching directly from owner -> peer_id delegates to the
                // current owner (which rejects immediately if it cannot reach
                // peer_id).
                owner_ready_for_local
                    && connected
                    && link.wiring.valid()
                    && link.wiring.there.is_some()
            };
            hosts.push(KvmHost {
                id: peer_id.clone(),
                name: trusted.name.clone(),
                is_local: false,
                active: is_owner,
                ready,
                port: link.wiring.there,
            });
        }
        hosts.sort_by(|a, b| a.id.cmp(&b.id));

        let current_id = owner.as_deref().unwrap_or(local.id.as_str());
        let ready = hosts.iter().any(|h| h.id != current_id && h.ready);

        Some(KvmState {
            screen_id: screen.id.clone(),
            screen_name: screen.name.clone(),
            single_display,
            owner,
            hosts,
            auto_relay: self.vault.options.kvm_auto_relay,
            ready,
        })
    }

    /// Cycle the shared monitor to the next ready host (when `target` is `None`)
    /// or switch directly to `target` (local ID or a peer ID).
    pub(super) fn cycle_kvm(
        &mut self,
        local: &Local,
        target: Option<Id>,
        tasks: &mut JoinSet<Event>,
    ) {
        if self.scene.is_some() || self.switch_job.is_some() || self.kvm_delegate.is_some() {
            return;
        }
        let Some(state) = self.kvm_state(local) else {
            // Emergency focus recovery: if the KVM hotkey was pressed while
            // input is captured remotely and no shared monitor state is
            // available, always return focus to this computer.
            if target.is_none() {
                self.focus.release_all();
            }
            return;
        };
        let current_id = state.owner.as_deref().unwrap_or(local.id.as_str());
        let chosen = if let Some(ref want) = target {
            if want == current_id {
                return;
            }
            state
                .hosts
                .iter()
                .find(|h| h.id == *want && h.ready)
                .map(|h| h.id.clone())
        } else {
            let pos = state
                .hosts
                .iter()
                .position(|h| h.id == current_id)
                .unwrap_or(0);
            let len = state.hosts.len();
            (1..len).find_map(|offset| {
                let host = &state.hosts[(pos + offset) % len];
                host.ready.then(|| host.id.clone())
            })
        };
        let Some(target_id) = chosen else {
            // Emergency focus recovery when all remote hosts are offline or
            // DDC is unavailable so the user is never locked out.
            if target.is_none() {
                self.focus.release_all();
            }
            return;
        };

        match state.owner {
            None => {
                // Local owns the monitor: capture ephemeral window layout before
                // switching away so HPD resets can be restored on return.
                let Some(plan) = self.vault.panels.get(&target_id).cloned() else {
                    return;
                };
                self.capture_kvm_windows(local, tasks);
                self.switch_command(target_id, plan, state.screen_id, None, tasks);
            }
            Some(owner_id) if target_id == local.id => {
                // Peer owns the monitor and we want it back: send the standard
                // bilateral Phase::Request through `switch_command`.
                let Some(plan) = self.vault.panels.get(&owner_id).cloned() else {
                    return;
                };
                self.switch_command(owner_id, plan, state.screen_id, None, tasks);
            }
            Some(owner_id) => {
                // 3+ host setup: `owner_id` currently owns the monitor and the
                // user wants to switch directly to third host `target_id`.
                let Some(plan) = self.vault.panels.get(&owner_id) else {
                    return;
                };
                let Some(link) = plan.links.iter().find(|l| l.local == state.screen_id) else {
                    return;
                };
                let Some(a) = self
                    .live
                    .get_mut(&owner_id)
                    .filter(|a| a.state == State::Connected && a.ddc.ready(plan, link))
                else {
                    return;
                };
                self.seq += 1;
                let token = self.seq;
                a.ddc
                    .set_delegate(Some((state.screen_id.clone(), token, target_id.clone())));
                self.switch_status = SwitchStatus::Pending;
                self.kvm_delegate = Some(DelegateJob {
                    owner: owner_id,
                    generation: a.generation,
                    screen: state.screen_id,
                    target: target_id,
                    token,
                    fallback_to_local: target.is_none(),
                    started: Instant::now(),
                });
                tracing::info!(
                    token,
                    "delegated multi-host KVM switch to current monitor owner"
                );
            }
        }
    }

    /// Track an in-flight delegated 3+ host KVM switch until ownership moves or
    /// the request times out.
    pub(super) fn poll_kvm_delegate(&mut self, tasks: &mut JoinSet<Event>) {
        let Some(job) = self.kvm_delegate.clone() else {
            return;
        };
        let moved_to_target = self.vault.panels.get(&job.target).is_some_and(|plan| {
            plan.links
                .iter()
                .any(|l| l.local == job.screen && l.on_peer && !l.elsewhere)
        });
        if moved_to_target {
            if let Some(a) = self.live.get_mut(&job.owner) {
                a.ddc.set_delegate(None);
            }
            self.kvm_delegate = None;
            self.switch_status = SwitchStatus::Verified;
            return;
        }
        let rejected = self
            .live
            .get(&job.owner)
            .is_some_and(|a| a.ddc.delegate_failed(job.token));
        let owner_gone = !self
            .live
            .get(&job.owner)
            .is_some_and(|a| a.state == State::Connected && a.generation == job.generation);
        let expired = job.started.elapsed() >= Duration::from_secs(12);
        if rejected || owner_gone || expired {
            if let Some(a) = self.live.get_mut(&job.owner) {
                a.ddc.set_delegate(None);
            }
            self.kvm_delegate = None;
            if rejected
                && job.fallback_to_local
                && let Some(plan) = self.vault.panels.get(&job.owner).cloned()
            {
                tracing::info!(
                    "delegated KVM switch rejected by owner; falling back to returning monitor locally"
                );
                self.switch_command(job.owner, plan, job.screen, None, tasks);
                return;
            }
            self.switch_status = if rejected || owner_gone {
                SwitchStatus::Failed
            } else {
                SwitchStatus::CheckMonitor
            };
            // Emergency focus recovery when delegation fails or times out.
            self.focus.release_all();
        }
    }

    /// Keep `vault.relay` automatically aligned with the current shared-monitor
    /// owner when Single-Monitor KVM auto-relay is enabled.
    ///
    /// Never force-locks the local cursor so monitors with a built-in hardware
    /// USB KVM remain completely conflict-free: if the user's keyboard/mouse
    /// stays plugged into this computer, the first physical motion/keystroke
    /// seamlessly enters relay mode; if the monitor physically moved USB to the
    /// peer, this computer stays quiet until the user switches back.
    pub(super) fn sync_kvm_relay(&mut self) {
        if !self.vault.options.kvm_auto_relay || self.local_displays.is_empty() {
            return;
        }
        let all_ids: BTreeSet<Id> = self.local_displays.iter().map(|d| d.id.clone()).collect();
        // Check if every local display is currently owned by the exact same
        // connected peer.
        let mut common_owner: Option<Id> = None;
        let mut all_on_one_peer = true;
        for d in &self.local_displays {
            let owner = self.vault.panels.iter().find_map(|(peer_id, plan)| {
                self.live
                    .get(peer_id)
                    .filter(|a| a.state == State::Connected)
                    .and_then(|_| {
                        plan.links
                            .iter()
                            .any(|l| l.local == d.id && l.on_peer && !l.elsewhere)
                            .then(|| peer_id.clone())
                    })
            });
            match (&common_owner, owner) {
                (None, Some(id)) => common_owner = Some(id),
                (Some(prev), Some(id)) if *prev == id => {}
                _ => {
                    all_on_one_peer = false;
                    break;
                }
            }
        }

        let desired = if all_on_one_peer { common_owner } else { None };
        let desired_outputs = if desired.is_some() {
            all_ids
        } else {
            BTreeSet::new()
        };
        if self.vault.relay != desired || self.vault.relay_outputs != desired_outputs {
            let mut next = self.vault.clone();
            next.relay = desired.clone();
            next.relay_outputs = desired_outputs;
            let _ = self.commit(next, desired.is_none());
            // Release any stale capture held by a previous peer (e.g. when
            // returning to local or hopping B -> C on a 3+ host setup).
            self.focus.release_all();
        }
    }
}
