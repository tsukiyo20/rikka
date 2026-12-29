//! Volatile grants are bound to the authenticated connection and cable pair.
//! Only the current owner writes. The destination independently reads back.
use super::*;
use serde::{Deserialize, Serialize};

/// Equal port numbers request a read-only comparison. A change returns true
/// if the command was attempted, even when the monitor dropped the link.
pub type MonitorIo = fn(&str, u16, u16) -> bool;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum SwitchStatus {
    #[default]
    Idle,
    Pending,
    Verified,
    Failed,
    Restored,
    CheckMonitor,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub(super) struct Signal {
    grants: BTreeSet<String>,
    action: Option<(String, u64, Phase)>,
    /// Multi-host KVM delegation: `(screen_id, token, target_peer_id)`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delegate: Option<(String, u64, Id)>,
    /// Token of a rejected delegation when the owner cannot reach the target.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    delegate_failed: Option<u64>,
}
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
enum Phase {
    Request,
    Verify,
    Ack,
    Failed,
}

impl Signal {
    pub fn valid(&self, plan: &PanelPlan) -> bool {
        let known = |s: &String| plan.links.iter().any(|l| &l.local == s);
        self.grants.iter().all(known)
            && self.action.as_ref().is_none_or(|(s, _, _)| known(s))
            && self
                .delegate
                .as_ref()
                .is_none_or(|(s, _, target)| known(s) && !target.is_empty() && target.len() <= 128)
    }
}

#[derive(Default)]
pub(super) struct Channel {
    allowed: BTreeMap<String, (String, Wiring)>,
    outgoing: Signal,
    incoming: Signal,
    mirrored: Option<PanelPlan>,
    last: Option<(String, u64, Phase)>,
    last_delegate: Option<(String, u64, Id)>,
}
impl Channel {
    pub fn signal(&self) -> Signal {
        self.outgoing.clone()
    }
    pub(super) fn set_delegate(&mut self, delegate: Option<(String, u64, Id)>) {
        self.outgoing.delegate = delegate;
    }
    pub(super) fn delegate_failed(&self, token: u64) -> bool {
        self.incoming.delegate_failed == Some(token)
    }
    pub(super) fn ready(&self, p: &PanelPlan, l: &PanelLink) -> bool {
        self.mirrored.as_ref() == Some(p)
            && self.incoming.grants.contains(&l.remote)
            && self.allowed.contains_key(&l.local)
    }
}

#[derive(Clone)]
pub(super) struct Job {
    peer: Id,
    generation: u64,
    version: (u64, bool),
    link: PanelLink,
    token: u64,
    pub(super) serial: u64,
    stage: Stage,
    reader: Option<Arc<()>>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Stage {
    Request,
    Writing,
    Waiting,
    Reading,
    AwaitRecovery,
    Ack,
    Restoring,
}
pub(super) enum Completion {
    Written(bool),
    Read(bool),
    Timeout,
    Restored(bool),
}

fn eligible(l: &PanelLink, here: &[DisplayInfo], there: &[DisplayInfo]) -> bool {
    let Some(a) = here.iter().find(|d| d.id == l.local) else {
        return false;
    };
    let Some(b) = there.iter().find(|d| d.id == l.remote) else {
        return false;
    };
    !l.elsewhere
        && l.wiring.valid()
        && l.wiring.here.is_some()
        && l.wiring.there.is_some()
        && !matches!((&a.probe.fingerprint,&b.probe.fingerprint),(Some(x),Some(y)) if x!=y)
}
impl Hub {
    pub(super) fn permissions(&self) -> BTreeMap<(Id, String), bool> {
        let mut out = BTreeMap::new();
        for (id, a) in &self.live {
            if let Some(p) = self.vault.panels.get(id) {
                for l in &p.links {
                    if a.ddc.allowed.contains_key(&l.local) {
                        out.insert((id.clone(), l.local.clone()), a.ddc.ready(p, l));
                    }
                }
            }
        }
        out
    }
    pub(super) fn switch_command(
        &mut self,
        id: Id,
        plan: PanelPlan,
        screen: String,
        grant: Option<bool>,
        tasks: &mut JoinSet<Event>,
    ) {
        let Some(a) = self
            .live
            .get_mut(&id)
            .filter(|a| a.state == State::Connected)
        else {
            return;
        };
        let Some(l) = plan.links.iter().find(|l| l.local == screen) else {
            return;
        };
        if self.switch_job.is_some()
            || self.vault.panels.get(&id) != Some(&plan)
            || !eligible(l, &self.local_displays, &self.vault.trusted[&id].displays)
        {
            tracing::warn!(
                stage = "preflight",
                busy = self.switch_job.is_some(),
                on_peer = l.on_peer,
                expected = ?l.wiring.here,
                target = ?l.wiring.there,
                result = "rejected",
                "DDC switch preflight failed"
            );
            if self.switch_job.is_none() {
                self.switch_status = SwitchStatus::Failed
            }
            return;
        }
        if let Some(enable) = grant {
            let remote = l.remote.clone();
            let wiring = l.wiring;
            if enable {
                a.ddc
                    .allowed
                    .insert(screen.clone(), (remote.clone(), wiring));
            } else {
                a.ddc.allowed.remove(&screen);
            }
            tracing::info!(
                stage = "grant",
                enabled = enable,
                expected = ?wiring.here,
                target = ?wiring.there,
                "DDC permission updated"
            );
            let mut next = self.vault.clone();
            if enable {
                if let Some(blocked) = next.options.ddc_blocked.get_mut(&id) {
                    blocked.remove(&screen);
                    if blocked.is_empty() {
                        next.options.ddc_blocked.remove(&id);
                    }
                }
                next.options
                    .ddc_grants
                    .entry(id.clone())
                    .or_default()
                    .insert(screen, (remote, wiring));
            } else {
                next.options
                    .ddc_blocked
                    .entry(id.clone())
                    .or_default()
                    .insert(screen.clone());
                if let Some(map) = next.options.ddc_grants.get_mut(&id) {
                    map.remove(&screen);
                    if map.is_empty() {
                        next.options.ddc_grants.remove(&id);
                    }
                }
            }
            let _ = self.commit(next, !enable);
            self.switch_status = SwitchStatus::Idle;
        } else if a.ddc.ready(&plan, l) {
            self.seq += 1;
            self.begin(id, l.clone(), self.seq, tasks);
        } else {
            tracing::warn!(
                stage = "preflight",
                on_peer = l.on_peer,
                expected = ?l.wiring.here,
                target = ?l.wiring.there,
                result = "not_ready",
                "DDC switch rejected: bilateral grant or wiring not ready"
            );
            self.switch_status = SwitchStatus::Failed
        }
    }
    pub(super) fn begin(&mut self, id: Id, l: PanelLink, token: u64, tasks: &mut JoinSet<Event>) {
        let a = self.live.get_mut(&id).unwrap();
        self.seq += 1;
        let serial = self.seq;
        self.switch_status = SwitchStatus::Pending;
        let stage = if l.on_peer {
            a.ddc.outgoing.action = Some((l.local.clone(), token, Phase::Request));
            Stage::Request
        } else {
            let io = self.monitor_io;
            let screen = l.local.clone();
            let w = l.wiring;
            let conn = a.conn.clone();
            let start = Instant::now();
            tasks.spawn_blocking(move || {
                let sent = start.elapsed() < Duration::from_secs(1)
                    && conn.close_reason().is_none()
                    && io(&screen, w.here.unwrap(), w.there.unwrap());
                Event::Monitor(serial, Completion::Written(sent))
            });
            Stage::Writing
        };
        tracing::info!(
            stage = ?stage,
            on_peer = l.on_peer,
            expected = ?l.wiring.here,
            target = ?l.wiring.there,
            "DDC switch started"
        );
        self.switch_job = Some(Job {
            peer: id.clone(),
            generation: a.generation,
            version: self.vault.panels[&id].version,
            link: l,
            token,
            serial,
            stage,
            reader: None,
        });
        tasks.spawn(async move {
            tokio::time::sleep(Duration::from_secs(12)).await;
            Event::Monitor(serial, Completion::Timeout)
        });
    }
    fn finish_switch(&mut self, status: SwitchStatus) {
        let Some(j) = self.switch_job.take() else {
            return;
        };
        if status == SwitchStatus::Verified {
            tracing::info!(
                stage = ?j.stage,
                expected = ?j.link.wiring.here,
                target = ?j.link.wiring.there,
                result = ?status,
                "DDC switch finished"
            );
            // If this computer just regained ownership of the monitor (returning
            // from a peer), release any remote input capture immediately and arm
            // automatic HPD-safe window layout restoration.
            if j.link.on_peer {
                self.focus.release_all();
                self.arm_kvm_window_restore();
            }
        } else {
            tracing::warn!(
                stage = ?j.stage,
                expected = ?j.link.wiring.here,
                target = ?j.link.wiring.there,
                result = ?status,
                "DDC switch finished without verification"
            );
            // Emergency focus recovery: if a return-to-local switch failed or
            // timed out, never leave keyboard/mouse trapped on the remote peer.
            if j.link.on_peer {
                self.focus.release_all();
            }
        }
        self.switch_status = status;
        if let Some(a) = self
            .live
            .get_mut(&j.peer)
            .filter(|a| a.generation == j.generation)
        {
            a.ddc.outgoing.action = if status != SwitchStatus::Verified
                && self
                    .vault
                    .panels
                    .get(&j.peer)
                    .is_some_and(|p| p.version == j.version)
            {
                Some((j.link.local, j.token, Phase::Failed))
            } else {
                None
            };
        }
    }
    fn restore(&mut self, tasks: &mut JoinSet<Event>) {
        let j = self.switch_job.as_mut().unwrap();
        if j.stage == Stage::Restoring {
            return;
        }
        j.stage = Stage::Restoring;
        let serial = j.serial;
        let screen = j.link.local.clone();
        let w = j.link.wiring;
        let io = self.monitor_io;
        tasks.spawn_blocking(move || {
            let (from, to) = (w.there.unwrap(), w.here.unwrap());
            // Compare before writing. A third input or an unreachable screen
            // requires manual recovery.
            if io(&screen, from, to) {
                std::thread::sleep(Duration::from_millis(900))
            }
            Event::Monitor(serial, Completion::Restored(io(&screen, to, to)))
        });
    }
    pub(super) fn monitor_event(&mut self, n: u64, c: Completion, tasks: &mut JoinSet<Event>) {
        let Some(j) = self.switch_job.as_mut().filter(|j| j.serial == n) else {
            return;
        };
        match c {
            Completion::Written(true) if j.stage == Stage::Writing => {
                tracing::info!(
                    stage = "writing",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = true,
                    "DDC write succeeded; awaiting peer verification"
                );
                j.stage = Stage::Waiting;
                if let Some(a) = self
                    .live
                    .get_mut(&j.peer)
                    .filter(|a| a.generation == j.generation)
                {
                    a.ddc.outgoing.action = Some((j.link.local.clone(), j.token, Phase::Verify));
                }
            }
            Completion::Written(false) if j.stage == Stage::Writing => {
                tracing::warn!(
                    stage = "writing",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = false,
                    "DDC write failed"
                );
                self.finish_switch(SwitchStatus::Failed)
            }
            Completion::Read(true) if j.stage == Stage::Reading => {
                tracing::info!(
                    stage = "reading",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = true,
                    "DDC peer verify read succeeded"
                );
                j.stage = Stage::Ack;
                if let Some(a) = self
                    .live
                    .get_mut(&j.peer)
                    .filter(|a| a.generation == j.generation)
                {
                    a.ddc.outgoing.action = Some((j.link.local.clone(), j.token, Phase::Ack))
                }
            }
            Completion::Read(false) if j.stage == Stage::Reading => {
                tracing::warn!(
                    stage = "reading",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = false,
                    "DDC peer verify read timed out without matching input"
                );
                // The writer needs the monitor bus to restore this input.
                // Wait for its terminal signal before compensating earlier steps.
                j.reader = None;
                j.stage = Stage::AwaitRecovery;
                if let Some(a) = self
                    .live
                    .get_mut(&j.peer)
                    .filter(|a| a.generation == j.generation)
                {
                    a.ddc.outgoing.action = Some((j.link.local.clone(), j.token, Phase::Failed));
                }
            }
            Completion::Timeout if j.stage == Stage::Waiting => {
                tracing::warn!(
                    stage = "waiting",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = "timeout",
                    "DDC switch verification timed out; attempting restore"
                );
                self.restore(tasks)
            }
            Completion::Timeout if j.stage != Stage::Restoring => {
                tracing::warn!(
                    stage = ?j.stage,
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = "timeout",
                    "DDC switch timed out"
                );
                self.finish_switch(SwitchStatus::CheckMonitor)
            }
            Completion::Restored(ok) if j.stage == Stage::Restoring => {
                tracing::warn!(
                    stage = "restoring",
                    expected = ?j.link.wiring.here,
                    target = ?j.link.wiring.there,
                    result = ok,
                    "DDC restore attempt completed"
                );
                self.finish_switch(if ok {
                    SwitchStatus::Restored
                } else {
                    SwitchStatus::CheckMonitor
                })
            }
            _ => {}
        }
    }
    pub(super) fn receive_signal(&mut self, id: &Id, signal: Signal, plan: &PanelPlan) {
        let a = &mut self.live.get_mut(id).unwrap().ddc;
        a.incoming = signal;
        a.mirrored = Some(plan.clone().reverse());
    }
    pub(super) fn drive_switch(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        for (id, a) in &mut self.live {
            let ch = &mut a.ddc;
            let Some(p) = self.vault.panels.get(id) else {
                *ch = Channel::default();
                continue;
            };
            // Automatically enable DDC switching for eligible linked monitors
            // unless the user explicitly opted out for this screen.
            let blocked = self.vault.options.ddc_blocked.get(id);
            for l in &p.links {
                if blocked.is_some_and(|set| set.contains(&l.local)) {
                    ch.allowed.remove(&l.local);
                } else if eligible(l, &self.local_displays, &self.vault.trusted[id].displays) {
                    ch.allowed
                        .entry(l.local.clone())
                        .or_insert_with(|| (l.remote.clone(), l.wiring));
                }
            }
            ch.allowed.retain(|s, (remote, w)| {
                p.links.iter().any(|l| {
                    l.local == *s
                        && l.remote == *remote
                        && l.wiring == *w
                        && eligible(l, &self.local_displays, &self.vault.trusted[id].displays)
                })
            });
            ch.outgoing.grants = ch.allowed.keys().cloned().collect();
            if !ch.outgoing.valid(p) {
                ch.outgoing.action = None;
                ch.outgoing.delegate = None;
            }
        }
        if let Some(j) = self.switch_job.clone() {
            let current = self.vault.panels.get(&j.peer);
            if j.stage == Stage::Ack
                && current.is_some_and(|p| {
                    p.version > j.version
                        && p.links.iter().any(|l| {
                            l.local == j.link.local
                                && l.remote == j.link.remote
                                && !l.on_peer
                                && !l.elsewhere
                                && l.wiring == j.link.wiring
                        })
                })
            {
                self.finish_switch(SwitchStatus::Verified);
            } else if !self.live.get(&j.peer).is_some_and(|a| {
                a.generation == j.generation
                    && current.is_some_and(|p| p.version == j.version && a.ddc.ready(p, &j.link))
            }) {
                match j.stage {
                    Stage::Waiting => self.restore(tasks),
                    Stage::Writing | Stage::Restoring => {}
                    _ => self.finish_switch(SwitchStatus::CheckMonitor),
                }
            }
        }
        let mut changes = vec![];
        let mut delegations = vec![];
        for (id, a) in &mut self.live {
            let ch = &mut a.ddc;
            if ch.last_delegate != ch.incoming.delegate {
                ch.last_delegate = ch.incoming.delegate.clone();
                if let Some((screen, token, target)) = &ch.last_delegate {
                    if let Some(p) = self.vault.panels.get(id)
                        && let Some(l) = p.links.iter().find(|l| {
                            l.remote == *screen && !l.on_peer && !l.elsewhere && ch.ready(p, l)
                        })
                    {
                        delegations.push((id.clone(), l.local.clone(), *token, target.clone()));
                    } else {
                        ch.outgoing.delegate_failed = Some(*token);
                    }
                } else {
                    ch.outgoing.delegate_failed = None;
                }
            }
            if ch.last == ch.incoming.action {
                continue;
            }
            ch.last = ch.incoming.action.clone();
            let Some((screen, token, phase)) = &ch.last else {
                continue;
            };
            let Some(p) = self.vault.panels.get(id) else {
                continue;
            };
            if let Some(l) = p
                .links
                .iter()
                .find(|l| l.remote == *screen && ch.ready(p, l))
            {
                changes.push((id.clone(), l.clone(), *token, *phase))
            }
        }
        for (requester_id, local_screen, token, target_id) in delegations {
            if self.scene.is_some() || self.switch_job.is_some() {
                if let Some(a) = self.live.get_mut(&requester_id) {
                    a.ddc.outgoing.delegate_failed = Some(token);
                }
                continue;
            }
            let can_delegate = self.vault.panels.get(&target_id).and_then(|plan| {
                let link = plan
                    .links
                    .iter()
                    .find(|l| l.local == local_screen && !l.on_peer && !l.elsewhere)?;
                (self
                    .live
                    .get(&target_id)
                    .is_some_and(|a| a.state == State::Connected && a.ddc.ready(plan, link))
                    && eligible(
                        link,
                        &self.local_displays,
                        &self.vault.trusted[&target_id].displays,
                    ))
                .then(|| link.clone())
            });
            if let Some(link) = can_delegate {
                tracing::info!(token, "executing delegated multi-host KVM switch");
                self.begin(target_id, link, token, tasks);
            } else if let Some(a) = self.live.get_mut(&requester_id) {
                tracing::warn!(
                    token,
                    "delegated multi-host KVM switch rejected: target not ready"
                );
                a.ddc.outgoing.delegate_failed = Some(token);
            }
        }
        for (id, l, token, phase) in changes {
            if self.scene.is_none()
                && self.switch_job.is_none()
                && ((phase == Phase::Request && !l.on_peer)
                    || (phase == Phase::Verify && l.on_peer))
            {
                if phase == Phase::Request && !l.on_peer {
                    self.capture_kvm_windows(local, tasks);
                }
                self.begin(id.clone(), l.clone(), token, tasks);
            }
            // Concurrent clicks on both ends describe the same operation.
            // The writer's token wins, even if the requester chose another.
            let Some(j) = self.switch_job.as_mut().filter(|j| {
                j.peer == id
                    && j.link == l
                    && (j.token == token || (j.stage == Stage::Request && phase == Phase::Verify))
            }) else {
                continue;
            };
            match (phase, j.stage) {
                (Phase::Verify, Stage::Request) => {
                    j.token = token;
                    j.stage = Stage::Reading;
                    let serial = j.serial;
                    let io = self.monitor_io;
                    let port = l.wiring.here.unwrap();
                    let active = Arc::downgrade(j.reader.insert(Arc::new(())));
                    tasks.spawn_blocking(move || {
                        let start = Instant::now();
                        while start.elapsed() < Duration::from_secs(8) {
                            std::thread::sleep(Duration::from_millis(400));
                            if active.upgrade().is_none() {
                                break;
                            }
                            if io(&l.local, port, port) {
                                return Event::Monitor(serial, Completion::Read(true));
                            }
                        }
                        Event::Monitor(serial, Completion::Read(false))
                    });
                }
                (Phase::Ack, Stage::Waiting) => {
                    if self
                        .configure_panel(&local.id, &id, l.local, Some((l.remote, true)))
                        .is_ok()
                    {
                        self.finish_switch(SwitchStatus::Verified)
                    } else {
                        self.restore(tasks)
                    }
                }
                (Phase::Failed, Stage::Waiting) => self.restore(tasks),
                (Phase::Failed, Stage::Request) => self.finish_switch(SwitchStatus::Failed),
                (Phase::Failed, Stage::Reading | Stage::Ack | Stage::AwaitRecovery) => {
                    self.finish_switch(SwitchStatus::CheckMonitor)
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
impl Job {
    pub(super) fn reading(&self) -> bool {
        self.stage == Stage::Reading
    }
}
