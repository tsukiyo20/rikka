//! Pair-scoped declarations of physical wiring. No rule ever sets a hardware input.
//! Store in local orientation, invert once when receiving from the authenticated peer.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelLink {
    pub local: String,
    pub remote: String,
    pub on_peer: bool,
    /// Another connection to this panel is visible. Its identity stays private.
    #[serde(default)]
    pub elsewhere: bool,
    #[serde(default)]
    pub wiring: Wiring,
    /// Stable physical EDID fingerprint for the local display, used to
    /// automatically migrate bindings if the OS reassigns display IDs after a
    /// monitor input switch or hotplug.
    #[serde(default)]
    pub local_fingerprint: Option<String>,
    /// Stable physical EDID fingerprint for the remote display.
    #[serde(default)]
    pub remote_fingerprint: Option<String>,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelPlan {
    // Lamport counter plus the higher device ID wins a concurrent edit.
    pub(crate) version: (u64, bool),
    pub links: Vec<PanelLink>,
    pub(crate) placement: Option<(Edge, Option<(i32, i32)>)>,
}

/// Port numbers are VCP 0x60 values for the two physical cables. A
/// reading is the selected input, not necessarily the cable querying it.
#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Wiring {
    pub here: Option<u16>,
    pub there: Option<u16>,
}
impl Wiring {
    pub fn valid(self) -> bool {
        self.here != Some(0)
            && self.there != Some(0)
            && (self.here.is_none() || self.here != self.there)
    }
    pub fn conflicts(self, status: InputStatus, on_peer: bool) -> bool {
        let expected = if on_peer { self.there } else { self.here };
        matches!((expected,status),(Some(port),InputStatus::Source(actual)) if port!=actual && actual!=0)
    }
}

#[derive(Clone, Debug)]
#[cfg_attr(
    all(target_os = "macos", feature = "mac-split"),
    derive(serde::Serialize, serde::Deserialize)
)]
pub enum PanelEdit {
    Wiring(String, Wiring),
    Swap,
}

pub(super) fn opposite(edge: Edge) -> Edge {
    match edge {
        Edge::Left => Edge::Right,
        Edge::Right => Edge::Left,
        Edge::Top => Edge::Bottom,
        Edge::Bottom => Edge::Top,
    }
}
impl PanelLink {
    /// The selected input can be read even when the paired computer is offline.
    pub fn other_input_selected(&self, input: InputStatus) -> bool {
        let InputStatus::Source(port @ 1..=255) = input else {
            return false;
        };
        self.wiring.here.is_some_and(|here| here != port) || self.wiring.there == Some(port)
    }
}

impl PanelPlan {
    pub fn can_swap(&self, here: &[DisplayInfo], there: &[DisplayInfo]) -> bool {
        self.links.iter().all(|l| !l.elsewhere)
            && self.links.len() == 2
            && here.len() == 2
            && there.len() == 2
            && self.links[0].on_peer != self.links[1].on_peer
            && self.links.iter().all(|link| {
                here.iter().any(|d| d.id == link.local) && there.iter().any(|d| d.id == link.remote)
            })
    }
    pub(super) fn valid(&self) -> bool {
        let mut a = BTreeSet::new();
        let mut b = BTreeSet::new();
        let valid =
            |id: &str| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control);
        let valid_fp = |fp: &Option<String>| {
            fp.as_ref()
                .is_none_or(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
        };
        self.version.0 < u64::MAX / 2 - 1
            && (self.version.0 != 0 || self == &Self::default())
            && self.links.len() <= 32
            && self.links.iter().all(|l| {
                !(l.elsewhere && l.on_peer)
                    && l.wiring.valid()
                    && valid(&l.local)
                    && valid(&l.remote)
                    && valid_fp(&l.local_fingerprint)
                    && valid_fp(&l.remote_fingerprint)
                    && a.insert(&l.local)
                    && b.insert(&l.remote)
            })
            && !matches!(self.placement,Some((_,Some((x,y)))) if x.unsigned_abs()>262144 || y.unsigned_abs()>262144)
    }
    pub(super) fn reverse(mut self) -> Self {
        for l in &mut self.links {
            std::mem::swap(&mut l.wiring.here, &mut l.wiring.there);
            std::mem::swap(&mut l.local, &mut l.remote);
            std::mem::swap(&mut l.local_fingerprint, &mut l.remote_fingerprint);
            l.on_peer = !l.elsewhere && !l.on_peer;
        }
        self.placement = self
            .placement
            .map(|(edge, pos)| (opposite(edge), pos.map(|(x, y)| (-x, -y))));
        self
    }
}

