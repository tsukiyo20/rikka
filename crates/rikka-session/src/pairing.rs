//! Authenticated connection lifecycle and persistent trust changes.
use super::*;

impl Hub {
    pub(super) fn upsert_trusted(&mut self, id: &Id, name: String) -> Result<()> {
        let mut next = self.vault.clone();
        let os = self
            .found
            .get(id)
            .map(|p| p.os.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| next.trusted.get(id).map(|t| t.os.clone()))
            .unwrap_or_default();
        let existing = next.trusted.get(id).cloned();
        let is_new = existing.is_none();
        let edge = existing.as_ref().map(|t| t.edge).unwrap_or_else(|| {
            // Default placement follows the pairing direction regardless
            // of platform. Existing user placements survive reconnection.
            if self
                .live
                .get(id)
                .is_some_and(|a| a.conn.side() == quinn::Side::Server)
            {
                panels::opposite(next.share_config.edge)
            } else {
                next.share_config.edge
            }
        });
        let pos = existing.as_ref().and_then(|t| t.pos);
        let hidden = existing.as_ref().is_some_and(|t| t.hidden);
        let displays = existing.map(|t| t.displays).unwrap_or_default();
        next.trusted.insert(
            id.clone(),
            TrustedDevice {
                name,
                os,
                edge,
                pos,
                hidden,
                displays,
            },
        );
        if is_new && next.options.auto_clipboard {
            next.options.clipboard.insert(id.clone());
        }
        self.persist(next)
    }
    pub(super) fn remove_trusted(&mut self, local: &Id, id: &Id) -> Result<()> {
        let mut next = self.vault.clone();
        self.history.remove(id);
        next.trusted.remove(id);
        next.options.block_receive.remove(id);
        next.options.block_send.remove(id);
        next.options.game.remove(id);
        next.options.drop_destinations.remove(id);
        if next.options.direct_files.as_ref() == Some(id) {
            next.options.direct_files = None;
        }
        next.options.clipboard.remove(id);
        next.options.ddc_grants.remove(id);
        next.options.ddc_blocked.remove(id);
        next.options.speed.remove(id);
        if let Some(plan) = next.panels.remove(id) {
            for link in plan.links {
                if link.on_peer {
                    next.propagate(local, id, &link.local, false, None);
                }
            }
        }
        if next.relay.as_ref() == Some(id) {
            next.relay = None;
            next.relay_outputs.clear();
        }
        next.presets.retain(|_, p| !p.devices.contains_key(id));
        // Revocation takes effect in memory even on a read-only/full disk.
        // The next successful settings write will retry persisting it.
        self.commit(next, true)
    }
    pub(super) fn dial(
        &mut self,
        local: &Arc<Local>,
        id: Id,
        manual: bool,
        tasks: &mut JoinSet<Event>,
    ) {
        if self.vault.options.all_paused
            || self.live.contains_key(&id)
            || self.dialing.contains_key(&id)
        {
            return;
        }
        let Some(peer) = self.found.get(&id).cloned() else {
            return;
        };
        if peer.protocol_version != wire::PROTOCOL_VERSION {
            return;
        }
        self.seq += 1;
        let n = self.seq;
        self.dialing.insert(id.clone(), n);
        let history = self.history.get(&id).copied().unwrap_or_default();
        let local = local.clone();
        tasks.spawn(async move {
            let link = timeout(
                Duration::from_secs(9),
                local.dial_ranked(&peer, manual, history),
            )
            .await
            .ok()
            .and_then(Result::ok);
            Event::Dialed(id, n, manual, link)
        });
    }
    pub(super) fn attach(&mut self, link: Link, tasks: &mut JoinSet<Event>) {
        const MAX_PENDING_PAIRINGS: usize = 4;
        if self.vault.options.all_paused {
            link.conn.close(0u32.into(), b"paused");
            return;
        }
        let id = link.id.clone();
        if self.live.contains_key(&id) || (!link.manual && !self.vault.trusted.contains_key(&id)) {
            link.conn.close(0u32.into(), b"rejected");
            return;
        }
        if link.manual
            && self
                .live
                .values()
                .filter(|a| matches!(a.state, State::Confirm(..)))
                .count()
                >= MAX_PENDING_PAIRINGS
        {
            link.conn.close(0u32.into(), b"busy");
            return;
        }
        self.seq += 1;
        let n = self.seq;
        let (sender, wait) = oneshot::channel();
        let mut permit = Some(sender);
        let state = if link.manual {
            State::Confirm(n, link.code.clone())
        } else {
            let _ = permit.take().unwrap().send(());
            State::Connecting
        };
        let conn = link.conn.clone();
        self.live.insert(
            id.clone(),
            Active {
                direct: Default::default(),
                files: false,
                ddc: Default::default(),
                source: link.source,
                game: false,
                clip: Default::default(),
                quality: Quality::default(),
                announce: None,
                received_displays: false,
                pending_layout: None,
                announce_pending: false,
                keyboard: false,
                blocks_input: false,
                handoff: false,
                extended_keys: false,
                relay: false,
                app_version: String::new(),
                neighbors: Default::default(),
                willing: false,
                recovery: Default::default(),
                generation: n,
                name: link.name.clone(),
                conn: conn.clone(),
                permit,
                state,
            },
        );
        tasks.spawn(async move {
            let ok = matches!(
                timeout(Duration::from_secs(90), link.approve(wait)).await,
                Ok(Ok(()))
            );
            Event::Approved(id, n, ok)
        });
    }
}
