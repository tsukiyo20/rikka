//! Reconcile live input sessions with local permissions and the negotiated peer layout.
use super::*;

impl Hub {
    pub(super) fn stop_share(&mut self) {
        self.shares.clear();
    }
    pub(super) fn reconcile(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        self.drive_switch(local, tasks);
        self.poll_kvm_delegate(tasks);
        self.sync_kvm_relay();
        self.poll_kvm_window_restore(local, tasks);
        let was_running = self.scene.is_some();
        self.advance_scene(local, tasks);
        if was_running && self.scene.is_none() {
            self.automation.scene_finished(self.switch_status);
        }
        let s = self.snapshot(local);
        clipboard::set_excluded_apps(&s.options.clipboard_excluded_apps);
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
                s.options.clipboard_mode == ClipboardMode::AutoSync,
                &self.clip_changed,
            );
            let layout = Layout {
                edge_drop: Some(s.options.edge_drag_drop),
                lazy_files: cfg!(any(windows, target_os = "macos")),
                lazy_clip: cfg!(any(windows, target_os = "macos")),
                continuous: s.options.edge_drag_drop
                    && s.options
                        .drop_destinations
                        .get(id)
                        .map_or(s.options.edge_drag_drop, |d| {
                            *d == DropDestination::Continuous
                        }),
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
                extended_mouse: true,
                extended_gestures: true,
                audio_want: s.options.audio_routes.get(id).map(String::as_str)
                    == Some(local.id.as_str())
                    && d.trusted,
                audio_allow: !s.options.audio_block_send.contains(id) && d.trusted,
                audio_supported: self.audio.capture_supported(),
                audio_opus: true,
                audio_lossless: s.options.audio_mode == AudioMode::LosslessPcm,
                audio_mode_rev: s.options.audio_mode_rev,
                audio_sink: s.options.audio_sink.clone(),
                audio_sink_rev: s.options.audio_sink_rev,
                audio_routes: s.options.audio_routes.clone(),
                audio_routes_rev: s.options.audio_routes_rev,
                key_remap_profiles: s.options.key_remap_profiles.clone(),
                wallpapers: true,
                relay,
                app_version: local.app_version.clone(),
                neighbors: s
                    .devices
                    .iter()
                    .filter(|o| {
                        o.id != *id
                            && o.trusted
                            && !o.hidden
                            && o.pos.is_some()
                            && !(!o.displays.is_empty() && o.displays.iter().all(|v| v.hidden))
                    })
                    .filter_map(|o| Some((o.id.clone(), *positions.get(&o.id)?)))
                    .take(32)
                    .collect(),
                keyboard: s.keyboard,
                plan: self.vault.panels.get(id).cloned().unwrap_or_default(),
                introduced: s.options.introductions.get(id).cloned().unwrap_or_default(),
                lock_epoch: a.screen.legacy_out,
                remote_lock: Some(!s.options.block_lock.contains(id)),
                auto_game: self.automation.auto_game_mode,
                locate_epoch: a.locate_out,
                enabled: s.share_enabled
                    && !d.hidden
                    && a.recovery.waiting.is_none()
                    && a.pending_layout.is_none()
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
            a.announce_pending = false;
            if *previous != layout {
                match tx.try_send(layout.clone()) {
                    Ok(()) => *previous = layout,
                    Err(mpsc::error::TrySendError::Full(_))
                        if layout.only_displays_changed(previous) =>
                    {
                        // A later maintenance pass publishes the newest bounds.
                        // Never coalesce a pause, revocation or DDC request.
                        a.announce_pending = true;
                    }
                    Err(_) => {
                        a.conn.close(1u32.into(), b"layout updates stalled");
                        continue;
                    }
                }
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
            let geometry = (
                recovery::extent(&s.local_displays),
                recovery::extent(&d.displays),
            );
            if let Some(old) = self.shares.get_mut(id)
                && (old.restarting || old.geometry != geometry)
            {
                if !old.restarting {
                    self.incidents.push(SessionIncident::GeometryChanged);
                    old.restarting = true;
                    old.stop.stop();
                }
                // Wait for native hooks to unwind before opening the next stream.
                continue;
            }
            let cfg = ShareConfig {
                edge: d.edge,
                hz: a.quality.rate(s.share_config.hz),
            };
            let permissions = |stop: &StopHandle| {
                use std::sync::atomic::Ordering::Release;
                stop.edge_delay_ms.store(
                    if s.options.edge_double_bump {
                        StopHandle::DOUBLE_BUMP
                    } else {
                        s.options.edge_delay_ms.min(2000)
                    },
                    Release,
                );
                stop.edge_modifier
                    .store(s.options.edge_modifier.to_u8(), Release);
                let edge_drop_ready = a.direct.enabled
                    || (s.options.edge_drag_drop && a.files && a.direct.edge_drop != Some(false));
                stop.enable_file_drop(
                    edge_drop_ready && !a.blocks_input && !s.options.block_send.contains(id),
                );
                stop.block_send.store(
                    a.blocks_input
                        || s.options.cursor_locked
                        || self.automation.auto_cursor_lock
                        || s.options.block_send.contains(id),
                    Release,
                );
                stop.block_receive
                    .store(s.options.block_receive.contains(id), Release);
            };
            let session = self.shares.entry(id.clone()).or_insert_with(|| {
                self.seq += 1;
                let generation = self.seq;
                let mut stop = StopHandle::new();
                stop.drop_changed = self.drop_changed.clone();
                stop.input_ready = self.input_ready.clone();
                stop.kvm_trigger = self.kvm_trigger.clone();
                stop.peer_switch_trigger = self.peer_switch_trigger.clone();
                stop.on_audio_datagram = Some(self.audio.sink_for(id.clone()));
                permissions(&stop);
                stop.focus = self.focus.clone();
                stop.handoff = a.handoff;
                stop.extended_keys = a.extended_keys;
                stop.extended_mouse = a.extended_mouse;
                stop.extended_gestures = a.extended_gestures;
                stop.peer_mac = d.os == "macos";
                *stop.routes.write().unwrap() = Some(routes.clone());
                let runner = self.run_share;
                let conn = a.conn.clone();
                let initiator = local.id < *id;
                let token = stop.clone();
                let peer = id.clone();
                let task = tasks.spawn(async move {
                    let err = match runner(conn, initiator, cfg, token).await {
                        Ok(()) => InputFailure::Ended,
                        Err(e) => {
                            let kind = InputFailure::classify(&e);
                            tracing::warn!(
                                peer = %peer,
                                generation,
                                ?kind,
                                error = %e,
                                "input sharing session ended with error"
                            );
                            kind
                        }
                    };
                    Event::ShareEnded(peer, generation, err)
                });
                ShareSession {
                    task: task.id(),
                    generation,
                    stop,
                    geometry,
                    restarting: false,
                    started: Instant::now(),
                }
            });
            permissions(&session.stop);
            session
                .stop
                .set_fullscreen(s.options.fullscreen && !self.automation.fullscreen_bypass);

            session
                .stop
                .peer_drag
                .store(a.direct.preview, std::sync::atomic::Ordering::Release);
            session.stop.forward_gestures.store(
                s.options.forward_gestures,
                std::sync::atomic::Ordering::Release,
            );
            session.stop.mac_shortcuts.store(
                s.mac_shortcuts && s.can_map_mac(d),
                std::sync::atomic::Ordering::Release,
            );
            session.stop.invert_scroll.store(
                s.options.invert_scroll.contains(id),
                std::sync::atomic::Ordering::Release,
            );
            let remap_profile = s.options.local_key_remap_profile();
            let cross_os = !d.os.is_empty() && d.os != std::env::consts::OS;
            let effective_remaps = if remap_profile.scope == KeyRemapScope::AllPeers || cross_os {
                remap_profile.rules
            } else {
                Vec::new()
            };
            if let Ok(mut remaps) = session.stop.key_remaps.write()
                && *remaps != effective_remaps
            {
                *remaps = effective_remaps;
            }
            let parsed_switch = rikka_input::SwitchChord::parse(&s.options.switch_shortcut);
            if let Ok(mut chord) = session.stop.switch_chord.write()
                && *chord != parsed_switch
            {
                *chord = parsed_switch;
            }
            let parsed_peers: Vec<(Option<String>, rikka_input::SwitchChord)> = s
                .options
                .peer_shortcuts
                .iter()
                .filter_map(|(peer_id, raw)| {
                    let chord = rikka_input::SwitchChord::parse(raw)?;
                    let target = if peer_id == id {
                        None
                    } else {
                        Some(peer_id.clone())
                    };
                    Some((target, chord))
                })
                .collect();
            if let Ok(mut chords) = session.stop.peer_chords.write()
                && *chords != parsed_peers
            {
                *chords = parsed_peers;
            }
            let parsed_kvm = rikka_input::SwitchChord::parse(&s.options.kvm_shortcut);
            if let Ok(mut chord) = session.stop.kvm_chord.write()
                && *chord != parsed_kvm
            {
                *chord = parsed_kvm;
            }
            session.stop.game.store(
                s.keyboard && a.game && s.options.game.contains(id),
                std::sync::atomic::Ordering::Release,
            );
            session.stop.auto_game.store(
                s.keyboard && a.game && a.auto_game && s.options.game.contains(id),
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
        self.reconcile_audio(local);
    }
}
