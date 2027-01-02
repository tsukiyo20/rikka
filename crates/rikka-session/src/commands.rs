//! Desktop commands and dispatch. Reconcile live sessions after changes to saved state.
use super::*;

#[derive(Clone, Debug)]
pub enum Command {
    SetupDone(bool),
    ResumeStartup,
    RetryInput,
    ExportSettings(std::path::PathBuf),
    ImportSettings(std::path::PathBuf),
    ConfirmImport(bool),
    File(Id, FileAction),
    Automation(AutomationEdit),
    Monitor {
        generation: u64,
        peer: Id,
        expected: PanelPlan,
        screen: String,
        grant: Option<bool>,
    },
    Pair(Id),
    /// Directly dial a peer by IP/hostname (optional `:port`, defaults to 24810)
    /// when mDNS is unavailable (VLANs, corporate Wi-Fi, VPN/Tailscale).
    ConnectAddress(String),
    WakePeer(Id),
    /// Let two paired, connected computers connect to each other without a code.
    Introduce(Id, Id),
    Allow(Id, u64),
    Cancel(Id, u64),
    Forget(Id),
    SetRelay(Option<Id>),
    SavePreset(String),
    ApplyPreset(String),
    ActivatePreset(String),
    PinPreset(String, bool),
    RenamePreset(String, String),
    SwitchPreset(Scene),
    Windows(String, WindowAction),
    BindPreset(String, u8),
    DeletePreset(String),
    SetCorners(bool),
    SetEdgeDelayMs(u16),
    SetEdgeDoubleBump,
    SetEdgeModifier(EdgeModifier),
    SetFullscreen(bool),
    AddFullscreenIgnoredApp(AppIdentity),
    RemoveFullscreenIgnoredApp(String),
    SetCursorLock(bool),
    SetSyncLock(bool),
    SetRemoteLock(Id, bool),
    LocalScreenUnlocked,
    /// Emitted by the OS power/session listener when this computer locks.
    LocalScreenLocked,
    /// Immediately lock all connected peers and this computer.
    LockAllPeers,
    DismissLockResults,
    SetForwardGestures(bool),
    SetAutoClipboard(bool),
    SetSendInput(Id, bool),
    SetReceiveInput(Id, bool),
    CopyPointer {
        source: Id,
        targets: Vec<Id>,
        os: String,
    },
    SetSpeed(Id, u16),
    SetInvertScroll(Id, bool),
    SetGame(Id, bool),
    SetClipboard(Id, bool),
    SetClipboardMode(ClipboardMode),
    SetRemotePasteShortcut(String),
    ApplyRemoteClipboard {
        peer: Option<Id>,
        plain_text: bool,
        as_file: bool,
    },
    AddClipboardExcludedApp(AppIdentity),
    RemoveClipboardExcludedApp(String),
    SetAudioRoute {
        source: Id,
        target: Option<Id>,
    },
    SetAudioSink(Option<Id>),
    SetAudioReceive(Id, bool),
    SetAudioAllowSend(Id, bool),
    SetAudioVolume(Id, u16),
    SetAudioMuted(Id, bool),
    SetAudioMode(AudioMode),
    SetAudioMuteLocal(bool),
    ToggleMediaPlayPause(Id),
    SetDropDestination(Id, DropDestination),
    SetIslandDestination(DropDestination),
    SetDirectFiles(Id, bool),
    SetEdgeDragDrop(bool),
    SetConfirmFiles(Id, bool),
    SetIslandEnabled(bool),
    SetIslandShortcut(String),
    SetIslandAutoHideSecs(u32),
    SetIslandAudioLive(bool),
    SetTelemetryRetentionDays(u16),
    ClearTelemetryHistory(Option<Id>),
    SetSwitchShortcut(String),
    SetPeerShortcut(Id, String),
    SetLocateCursor(bool),
    SetLocateCursorShortcut(String),
    LocateCursor,
    SwitchNextPeer,
    SwitchToPeer(Id),
    SetKvmShortcut(String),
    SetKvmAutoRelay(bool),
    CycleKvm(Option<Id>),
    SetKeyRemaps(Vec<KeyRemap>),
    SetKeyRemapScope(KeyRemapScope),
    SetKeyboard(bool),
    SetMacShortcuts(bool),
    SetShareEnabled(bool),
    SetAllPaused(bool),
    RetryPermissions,
    SetShareConfig(ShareConfig),
    SetPeerEdge(Id, Edge),
    SetPeerPosition(Id, i32, i32, Edge),
    SetPeerHidden(Id, bool),
    SetHideOffline(bool),
    SetDisplayHidden {
        peer_id: Option<Id>,
        display_id: String,
        hidden: bool,
    },
    EditPanel {
        peer: Id,
        expected: PanelPlan,
        edit: PanelEdit,
    },
    ConfigurePanel {
        peer: Id,
        screen: String,
        target: Option<(String, bool)>,
    },
    ReportLocalDisplays(Vec<DisplayInfo>),
    ReportLocalWallpapers(BTreeMap<String, std::path::PathBuf>),
    ProbeResults(Vec<(String, Probe)>),
    SetBetaUpdates(bool),
    SetThemeMode(ThemeMode),
    SetCliEnabled(bool),
    SetVerboseInput(bool),
    SetLanguage(LanguagePref),
    ResetLayout,
    UndoLayout(u64),
    ReleaseFocus,
    Scan,
    Shutdown,
    #[cfg(test)]
    Disconnect,
}

