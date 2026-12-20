//! Reconcile live input sessions with local permissions and the negotiated peer layout.
use super::*;

impl Hub {
    pub(super) fn stop_share(&mut self) {
        self.shares.clear();
    }
    pub(super) fn reconcile(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        self.drive_switch(local, tasks);
        let was_running = self.scene.is_some();
        self.advance_scene(local, tasks);
        if was_running && self.scene.is_none() {
            self.automation.scene_finished(self.switch_status);
        }
        let s = self.snapshot(local);
        self.windows.check(
            &s.local_displays,
            &s.presets,
            self.scene.is_some() || self.switch_job.is_some(),
        );
        self.sync_direct(tasks);
        let positions = s.positions();
        let mut keep = BTreeSet::new();
        for d in s.devices.iter().filter(|d| d.state == State::Connected) {
            let id = &d.id;
            let a = self.live.get_mut(id).unwrap();
            let relay = s.relaying_to(id);
            a.clip.update(
                &a.conn,
                local.id > *id,
                s.options.clipboard.contains(id) && d.trusted,
            );
            let layout = Layout {
                lazy_files: cfg!(any(windows, target_os = "macos")),
                continuous: s.options.drop_destinations.get(id)
                    == Some(&DropDestination::Continuous),
                direct: s.options.direct_files.as_ref() == Some(id),
                drag: a.direct.hover
                    && self
                        .shares
                        .get(id)
                        .is_some_and(|s| s.stop.drop_zone().is_some()),
                files: true,
                ddc: a.ddc.signal(),
                game: s.keyboard && s.options.game.contains(id),
                clipboard: a.clip.local,
                blocks_input: s.options.block_receive.contains(id),
                handoff: true,
                extended_keys: true,
                relay,
                keyboard: s.keyboard,
                plan: self.vault.panels.get(id).cloned().unwrap_or_default(),
                enabled: s.share_enabled
                    && !d.hidden
                    && !a.failed
                    && (relay || s.local_displays.iter().any(|d| !d.hidden)),
                displays: s.local_displays.clone(),
            };
            let enabled = layout.enabled;
            // Preserve pause/resume order even when the user toggles twice
            // before the network worker gets a chance to write.
            let (tx, previous) = a.announce.get_or_insert_with(|| {
                let (tx, rx) = mpsc::channel(16);
                layout::listen(tasks, a.conn.clone(), id.clone(), a.generation);
                layout::announce(tasks, a.conn.clone(), id.clone(), a.generation, rx);
                let _ = tx.try_send(layout.clone());
                (tx, layout.clone())
            });
            if *previous != layout {
                if tx.try_send(layout.clone()).is_err() {
                    a.conn.close(1u32.into(), b"layout updates stalled");
                    continue;
                }
                *previous = layout;
            }
            if !enabled
                || !a.willing
                || (relay && !a.handoff)
                || (!a.relay
                    && d.displays.iter().all(|d| d.hidden)
                    && !self.shares.contains_key(id))
            {
                continue;
            }
            let Some(routes) = positions.get(id).and_then(|&pos| s.routes(d, pos)) else {
                continue;
            };
            keep.insert(id.clone());
            let cfg = ShareConfig {
                edge: d.edge,
                hz: a.quality.rate(s.share_config.hz),
            };
            let permissions = |stop: &StopHandle| {
                use std::sync::atomic::Ordering::Release;
                stop.enable_file_drop(
                    a.direct.enabled && !a.blocks_input && !s.options.block_send.contains(id),
                );
                stop.block_send
                    .store(a.blocks_input || s.options.block_send.contains(id), Release);
                stop.block_receive
                    .store(s.options.block_receive.contains(id), Release);
            };
            let session = self.shares.entry(id.clone()).or_insert_with(|| {
                self.seq += 1;
                let generation = self.seq;
                let mut stop = StopHandle::new();
                stop.drop_changed = self.drop_changed.clone();
                permissions(&stop);
                stop.focus = self.focus.clone();
                stop.handoff = a.handoff;
                stop.extended_keys = a.extended_keys;
                stop.peer_mac = d.os == "macos";
                *stop.routes.write().unwrap() = Some(routes.clone());
                let runner = self.run_share;
                let conn = a.conn.clone();
                let initiator = local.id < *id;
                let token = stop.clone();
                let peer = id.clone();
                tasks.spawn(async move {
                    let err = runner(conn, initiator, cfg, token)
                        .await
                        .err()
                        .map(|e| e.to_string());
                    Event::ShareEnded(peer, generation, err)
                });
                ShareSession { generation, stop }
            });
            permissions(&session.stop);
            session
                .stop
                .fullscreen
                .store(s.options.fullscreen, std::sync::atomic::Ordering::Relaxed);
            session.stop.mac_shortcuts.store(
                s.mac_shortcuts && s.can_map_mac(d),
                std::sync::atomic::Ordering::Release,
            );
            session.stop.game.store(
                s.keyboard && a.game && s.options.game.contains(id),
                std::sync::atomic::Ordering::Release,
            );
            session.stop.keyboard.store(
                s.keyboard && a.keyboard,
                std::sync::atomic::Ordering::Release,
            );
            session
                .stop
                .rate
                .store(cfg.hz, std::sync::atomic::Ordering::Relaxed);
            *session.stop.routes.write().unwrap() = Some(routes);
        }
        self.shares.retain(|id, _| keep.contains(id));
        // Validate drag jobs against the new input permissions and routes.
        self.sync_drags();
    }
}
