//! One local edit, in memory only. Never restore a Vault, credentials or grants.
use super::*;
use std::sync::atomic::{AtomicU64, Ordering};
static NEXT: AtomicU64 = AtomicU64::new(1);

#[derive(PartialEq)]
struct Placement {
    edge: Edge,
    pos: Option<(i32, i32)>,
    hidden: bool,
    screens: BTreeMap<Id, bool>,
}
#[derive(PartialEq)]
struct Arrangement {
    hidden: BTreeSet<Id>,
    peers: BTreeMap<Id, Placement>,
}
impl Arrangement {
    fn read(v: &Vault) -> Self {
        Self {
            hidden: v.local_hidden_displays.clone(),
            peers: v
                .trusted
                .iter()
                .map(|(id, d)| {
                    (
                        id.clone(),
                        Placement {
                            edge: d.edge,
                            pos: d.pos,
                            hidden: d.hidden,
                            screens: d
                                .displays
                                .iter()
                                .map(|s| (s.id.clone(), s.hidden))
                                .collect(),
                        },
                    )
                })
                .collect(),
        }
    }
}
pub(super) struct Checkpoint {
    pub token: u64,
    before: Arrangement,
    after: Arrangement,
    local: Vec<DisplayInfo>,
}
impl Hub {
    pub(super) fn save_arrangement(&mut self, next: Vault) -> Result<()> {
        let before = Arrangement::read(&self.vault);
        let after = Arrangement::read(&next);
        if before == after {
            return self.persist_arrangement(next);
        }
        self.persist_arrangement(next)?;
        self.undo = Some(Checkpoint {
            token: NEXT.fetch_add(1, Ordering::Relaxed),
            before,
            after,
            local: self.local_displays.clone(),
        });
        Ok(())
    }
    pub(super) fn undo_arrangement(&mut self, local: &Id, token: u64) -> Result<()> {
        let Some(u) = self.undo.as_ref().filter(|u| u.token == token) else {
            return Ok(());
        };
        if u.local != self.local_displays || u.after != Arrangement::read(&self.vault) {
            self.undo = None;
            return Err("layout changed".into());
        }
        let mut next = self.vault.clone();
        next.local_hidden_displays.clone_from(&u.before.hidden);
        for (id, prev) in &u.before.peers {
            let d = next.trusted.get_mut(id).ok_or("missing device")?;

            let after = &u.after.peers[id];
            (d.edge, d.pos, d.hidden) = (prev.edge, prev.pos, prev.hidden);
            for screen in &mut d.displays {
                screen.hidden = prev.screens[&screen.id];
            }
            if (prev.edge, prev.pos) != (after.edge, after.pos) {
                next.sync_placement(local, id);
            }
        }
        self.persist_arrangement(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn later_edit_and_failed_save_do_not_restore_stale_positions() {
        let mut vault = Vault::new().unwrap();
        let id = String::from("desktop");
        vault.trusted.insert(
            id.clone(),
            TrustedDevice {
                name: id.clone(),
                os: "windows".into(),
                edge: Edge::Right,
                pos: None,
                hidden: false,
                displays: vec![],
            },
        );
        let mut h = Hub::new(vault, |_| Ok(()));
        let local = String::from("mac");
        h.place_peer(&local, &id, Edge::Left, None).unwrap();
        let token = h.undo.as_ref().unwrap().token;
        h.save = |_| Err("read only".into());
        assert!(h.undo_arrangement(&local, token).is_err());
        assert_eq!(h.vault.trusted[&id].edge, Edge::Left);
        h.save = |_| Ok(());
        let mut next = h.vault.clone();
        next.trusted.get_mut(&id).unwrap().edge = Edge::Top;
        h.persist(next).unwrap();
        h.undo_arrangement(&local, token).unwrap();
        assert_eq!(h.vault.trusted[&id].edge, Edge::Top);
        assert!(h.undo.is_none());
    }
}