impl Hub {
    pub(super) fn command(&mut self, cmd: Command, local: &Arc<Local>, tasks: &mut JoinSet<Event>) {
        match cmd {
            Command::ProbeResults(_)
            | Command::LocalScreenLocked
            | Command::LocalScreenUnlocked
            | Command::DismissLockResults
            | Command::ReportLocalDisplays(_)
            | Command::ReportLocalWallpapers(_) => {}
            // A language change re-renders the current notice. A successful
            // retry of a failed language change should clear its own error.
            Command::SetLanguage(_) if self.notice != Some(SessionNotice::LanguageNotSaved) => {}
            _ => self.notice = None,
        }
        if (self.scene.is_some() || self.switch_job.is_some() || self.kvm_delegate.is_some())
            && matches!(
                cmd,
                Command::Monitor { .. }
                    | Command::CycleKvm(_)
                    | Command::SwitchPreset(_)
                    | Command::ApplyPreset(_)
                    | Command::ActivatePreset(_)
                    | Command::RenamePreset(..)
                    | Command::DeletePreset(_)
                    | Command::SavePreset(_)
                    | Command::SetPeerPosition(..)
                    | Command::SetPeerEdge(..)
                    | Command::SetPeerHidden(..)
                    | Command::SetDisplayHidden { .. }
                    | Command::ConfigurePanel { .. }
                    | Command::EditPanel { .. }
                    | Command::ResetLayout
                    | Command::UndoLayout(_)
            )
        {
            return;
        }
        if matches!(
            cmd,
            Command::ApplyPreset(_)
                | Command::ActivatePreset(_)
                | Command::SwitchPreset(_)
                | Command::Windows(..)
                | Command::Monitor { grant: None, .. }
                | Command::CycleKvm(_)
                | Command::EditPanel { .. }
                | Command::ConfigurePanel { .. }
                | Command::ResetLayout
                | Command::UndoLayout(_)
                | Command::SetPeerPosition(..)
                | Command::SetPeerEdge(..)
                | Command::SetPeerHidden(..)
                | Command::SetDisplayHidden { .. }
        ) {
            self.automation.manual();
        }
        match cmd {
            Command::SetAllPaused(paused) => {
                if paused {
                    self.pause_all();
                }
                let mut next = self.vault.clone();
                next.options.all_paused = paused;
                if self.commit(next, paused).is_ok() && !paused {
                    self.protection.review = false;
                    if self.protection.mark(false).is_err() {
                        self.protection.dirty = true;
                    }
                }
            }
            Command::RetryPermissions => self.retry_permissions(),
            Command::ResumeStartup => return,
            Command::RetryInput => {
                self.retry_inputs();
            }
            Command::ReleaseFocus => {
                self.focus.release_all();
                return;
            }
            Command::SwitchNextPeer => {
                if self
                    .shares
                    .values()
                    .any(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                {
                    self.focus.release_all();
                    if self.vault.options.locate_cursor {
                        self.cursor_locate_seq = self.cursor_locate_seq.wrapping_add(1);
                    }
                    return;
                }
                let eligible: Vec<Id> = self
                    .shares
                    .iter()
                    .filter(|(_, s)| {
                        s.stop.can_send() && s.stop.ready.load(std::sync::atomic::Ordering::Acquire)
                    })
                    .map(|(id, _)| id.clone())
                    .collect();
                if eligible.is_empty() {
                    return;
                }
                let next_idx = self
                    .last_switched
                    .as_ref()
                    .and_then(|last| eligible.iter().position(|id| id == last))
                    .map(|i| (i + 1) % eligible.len())
                    .unwrap_or(0);
                let target = eligible[next_idx].clone();
                self.last_switched = Some(target.clone());
                if let Some(session) = self.shares.get(&target) {
                    session.stop.trigger_enter();
                }
                if self.vault.options.locate_cursor
                    && let Some(active) = self.live.get_mut(&target)
                {
                    active.locate_out = active.locate_out.wrapping_add(1);
                    self.reconcile(local, tasks);
                }
                return;
            }
            Command::SwitchToPeer(target) => {
                let already_on_target = self
                    .shares
                    .get(&target)
                    .is_some_and(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire));
                if already_on_target {
                    self.focus.release_all();
                    if self.vault.options.locate_cursor {
                        self.cursor_locate_seq = self.cursor_locate_seq.wrapping_add(1);
                    }
                    return;
                }
                if self
                    .shares
                    .values()
                    .any(|s| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                {
                    self.focus.release_all();
                }
                if let Some(session) = self.shares.get(&target)
                    && session.stop.can_send()
                    && session
                        .stop
                        .ready
                        .load(std::sync::atomic::Ordering::Acquire)
                {
                    self.last_switched = Some(target.clone());
                    session.stop.trigger_enter();
                    if self.vault.options.locate_cursor
                        && let Some(active) = self.live.get_mut(&target)
                    {
                        active.locate_out = active.locate_out.wrapping_add(1);
                        self.reconcile(local, tasks);
                    }
                }
                return;
            }
            Command::LocateCursor => {
                let active_remote = self
                    .shares
                    .iter()
                    .find(|(_, s)| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire))
                    .map(|(id, _)| id.clone());
                if let Some(peer_id) = active_remote {
                    if let Some(active) = self.live.get_mut(&peer_id) {
                        active.locate_out = active.locate_out.wrapping_add(1);
                        self.reconcile(local, tasks);
                    }
                } else {
                    self.cursor_locate_seq = self.cursor_locate_seq.wrapping_add(1);
                }
                return;
            }
            Command::CycleKvm(target) => {
                self.cycle_kvm(local, target, tasks);
            }
            Command::DismissLockResults => {
                self.locks.results.retain(|_, r| *r == LockResult::Pending);
                return;
            }
            Command::LocalScreenLocked => self.os_locked(tasks),
            Command::LocalScreenUnlocked => self.os_unlocked(tasks),
            Command::LockAllPeers => self.broadcast_lock(true, tasks),
            Command::ExportSettings(path) => {
                if matches!(
                    self.backup_status,
                    BackupStatus::Busy | BackupStatus::Confirm
                ) {
                    return;
                }
                self.backup_status = BackupStatus::Busy;
                let prefs = backup::Preferences::from_vault(&self.vault);
                tasks.spawn_blocking(move || Event::Backup(prefs.save(&path).map(|_| None)));
                return;
            }
            Command::ImportSettings(path) => {
                if matches!(
                    self.backup_status,
                    BackupStatus::Busy | BackupStatus::Confirm
                ) {
                    return;
                }
                self.backup_status = BackupStatus::Busy;
                tasks.spawn_blocking(move || {
                    Event::Backup(backup::Preferences::load(&path).map(Some))
                });
                return;
            }
            Command::ConfirmImport(apply) => {
                let Some(prefs) = self.pending_import.take() else {
                    return;
                };
                self.backup_status = BackupStatus::Idle;
                if !apply {
                    return;
                }
                let mut next = self.vault.clone();
                prefs.apply(&mut next);
                if self.persist(next).is_err() {
                    self.backup_status = BackupStatus::Failed;
                    return;
                }
                self.backup_status = BackupStatus::Restored;
                self.retry_inputs();
            }
            Command::Automation(edit) => self.edit_automation(edit),
            Command::Windows(name, action) => self.window_command(local, name, action, tasks),
            Command::SwitchPreset(scene) => self.start_scene(&local.id, scene),
            Command::Monitor {
                generation,
                peer,
                expected,
                screen,
                grant,
            } => {
                if self
                    .live
                    .get(&peer)
                    .is_some_and(|a| a.generation == generation)
                {
                    self.switch_command(peer, expected, screen, grant, tasks)
                }
            }
            Command::Pair(id) => self.dial(local, id, true, tasks),
            Command::ConnectAddress(raw) => {
                if self.vault.options.all_paused {
                    return;
                }
                let Some((host, port)) = wire::parse_connect_target(&raw) else {
                    self.notice = Some(SessionNotice::InvalidAddress);
                    return;
                };
                let local = local.clone();
                tasks.spawn(async move {
                    let link = match timeout(Duration::from_secs(9), async {
                        let mut targets: Vec<std::net::SocketAddr> =
                            tokio::net::lookup_host((host.as_str(), port))
                                .await
                                .map_err(|err| format!("DNS lookup failed: {err}"))?
                                .collect();
                        // Prefer IPv4 first on dual-stack hosts, falling back seamlessly to IPv6.
                        targets.sort_by_key(|a| !a.is_ipv4());
                        targets.truncate(4);
                        if targets.is_empty() {
                            return Err("no address resolved".to_owned());
                        }
                        let mut last_err = String::new();
                        for target in targets {
                            match local.dial_direct(target, None, true).await {
                                Ok(link) => return Ok(link),
                                Err(err) => {
                                    last_err = format!("QUIC direct dial to {target} failed: {err}")
                                }
                            }
                        }
                        Err(last_err)
                    })
                    .await
                    {
                        Ok(Ok(link)) => Some(link),
                        Ok(Err(err)) => {
                            tracing::warn!(host = %host, port, error = %err, "direct IP connect failed");
                            None
                        }
                        Err(_) => {
                            tracing::warn!(host = %host, port, "direct IP connect timed out");
                            None
                        }
                    };
                    Event::DirectDialed(link)
                });
            }
            Command::WakePeer(id) => {
                if let Some(mac) = self
                    .vault
                    .options
                    .wake_macs
                    .get(&id)
                    .and_then(|raw| wol::parse_mac(raw))
                {
                    self.retry.remove(&id);
                    tasks.spawn_blocking(move || {
                        wol::send(mac);
                        Event::SceneWake
                    });
                }
            }
            Command::Introduce(a, b) => {
                if self.introduce(&a, &b).is_err() {
                    self.notice = Some(SessionNotice::IntroductionFailed);
                }
            }
            Command::Allow(id, n) => {
                if let Some(a) = self.live.get_mut(&id).filter(|a| a.generation == n)
                    && let Some(tx) = a.permit.take()
                {
                    a.state = State::Waiting(n);
                    let _ = tx.send(());
                }
            }
            Command::Cancel(id, n) => {
                if self.live.get(&id).is_some_and(|a| {
                    a.generation == n && matches!(a.state, State::Waiting(..) | State::Confirm(..))
                }) {
                    self.live.remove(&id);
                }
            }
            Command::File(id, FileAction::Enter(n, uris)) => {
                self.file_hover(&id, n, true);
                if let Some(a) = self
                    .live
                    .get_mut(&id)
                    .filter(|a| a.generation == n && a.direct.hover)
                {
                    a.direct.uris = Some(uris);
                }
            }
            Command::File(id, FileAction::Hover(n, on)) => {
                self.file_hover(&id, n, on);
            }
            Command::File(id, action @ FileAction::EdgeDrop(n, _)) => {
                if self.live.get(&id).is_some_and(|a| a.generation == n)
                    && self
                        .shares
                        .get(&id)
                        .is_some_and(|s| s.stop.drop_zone().is_some())
                {
                    if !self.finish_drag(&id, &action) {
                        let peer = &self.live[&id].direct;
                        if peer.enabled
                            || (self.vault.options.edge_drag_drop && peer.edge_drop == Some(true))
                        {
                            self.file_action(id.clone(), action);
                        } else if self.vault.options.edge_drag_drop
                            && peer.edge_drop.is_none()
                            && let FileAction::EdgeDrop(_, uris) = action
                        {
                            self.file_action(id.clone(), FileAction::Drop(uris));
                        }
                    }
                    self.file_hover(&id, n, false);
                }
            }
            Command::File(id, action) => {
                self.file_action(id, action);
                return;
            }
            Command::Forget(id) => {
                self.shares.remove(&id);
                self.files.remove(&id);
                self.live.remove(&id);
                self.dialing.remove(&id);
                if self.remove_trusted(&local.id, &id).is_err() {
                    self.notice = Some(SessionNotice::UnpairNotSaved)
                }
            }
            cmd @ (Command::SetRelay(_)
            | Command::SavePreset(_)
            | Command::BindPreset(..)
            | Command::PinPreset(..)
            | Command::RenamePreset(..)
            | Command::ActivatePreset(_)
            | Command::ApplyPreset(_)
            | Command::DeletePreset(_)) => {
                let apply = if let Command::ApplyPreset(name) | Command::ActivatePreset(name) = &cmd
                {
                    Some(name.clone())
                } else {
                    None
                };
                if let Err(err) = self.workspace(&local.id, cmd) {
                    self.notice = Some(err);
                } else if let Some(name) = apply {
                    self.window_command(local, name, WindowAction::Restore, tasks);
                }
            }
            cmd @ (Command::SetupDone(_)
            | Command::SetCorners(_)
            | Command::SetEdgeDelayMs(_)
            | Command::SetEdgeDoubleBump
            | Command::SetEdgeModifier(_)
            | Command::SetFullscreen(_)
            | Command::AddFullscreenIgnoredApp(_)
            | Command::RemoveFullscreenIgnoredApp(_)
            | Command::SetCursorLock(_)
            | Command::SetRemoteLock(..)
            | Command::SetSyncLock(_)
            | Command::SetForwardGestures(_)
            | Command::SetAutoClipboard(_)
            | Command::SetSendInput(..)
            | Command::SetReceiveInput(..)
            | Command::CopyPointer { .. }
            | Command::SetSpeed(..)
            | Command::SetInvertScroll(..)
            | Command::SetGame(..)
            | Command::SetDropDestination(..)
            | Command::SetIslandDestination(_)
            | Command::SetDirectFiles(..)
            | Command::SetEdgeDragDrop(_)
            | Command::SetConfirmFiles(..)
            | Command::SetIslandEnabled(_)
            | Command::SetIslandShortcut(_)
            | Command::SetIslandAutoHideSecs(_)
            | Command::SetIslandAudioLive(_)
            | Command::SetSwitchShortcut(_)
            | Command::SetPeerShortcut(..)
            | Command::SetLocateCursor(_)
            | Command::SetLocateCursorShortcut(_)
            | Command::SetKvmShortcut(_)
            | Command::SetKvmAutoRelay(_)
            | Command::SetKeyRemaps(_)
            | Command::SetKeyRemapScope(_)
            | Command::SetClipboard(..)
            | Command::SetClipboardMode(_)
            | Command::SetRemotePasteShortcut(_)
            | Command::AddClipboardExcludedApp(_)
            | Command::RemoveClipboardExcludedApp(_)
            | Command::SetAudioRoute { .. }
            | Command::SetAudioSink(_)
            | Command::SetAudioReceive(..)
            | Command::SetAudioAllowSend(..)
            | Command::SetAudioVolume(..)
            | Command::SetAudioMuted(..)
            | Command::SetAudioMode(_)
            | Command::SetAudioMuteLocal(_)) => {
                if !self.update_options(cmd, &local.id) {
                    return;
                }
            }
            Command::SetTelemetryRetentionDays(days) => {
                if !self.update_options(Command::SetTelemetryRetentionDays(days), &local.id) {
                    return;
                }
                let retention = self.vault.options.telemetry_retention_days;
                tokio::task::spawn_blocking(move || {
                    if let Err(err) = telemetry::prune_or_clear_db(retention, None) {
                        tracing::warn!(error = %err, "failed to prune telemetry db");
                    }
                });
            }
            Command::ClearTelemetryHistory(peer_id) => {
                self.telemetry.clear_peer(peer_id.as_deref());
                tokio::task::spawn_blocking(move || {
                    if let Err(err) = telemetry::prune_or_clear_db(0, peer_id) {
                        tracing::warn!(error = %err, "failed to clear telemetry db");
                    }
                });
                return;
            }
            Command::ApplyRemoteClipboard {
                peer,
                plain_text,
                as_file,
            } => {
                let target = if let Some(id) = peer {
                    self.live.get(&id).and_then(|a| {
                        a.clip
                            .remote_payload()
                            .map(|data| (a.clip.board.clone(), data))
                    })
                } else {
                    self.live
                        .values()
                        .filter_map(|a| {
                            let preview = a.clip.remote_preview()?;
                            let data = a.clip.remote_payload()?;
                            Some((preview.updated_at_ms, a.clip.board.clone(), data))
                        })
                        .max_by_key(|(ts, _, _)| *ts)
                        .map(|(_, board, data)| (board, data))
                };
                if let Some((board, data)) = target {
                    tokio::spawn(async move {
                        if let Err(err) = board.import_cached(data, plain_text, as_file).await {
                            tracing::warn!(error = %err, "failed to apply remote clipboard");
                        }
                    });
                }
                return;
            }
            Command::SetMacShortcuts(enabled) => {
                let mut next = self.vault.clone();
                next.mac_shortcuts = enabled;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::MacMappingNotSaved);
                }
            }
            Command::SetKeyboard(enabled) => {
                let mut next = self.vault.clone();
                next.keyboard = enabled;
                if self.commit(next, !enabled).is_err() {
                    self.notice = Some(SessionNotice::KeyboardNotSaved);
                }
            }
            Command::SetShareEnabled(enabled) => {
                let mut next = self.vault.clone();
                if !enabled {
                    self.stop_share();
                }
                next.share_enabled = enabled;
                if self.commit(next, !enabled).is_err() {
                    self.notice = Some(SessionNotice::SharingToggleNotSaved);
                    if !enabled {
                        self.reconcile(local, tasks);
                    }
                    return;
                }
                self.retry_inputs();
            }
            Command::SetShareConfig(config) => {
                if config.hz != 0 && ShareConfig::new(config.edge, config.hz).is_err() {
                    return;
                }
                if self.vault.share_config != config {
                    let mut next = self.vault.clone();
                    next.share_config = config;
                    if self.persist(next).is_err() {
                        self.notice = Some(SessionNotice::SharingNotSaved);
                        return;
                    }
                    self.retry_inputs();
                }
            }
            Command::SetPeerEdge(id, edge) => {
                if self.place_peer(&local.id, &id, edge, None).is_err() {
                    self.notice = Some(SessionNotice::EdgeNotSaved);
                    return;
                }
            }
            Command::SetPeerPosition(id, x, y, edge) => {
                if self.place_peer(&local.id, &id, edge, Some((x, y))).is_err() {
                    self.notice = Some(SessionNotice::PositionNotSaved);
                    return;
                }
            }
            Command::SetPeerHidden(id, hidden) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.hidden = hidden;
                    if self.save_arrangement(next).is_err() {
                        self.notice = Some(SessionNotice::VisibilityNotSaved);
                    }
                }
            }
            Command::SetHideOffline(hide) => {
                let mut next = self.vault.clone();
                next.hide_offline = hide;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::OfflineNotSaved);
                }
            }
            Command::SetDisplayHidden {
                peer_id,
                display_id,
                hidden,
            } => {
                let mut next = self.vault.clone();
                match peer_id {
                    None => {
                        if hidden {
                            next.local_hidden_displays.insert(display_id);
                        } else {
                            next.local_hidden_displays.remove(&display_id);
                        }
                    }
                    Some(id) => {
                        if let Some(dev) = next.trusted.get_mut(&id)
                            && let Some(d) = dev.displays.iter_mut().find(|d| d.id == display_id)
                        {
                            d.hidden = hidden;
                        }
                    }
                }
                if self.save_arrangement(next).is_err() {
                    self.notice = Some(SessionNotice::DisplayNotSaved);
                }
            }
            Command::EditPanel {
                peer,
                expected,
                edit,
            } => {
                if self.edit_panel(&local.id, &peer, &expected, edit).is_err() {
                    self.notice = Some(SessionNotice::WiringNotSaved);
                }
            }
            Command::ConfigurePanel {
                peer,
                screen,
                target,
            } => {
                if self
                    .configure_panel(&local.id, &peer, screen, target)
                    .is_err()
                {
                    self.notice = Some(SessionNotice::LinkConflict);
                }
            }
            Command::ProbeResults(results) => self.refresh_probes(&local.id, results),
            Command::ReportLocalDisplays(displays) => self.report_displays(&local.id, displays),
            Command::ReportLocalWallpapers(sources) => {
                self.report_local_wallpapers(sources, tasks);
                return;
            }
            Command::SetBetaUpdates(enabled) => {
                let mut next = self.vault.clone();
                next.beta_updates = enabled;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::ChannelNotSaved);
                }
            }
            Command::ToggleMediaPlayPause(id) => {
                self.toggle_peer_media_play_pause(&id, tasks);
            }
            Command::SetThemeMode(mode) => {
                let mut next = self.vault.clone();
                next.theme_mode = mode;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::AppearanceNotSaved);
                }
            }
            Command::SetCliEnabled(on) => {
                let mut next = self.vault.clone();
                next.cli_enabled = on;
                // Revocation takes effect even if the database write fails.
                if self.commit(next, !on).is_err() {
                    self.notice = Some(SessionNotice::CliNotSaved);
                }
            }
            Command::SetVerboseInput(on) => {
                let mut next = self.vault.clone();
                next.verbose_input = on;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::DiagnosticsNotSaved);
                } else {
                    rikka_input::set_verbose_diagnostics(on);
                }
            }
            Command::SetLanguage(lang) => {
                let mut next = self.vault.clone();
                next.language = lang;
                if self.persist(next).is_err() {
                    self.notice = Some(SessionNotice::LanguageNotSaved);
                }
            }
            Command::UndoLayout(token) => {
                if self.undo_arrangement(&local.id, token).is_err() {
                    self.notice = Some(SessionNotice::ResetFailed)
                }
            }
            Command::ResetLayout => {
                let mut next = self.vault.clone();
                for dev in next.trusted.values_mut() {
                    dev.pos = None;
                    dev.hidden = false;
                }
                next.local_hidden_displays.clear();
                for id in self.vault.trusted.keys() {
                    next.sync_placement(&local.id, id);
                }
                if self.save_arrangement(next).is_err() {
                    self.notice = Some(SessionNotice::ResetFailed);
                }
            }
            Command::Scan => {
                self.retry.clear();
                self.wol_armed = true;
                self.retry_inputs();
            }
            Command::Shutdown => {
                self.stop_share();
                return;
            }
            #[cfg(test)]
            Command::Disconnect => {
                self.stop_share();
                self.live.clear();
            }
        }
        self.reconcile(local, tasks);
    }
}