impl Vault {
    pub(super) fn revise(&mut self, local: &Id, peer: &Id) {
        let plan = self.panels.entry(peer.clone()).or_default();
        plan.version = (plan.version.0 + 1, local > peer);
        let d = &self.trusted[peer];
        plan.placement = Some((d.edge, d.pos));
    }
    pub(super) fn sync_placement(&mut self, local: &Id, peer: &Id) {
        // Placement belongs to the pair even without shared monitor cables.
        self.revise(local, peer)
    }
    // A screen can have cables to several trusted peers. Only advertise
    // whether either endpoint owns it. Do not disclose other peers' IDs.
    pub(super) fn propagate(
        &mut self,
        local: &Id,
        source: &Id,
        screen: &str,
        remote: bool,
        port: Option<Option<u16>>,
    ) {
        let mut changed = Vec::new();
        for (id, plan) in &mut self.panels {
            if id == source {
                continue;
            }
            if let Some(l) = plan.links.iter_mut().find(|l| l.local == screen) {
                let old = l.clone();
                l.elsewhere = remote;
                l.on_peer = false;
                if let Some(p) = port {
                    l.wiring.here = p;
                }
                if old != *l {
                    changed.push(id.clone());
                }
            }
        }
        for id in changed {
            self.revise(local, &id);
        }
    }
    pub(super) fn wiring_valid(&self) -> bool {
        let mut ports = BTreeSet::new();
        self.panels.values().all(|p| {
            p.valid()
                && p.links.iter().all(|l| {
                    l.wiring
                        .there
                        .is_none_or(|port| ports.insert((&l.local, port)))
                })
        })
    }
    pub(super) fn excluded(&self, id: &str) -> bool {
        self.panels.values().any(|p| {
            p.links
                .iter()
                .any(|l| l.local == id && (l.on_peer || l.elsewhere))
        })
    }
}
impl Snapshot {
    pub fn panel(&self, id: &str) -> Option<(&Device, &PanelLink)> {
        self.devices
            .iter()
            .filter_map(|d| {
                self.panels
                    .get(&d.id)?
                    .links
                    .iter()
                    .find(|l| l.local == id)
                    .map(|l| (d, l))
            })
            .max_by_key(|(_, l)| (l.on_peer, !l.elsewhere))
    }
    // Never persist a guess or let DDC silence alone remove a screen.
    // Use only live announcements, and never infer away the last visible output.
    pub(super) fn infer_inputs(&mut self, fresh: impl Fn(&Id) -> bool) {
        let mut inferred = BTreeMap::new();
        let visible = self.local_displays.iter().filter(|d| !d.hidden).count();
        if visible < 2 {
            return;
        }
        let away: BTreeSet<_> = self
            .local_displays
            .iter()
            .filter(|d| {
                !d.hidden
                    && self
                        .panel(&d.id)
                        .is_some_and(|(_, link)| link.other_input_selected(d.probe.input))
            })
            .map(|d| d.id.clone())
            .collect();
        if away.len() >= visible {
            return;
        }
        for d in &mut self.local_displays {
            d.hidden |= away.contains(&d.id);
        }
        let visible = visible - away.len();
        for local in self.local_displays.iter().filter(|d| {
            !d.hidden && d.probe.input == InputStatus::NoReply && d.probe.fingerprint.is_some()
        }) {
            if self.panel(&local.id).is_some() {
                continue;
            }
            let mut candidates = self.devices.iter().filter(|dev| {
                dev.trusted
                    && !dev.hidden
                    && dev.state == State::Connected
                    && fresh(&dev.id)
                    && self.matching_display(local, dev).is_some_and(|remote| {
                        !remote.hidden && matches!(remote.probe.input, InputStatus::Source(1..=255))
                    })
            });
            if let Some(owner) = candidates.next()
                && candidates.next().is_none()
            {
                inferred.insert(local.id.clone(), owner.id.clone());
            }
        }
        if inferred.is_empty() || inferred.len() >= visible {
            return;
        }
        for d in &mut self.local_displays {
            d.hidden |= inferred.contains_key(&d.id);
        }
        self.inferred_inputs = inferred;
    }

    /// A serial match suggests a connection. It cannot tell which PC is visible.
    pub fn matching_display<'a>(
        &self,
        local: &DisplayInfo,
        peer: &'a Device,
    ) -> Option<&'a DisplayInfo> {
        let key = local.probe.fingerprint.as_ref()?;
        if self
            .local_displays
            .iter()
            .filter(|d| d.probe.fingerprint.as_ref() == Some(key))
            .count()
            != 1
        {
            return None;
        }
        let mut matches = peer
            .displays
            .iter()
            .filter(|d| d.probe.fingerprint.as_ref() == Some(key));
        let first = matches.next()?;
        matches.next().is_none().then_some(first)
    }
}

