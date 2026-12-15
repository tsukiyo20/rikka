//! Pair-scoped declarations of physical wiring. No rule ever sets a hardware input.
//! Store in local orientation, invert once when receiving from the authenticated peer.
use super::*;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelLink {
    pub local: String,
    pub remote: String,
    pub on_peer: bool,
}

#[derive(Clone, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PanelPlan {
    // Lamport counter plus the higher device ID wins a concurrent edit.
    pub(crate) version: (u64, bool),
    pub links: Vec<PanelLink>,
    pub(crate) placement: Option<(Edge, Option<(i32, i32)>)>,
}

impl PanelPlan {
    pub(super) fn valid(&self) -> bool {
        let mut a = BTreeSet::new();
        let mut b = BTreeSet::new();
        let valid =
            |id: &str| !id.is_empty() && id.len() <= 128 && !id.chars().any(char::is_control);
        self.version.0 < u64::MAX / 2
            && (self.version.0 != 0 || self == &Self::default())
            && self.links.len() <= 32
            && self.links.iter().all(|l| {
                valid(&l.local) && valid(&l.remote) && a.insert(&l.local) && b.insert(&l.remote)
            })
            && !matches!(self.placement,Some((_,Some((x,y)))) if x.unsigned_abs()>262144 || y.unsigned_abs()>262144)
    }
    pub(super) fn reverse(mut self) -> Self {
        for l in &mut self.links {
            std::mem::swap(&mut l.local, &mut l.remote);
            l.on_peer = !l.on_peer;
        }
        self.placement = self.placement.map(|(edge, pos)| {
            (
                match edge {
                    Edge::Left => Edge::Right,
                    Edge::Right => Edge::Left,
                    Edge::Top => Edge::Bottom,
                    Edge::Bottom => Edge::Top,
                },
                pos.map(|(x, y)| (-x, -y)),
            )
        });
        self
    }
}

impl Vault {
    pub(super) fn revise(&mut self, local: &Id, peer: &Id) {
        let plan = self.panels.entry(peer.clone()).or_default();
        plan.version = (plan.version.0 + 1, local > peer);
        let d = &self.trusted[peer];
        plan.placement = (!plan.links.is_empty()).then_some((d.edge, d.pos));
    }
    pub(super) fn sync_placement(&mut self, local: &Id, peer: &Id) {
        if self.panels.get(peer).is_some_and(|p| !p.links.is_empty()) {
            self.revise(local, peer)
        }
    }
    pub(super) fn excluded(&self, id: &str) -> bool {
        self.panels
            .values()
            .any(|p| p.links.iter().any(|l| l.local == id && l.on_peer))
    }
}
impl Snapshot {
    pub fn panel(&self, id: &str) -> Option<(&Device, &PanelLink)> {
        self.devices.iter().find_map(|d| {
            self.panels
                .get(&d.id)?
                .links
                .iter()
                .find(|l| l.local == id)
                .map(|l| (d, l))
        })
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
    pub(super) fn configure_panel(
        &mut self,
        local: &Id,
        peer: &Id,
        screen: String,
        target: Option<(String, bool)>,
    ) -> Result<()> {
        let mut next = self.vault.clone();
        let dev = next.trusted.get(peer).ok_or("unknown peer")?;
        let plan = next.panels.entry(peer.clone()).or_default();
        plan.links.retain(|l| l.local != screen);
        if let Some((remote, on_peer)) = target {
            if !self.local_displays.iter().any(|d| d.id == screen)
                || !dev.displays.iter().any(|d| d.id == remote)
                || plan.links.iter().any(|l| l.remote == remote)
            {
                return Err("invalid or already linked display".into());
            }
            plan.links.push(PanelLink {
                local: screen.clone(),
                remote,
                on_peer,
            });
            if dev
                .displays
                .iter()
                .all(|d| plan.links.iter().any(|l| l.remote == d.id && !l.on_peer))
            {
                return Err("keep one visible display per computer".into());
            }
            next.local_hidden_displays.remove(&screen);
            if self
                .local_displays
                .iter()
                .all(|d| next.excluded(&d.id) || next.local_hidden_displays.contains(&d.id))
                || next
                    .panels
                    .iter()
                    .any(|(id, p)| id != peer && p.links.iter().any(|l| l.local == screen))
            {
                return Err("invalid physical display assignment".into());
            }
        }
        // The old canvas offset includes the duplicate output. Keeping it
        // after a merge can leave a gap with no usable seam.
        next.trusted.get_mut(peer).unwrap().pos = None;
        next.revise(local, peer);
        if !next.panels[peer].valid() {
            return Err("invalid panel plan".into());
        }
        self.persist(next)
    }
}
