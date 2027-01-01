//! Authenticated connection lifecycle and persistent trust changes.
use super::*;

impl Hub {
    /// A connected, trusted computer introduced `id` to this one.
    pub(super) fn vouched(&self, id: &Id) -> bool {
        self.live.iter().any(|(introducer, a)| {
            a.state == State::Connected
                && self.vault.trusted.contains_key(introducer)
                && a.introduced.contains(id)
        })
    }
    /// Introduced computers this side should dial. The lower ID always dials,
    /// so two introduced computers never race each other.
    pub(super) fn introduced_dials(&self, local: &Id, now: Instant) -> Vec<Id> {
        self.live
            .values()
            .filter(|a| a.state == State::Connected)
            .flat_map(|a| a.introduced.iter())
            .filter(|id| {
                local < *id
                    && !self.vault.trusted.contains_key(*id)
                    && self.found.contains_key(*id)
                    && self.retry.get(*id).is_none_or(|at| *at <= now)
            })
            .cloned()
            .collect::<BTreeSet<_>>()
            .into_iter()
            .collect()
    }
    pub(super) fn introduce(&mut self, a: &Id, b: &Id) -> Result<()> {
        let connected = |id: &Id| {
            self.vault.trusted.contains_key(id)
                && self
                    .live
                    .get(id)
                    .is_some_and(|l| l.state == State::Connected)
        };
        if a == b || !connected(a) || !connected(b) {
            return Err("both computers must be paired and connected".into());
        }
        let mut next = self.vault.clone();
        next.options
            .introductions
            .entry(a.clone())
            .or_default()
            .insert(b.clone());
        next.options
            .introductions
            .entry(b.clone())
            .or_default()
            .insert(a.clone());
        self.persist(next)
    }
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
        self.forget_peer_wallpapers(id);
        next.trusted.remove(id);
        next.options.block_receive.remove(id);
        next.options.block_lock.remove(id);
        next.options.block_send.remove(id);
        next.options.game.remove(id);
        next.options.invert_scroll.remove(id);
        next.options.drop_destinations.remove(id);
        if next.options.direct_files.as_ref() == Some(id) {
            next.options.direct_files = None;
        }
        next.options.clipboard.remove(id);
        next.options.peer_shortcuts.remove(id);
        next.options.ddc_grants.remove(id);
        next.options.ddc_blocked.remove(id);
        next.options.confirm_files.remove(id);
        next.options.wake_macs.remove(id);
        next.options.last_endpoints.remove(id);
        next.options.introductions.remove(id);
        next.options.introductions.retain(|_, set| {
            set.remove(id);
            !set.is_empty()
        });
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
    /// Build a fallback `Peer` from the last cached endpoint so a trusted peer
    /// can be dialed directly even while mDNS is silent (e.g. during sleep).
    pub(super) fn cached_peer(&self, id: &Id) -> Option<Peer> {
        let trusted = self.vault.trusted.get(id)?;
        let cached = self.vault.options.last_endpoints.get(id)?;
        let addrs: Vec<std::net::SocketAddr> = cached
            .addrs
            .iter()
            .filter_map(|raw| raw.parse().ok())
            .take(8)
            .collect();
        if addrs.is_empty() {
            return None;
        }
        // Leave `cert` empty so cached reconnects survive remote restarts with a
        // fresh ephemeral TLS cert; Ed25519 identity is still verified in identify().
        Some(Peer {
            id: id.clone(),
            name: trusted.name.clone(),
            os: trusted.os.clone(),
            protocol_version: wire::PROTOCOL_VERSION,
            app_version: None,
            service: String::new(),
            addrs,
            cert: Vec::new(),
        })
    }

    /// Persist a connected peer's latest LAN/VPN addresses so subsequent
    /// reconnects do not have to wait for mDNS discovery (or work over VPN/IP).
    pub(super) fn remember_endpoint(&mut self, id: &Id, remote_addr: std::net::SocketAddr) {
        let mut addrs: Vec<String> = Vec::new();
        let normalized = wire::normalize_addr(remote_addr);
        if !normalized.ip().is_loopback() && !normalized.ip().is_unspecified() {
            addrs.push(normalized.to_string());
        }
        if let Some(found) = self.found.get(id) {
            for addr in &found.addrs {
                let s = addr.to_string();
                if !addrs.contains(&s) {
                    addrs.push(s);
                }
                if addrs.len() >= 8 {
                    break;
                }
            }
        }
        if addrs.is_empty() {
            return;
        }
        let entry = options::CachedEndpoint {
            addrs,
            cert: String::new(),
        };
        if self.vault.options.last_endpoints.get(id) == Some(&entry) {
            return;
        }
        let mut next = self.vault.clone();
        next.options.last_endpoints.insert(id.clone(), entry);
        let _ = self.persist(next);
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
        let Some(peer) = self
            .found
            .get(&id)
            .cloned()
            .or_else(|| self.cached_peer(&id))
        else {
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
        // A trusted computer the user explicitly connected to this one has
        // already vouched for the peer. Both users consented, no code needed.
        let vouched = link.manual && self.vouched(&id);
        if link.manual
            && !vouched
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
        let state = if link.manual && !vouched {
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
                auto_game: false,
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
                extended_mouse: false,
                extended_gestures: false,
                wallpapers: false,
                audio_want: false,
                audio_allow: false,
                audio_supported: false,
                audio_opus: false,
                audio_lossless: false,
                relay: false,
                app_version: String::new(),
                introduced: Default::default(),
                neighbors: Default::default(),
                screen: Default::default(),
                locate_out: 0,
                locate_in: 0,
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