impl Hub {
    pub(super) fn edit_panel(
        &mut self,
        local: &Id,
        peer: &Id,
        expected: &PanelPlan,
        edit: PanelEdit,
    ) -> Result<()> {
        let mut next = self.vault.clone();
        let dev = next.trusted.get_mut(peer).ok_or("unknown peer")?;
        let plan = next
            .panels
            .get_mut(peer)
            .filter(|p| *p == expected)
            .ok_or("layout changed")?;
        match edit {
            PanelEdit::Wiring(screen, wiring) => {
                let link = plan
                    .links
                    .iter_mut()
                    .find(|l| l.local == screen)
                    .ok_or("unknown screen")?;
                link.wiring = wiring;
                for (id, p) in &mut next.panels {
                    if id != peer
                        && let Some(l) = p.links.iter_mut().find(|l| l.local == screen)
                    {
                        l.wiring.here = wiring.here;
                    }
                }
                for id in self.vault.panels.keys().filter(|id| {
                    *id != peer
                        && self.vault.panels[*id]
                            .links
                            .iter()
                            .any(|l| l.local == screen)
                }) {
                    next.revise(local, id);
                }
            }
            PanelEdit::Swap => {
                if !plan.can_swap(&self.local_displays, &dev.displays)
                    || !self
                        .live
                        .get(peer)
                        .is_some_and(|a| a.state == State::Connected)
                    || self
                        .shares
                        .values()
                        .any(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                {
                    return Err("swap unavailable".into());
                }
                // Both physical screens stay in place while the computers
                // trade sides. Recompute the seam for the new resolutions.
                for link in &mut plan.links {
                    link.on_peer = !link.on_peer;
                    next.local_hidden_displays.remove(&link.local);
                }
                dev.edge = opposite(dev.edge);
                dev.pos = None;
                let assignments: Vec<_> = plan
                    .links
                    .iter()
                    .map(|l| (l.local.clone(), l.on_peer))
                    .collect();
                for (screen, owner) in assignments {
                    next.propagate(local, peer, &screen, owner, None);
                }
            }
        }
        next.revise(local, peer);
        if !next.wiring_valid() {
            return Err("invalid panel plan".into());
        }
        self.persist(next)
    }

    pub(super) fn configure_panel(
        &mut self,
        local: &Id,
        peer: &Id,
        screen: String,
        target: Option<(String, bool)>,
    ) -> Result<()> {
        let mut next = self.vault.clone();
        let dev = next.trusted.get(peer).ok_or("unknown peer")?;
        let here = next
            .panels
            .values()
            .flat_map(|p| &p.links)
            .find(|l| l.local == screen)
            .and_then(|l| l.wiring.here);
        let plan = next.panels.entry(peer.clone()).or_default();
        let previous = plan.links.iter().find(|l| l.local == screen).cloned();
        plan.links.retain(|l| l.local != screen);
        if let Some((remote, on_peer)) = target {
            // Automatically replace stale links to `remote` whose local display ID no longer exists.
            plan.links.retain(|l| {
                l.remote != remote || self.local_displays.iter().any(|d| d.id == l.local)
            });
            let local_fp = self
                .local_displays
                .iter()
                .find(|d| d.id == screen)
                .and_then(|d| d.probe.fingerprint.clone());
            let remote_fp = dev
                .displays
                .iter()
                .find(|d| d.id == remote)
                .and_then(|d| d.probe.fingerprint.clone());
            if !self.local_displays.iter().any(|d| d.id == screen)
                || !dev.displays.iter().any(|d| d.id == remote)
                || plan.links.iter().any(|l| l.remote == remote)
            {
                return Err("invalid or already linked display".into());
            }
            plan.links.push(PanelLink {
                wiring: previous
                    .as_ref()
                    .filter(|l| l.remote == remote)
                    .map(|l| l.wiring)
                    .unwrap_or(Wiring { here, there: None }),
                elsewhere: false,
                local: screen.clone(),
                remote,
                on_peer,
                local_fingerprint: local_fp
                    .or_else(|| previous.as_ref().and_then(|l| l.local_fingerprint.clone())),
                remote_fingerprint: remote_fp
                    .or_else(|| previous.as_ref().and_then(|l| l.remote_fingerprint.clone())),
            });
            next.local_hidden_displays.remove(&screen);
            next.propagate(local, peer, &screen, on_peer, None);
        } else if previous.as_ref().is_some_and(|l| l.on_peer) {
            next.propagate(local, peer, &screen, false, None);
        }
        // The old canvas offset includes the duplicate output. Keeping it
        // after a merge can leave a gap with no usable seam.
        next.trusted.get_mut(peer).unwrap().pos = None;
        next.revise(local, peer);
        if !next.wiring_valid() {
            return Err("invalid panel plan".into());
        }
        self.persist(next)
    }
}
