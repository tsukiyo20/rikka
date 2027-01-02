//! Read-only projection of discovered peers, live input and saved preferences for the UI.
use super::*;

#[derive(Clone, Default, Debug, PartialEq)]
pub struct Diagnostics {
    pub lazy_files: bool,
    pub continuous: bool,
    pub direct_files: bool,
    pub drop_preview: bool,
    pub drop_zone: Option<rikka_core::topology::Rect>,
    pub files: bool,
    pub remote_lock: Option<bool>,
    pub peer_blocks_input: bool,
    pub peer_willing: bool,
    pub peer_keyboard: bool,
    pub peer_game: bool,
    pub generation: u64,
    pub game_ready: bool,
    pub playing: bool,
    pub path: String,
    pub loss_permille: u32,
    pub peak_inject_us: u32,
    pub clipboard: bool,
    pub peer_audio_allow: bool,
    pub peer_audio_want: bool,
    pub peer_audio_supported: bool,
    pub audio_receiving: bool,
    pub audio_sending: bool,
}
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ShareState {
    #[default]
    Idle,
    Active(Id),
    Paused,
    Unavailable(InputFailure),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub lan_available: Option<bool>,
    pub network_denied: bool,
    pub discovery_running: bool,
    pub recovery: bool,
    pub backup_status: BackupStatus,
    pub transfers: BTreeMap<Id, Transfer>,
    pub automation: AutomationStatus,
    pub remembered: BTreeMap<String, usize>,
    pub window_status: WindowStatus,
    pub shortcuts: BTreeMap<String, u8>,
    pub scenes: BTreeMap<String, Scene>,
    pub progress: Option<Progress>,
    pub grants: BTreeMap<(Id, String), bool>,
    pub switch_status: SwitchStatus,
    pub kvm: Option<KvmState>,
    pub options: Options,
    pub diagnostics: BTreeMap<Id, Diagnostics>,
    pub presets: Vec<String>,
    pub layout_undo: Option<u64>,
    pub current_preset: Option<String>,
    pub pinned: Vec<String>,
    pub layout_only: std::collections::BTreeSet<String>,
    pub relay: Option<Id>,
    pub panels: BTreeMap<Id, PanelPlan>,
    pub local_id: Id,
    pub name: String,
    pub os: String,
    /// Temporary evidence, separate from saved cable assignments and user exclusions.
    pub inferred_inputs: BTreeMap<String, Id>,
    pub local_displays: Vec<DisplayInfo>,
    pub local_wallpapers: BTreeMap<String, std::path::PathBuf>,
    pub peer_wallpapers: BTreeMap<Id, BTreeMap<String, std::path::PathBuf>>,
    pub devices: Vec<Device>,
    /// Explicit placements each connected computer announced for its own peers.
    pub neighbors: BTreeMap<Id, BTreeMap<Id, (i32, i32)>>,
    pub screen_locked: bool,
    pub lock_results: BTreeMap<Id, LockResult>,
    pub notice: Option<SessionNotice>,
    pub permissions_unsaved: bool,
    pub review_permissions: bool,
    pub service_stopped: bool,
    pub ready: bool,
    pub keyboard: bool,
    pub mac_shortcuts: bool,
    pub share_enabled: bool,
    pub share_config: ShareConfig,
    pub receiving_input: bool,
    pub share_state: ShareState,
    pub incidents: Vec<(u64, SessionIncident)>,
    pub hide_offline: bool,
    pub beta_updates: bool,
    pub cli_enabled: bool,
    pub verbose_input: bool,
    pub audio_capture_supported: bool,
    pub audio_sound_active: bool,
    pub now_playing: Option<PeerMedia>,
    pub remote_clips: BTreeMap<Id, RemoteClipPreview>,
    pub cursor_locate_seq: u64,
    pub audio_error: Option<String>,
    pub theme_mode: ThemeMode,
    pub language: LanguagePref,
}
impl Snapshot {
    pub fn can_map_mac(&self, peer: &Device) -> bool {
        peer.trusted
            && peer.state == State::Connected
            && ((self.os == "windows" && peer.os == "macos")
                || (self.os == "macos" && peer.os == "windows"))
    }

    /// Return a clone with high-frequency link telemetry and live media/audio
    /// activity zeroed out so UI pages that do not render live RTT/jitter or
    /// Now Playing badges do not tear down and recreate native controls on
    /// every 2-second telemetry tick or audio pulse.
    pub fn without_live_telemetry(&self) -> Self {
        let mut s = self.clone();
        s.audio_sound_active = false;
        s.now_playing = None;
        s.remote_clips.clear();
        s.cursor_locate_seq = 0;
        for d in &mut s.devices {
            d.rtt_ms = None;
            d.jitter_ms = 0;
            d.effective_hz = 0;
        }
        for diag in s.diagnostics.values_mut() {
            diag.loss_permille = 0;
            diag.peak_inject_us = 0;
            diag.drop_zone = None;
            diag.drop_preview = false;
        }
        s
    }
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            transfers: Default::default(),
            automation: Default::default(),
            remembered: Default::default(),
            window_status: Default::default(),
            shortcuts: Default::default(),
            scenes: Default::default(),
            progress: None,
            grants: Default::default(),
            switch_status: Default::default(),
            kvm: None,
            lan_available: None,
            network_denied: false,
            discovery_running: false,
            recovery: false,
            backup_status: BackupStatus::Idle,
            options: Default::default(),
            diagnostics: Default::default(),
            presets: vec![],
            layout_undo: None,
            current_preset: None,
            pinned: vec![],
            layout_only: Default::default(),
            relay: None,
            panels: Default::default(),
            local_id: String::new(),
            name: String::new(),
            os: std::env::consts::OS.to_owned(),
            inferred_inputs: Default::default(),
            local_displays: Vec::new(),
            local_wallpapers: BTreeMap::new(),
            peer_wallpapers: BTreeMap::new(),
            devices: Vec::new(),
            neighbors: Default::default(),
            screen_locked: false,
            lock_results: Default::default(),
            notice: None,
            permissions_unsaved: false,
            review_permissions: false,
            service_stopped: false,
            ready: false,
            keyboard: true,
            mac_shortcuts: true,
            share_enabled: true,
            share_config: ShareConfig::default(),
            receiving_input: false,
            share_state: ShareState::Idle,
            incidents: vec![],
            hide_offline: false,
            beta_updates: false,
            cli_enabled: false,
            verbose_input: false,
            audio_capture_supported: false,
            audio_sound_active: false,
            now_playing: None,
            remote_clips: BTreeMap::new(),
            cursor_locate_seq: 0,
            audio_error: None,
            theme_mode: ThemeMode::System,
            language: LanguagePref::System,
        }
    }
}
#[derive(Clone, Debug, PartialEq)]
pub struct Device {
    pub rtt_ms: Option<u32>,
    pub jitter_ms: u32,
    pub effective_hz: u32,
    pub sharing: bool,
    pub controlling: bool,
    pub id: Id,
    pub name: String,
    pub os: String,
    pub app_version: Option<String>,
    pub edge: Edge,
    pub pos: Option<(i32, i32)>,
    pub hidden: bool,
    pub displays: Vec<DisplayInfo>,
    pub trusted: bool,
    pub state: State,
}
#[derive(Clone, Debug, PartialEq)]
pub enum State {
    Nearby,
    Offline,
    Connecting,
    Confirm(u64, String),
    Waiting(u64),
    Connected,
    IncompatibleProtocol { local: u32, peer: u32 },
}

impl Hub {
    fn share_state(&self) -> ShareState {
        if self.vault.options.all_paused || !self.vault.share_enabled {
            return ShareState::Paused;
        }
        let active = self
            .shares
            .iter()
            .filter(|(_, s)| s.stop.ready.load(std::sync::atomic::Ordering::Acquire))
            .max_by_key(|(_, s)| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire));
        if let Some((id, _)) = active {
            ShareState::Active(id.clone())
        } else if let Some(err) = self
            .live
            .iter()
            .filter(|(id, a)| a.recovery.waiting.is_some() || self.shares.contains_key(*id))
            .find_map(|(_, a)| a.recovery.failure)
        {
            ShareState::Unavailable(err)
        } else {
            ShareState::Idle
        }
    }
    pub(super) fn snapshot(&self, local: &Local) -> Snapshot {
        let ids: BTreeSet<_> = self
            .found
            .keys()
            .chain(self.vault.trusted.keys())
            .chain(self.live.keys())
            .collect();
        let mut devices = vec![];
        for id in ids {
            let trusted = self.vault.trusted.get(id);
            let (name, state) = if let Some(a) = self.live.get(id) {
                (a.name.clone(), a.state.clone())
            } else if let Some(peer) = self.found.get(id) {
                (
                    trusted
                        .map(|t| t.name.clone())
                        .unwrap_or_else(|| peer.name.clone()),
                    if peer.protocol_version != wire::PROTOCOL_VERSION {
                        State::IncompatibleProtocol {
                            local: wire::PROTOCOL_VERSION,
                            peer: peer.protocol_version,
                        }
                    } else if self.dialing.contains_key(id) {
                        State::Connecting
                    } else {
                        State::Nearby
                    },
                )
            } else {
                (trusted.unwrap().name.clone(), State::Offline)
            };
            let app_version = self
                .live
                .get(id)
                .map(|a| a.app_version.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| self.found.get(id).and_then(|p| p.app_version.clone()));
            let os = self
                .found
                .get(id)
                .map(|p| p.os.clone())
                .filter(|s| !s.is_empty())
                .or_else(|| trusted.map(|t| t.os.clone()))
                .unwrap_or_default();
            let edge = trusted
                .map(|t| t.edge)
                .unwrap_or(self.vault.share_config.edge);
            let pos = trusted.and_then(|t| t.pos);
            let hidden = trusted.is_some_and(|t| t.hidden);
            let mut displays = trusted.map(|t| t.displays.clone()).unwrap_or_default();
            // During a swap the last announcement still describes the old
            // owners. Never route to a duplicate screen while waiting for it.
            if let Some(plan) = self.vault.panels.get(id) {
                for link in &plan.links {
                    if let Some(display) = displays.iter_mut().find(|d| d.id == link.remote) {
                        display.hidden = !link.on_peer;
                    }
                }
            }
            let control = self.shares.get(id).map(|s| &s.stop);
            devices.push(Device {
                jitter_ms: self.live.get(id).map_or(0, |a| a.quality.jitter),
                effective_hz: control
                    .map_or(0, |s| s.rate.load(std::sync::atomic::Ordering::Relaxed)),
                rtt_ms: self
                    .live
                    .get(id)
                    .filter(|a| a.state == State::Connected)
                    .map(|a| a.conn.rtt().as_millis() as u32),
                sharing: control
                    .is_some_and(|s| s.ready.load(std::sync::atomic::Ordering::Acquire)),
                controlling: control
                    .is_some_and(|s| s.engaged.load(std::sync::atomic::Ordering::Acquire)),
                id: id.clone(),
                name,
                os,
                app_version,
                edge,
                pos,
                hidden,
                displays,
                trusted: trusted.is_some(),
                state,
            });
        }
        devices.sort_by_key(|d| {
            (
                !matches!(d.state, State::Confirm(..) | State::Waiting(..)),
                !d.trusted,
                d.name.clone(),
            )
        });
        let local_displays = self
            .local_displays
            .iter()
            .cloned()
            .map(|mut d| {
                d.hidden =
                    self.vault.local_hidden_displays.contains(&d.id) || self.vault.excluded(&d.id);
                d
            })
            .collect();
        let mut local_displays: Vec<DisplayInfo> = local_displays;
        // A hot-unplug can leave only an excluded connector. Do not share
        // an unseen desktop. Keep the local OS fully usable for recovery.
        if local_displays.iter().all(|d| d.hidden) {
            for d in &mut local_displays {
                d.hidden = self.vault.excluded(&d.id);
            }
        }
        let mut snapshot = Snapshot {
            inferred_inputs: Default::default(),
            remote_clips: self
                .live
                .iter()
                .filter(|(_, a)| a.state == State::Connected)
                .filter_map(|(id, a)| Some((id.clone(), a.clip.remote_preview()?)))
                .collect(),
            transfers: self
                .files
                .iter()
                .map(|(id, j)| {
                    let mut status = j.status.borrow().clone();
                    status.retryable = matches!(status.phase, FilePhase::Failed | FilePhase::Done)
                        && self.live.get(id).is_some_and(|a| j.can_retry(a.generation));
                    status.native_drop |= j.rejected.load(std::sync::atomic::Ordering::Acquire);
                    (id.clone(), status)
                })
                .collect(),
            automation: self.automation.status.clone(),
            remembered: self
                .vault
                .presets
                .iter()
                .filter(|(_, p)| !p.windows.is_empty())
                .map(|(name, p)| (name.clone(), p.windows.len()))
                .collect(),
            window_status: self.windows.status.clone(),
            shortcuts: self
                .vault
                .presets
                .iter()
                .filter(|(_, p)| (1..=9).contains(&p.slot))
                .map(|(n, p)| (n.clone(), p.slot))
                .collect(),
            scenes: self.scenes(),
            progress: self.scene.as_ref().map(|b| b.progress()),
            grants: self.permissions(),
            switch_status: if self.scene.is_some() || self.kvm_delegate.is_some() {
                SwitchStatus::Pending
            } else {
                self.switch_status
            },
            kvm: self.kvm_state(local),
            recovery: false,
            lan_available: self.lan_available,
            network_denied: self.network_denied,
            discovery_running: self.discovery_running,
            backup_status: self.backup_status,
            options: self.vault.options.clone(),
            diagnostics: self
                .live
                .iter()
                .filter(|(_, a)| a.state == State::Connected)
                .map(|(id, a)| {
                    (
                        id.clone(),
                        Diagnostics {
                            lazy_files: a.direct.lazy_files
                                && cfg!(any(windows, target_os = "macos")),
                            continuous: (a.direct.enabled
                                || (self.vault.options.edge_drag_drop && a.files))
                                && a.direct.continuous
                                && self
                                    .vault
                                    .options
                                    .drop_destinations
                                    .get(id)
                                    .map_or(self.vault.options.edge_drag_drop, |d| {
                                        *d == DropDestination::Continuous
                                    }),
                            direct_files: a.direct.enabled,
                            drop_zone: self.shares.get(id).and_then(|s| s.stop.drop_zone()),
                            drop_preview: (a.direct.enabled
                                || (self.vault.options.edge_drag_drop && a.files))
                                && a.direct.preview,
                            files: a.files,
                            remote_lock: a.screen.allowed,
                            peer_blocks_input: a.blocks_input,
                            peer_willing: a.willing,
                            peer_keyboard: a.keyboard,
                            peer_game: a.game,
                            generation: a.generation,
                            game_ready: self.shares.get(id).is_some_and(|s| {
                                s.stop.game.load(std::sync::atomic::Ordering::Acquire)
                            }),
                            playing: self.shares.get(id).is_some_and(|s| {
                                s.stop.in_game.load(std::sync::atomic::Ordering::Acquire)
                            }),
                            path: {
                                let remote = wire::normalize_ip(a.conn.remote_address().ip());
                                a.source.map_or_else(
                                    || remote.to_string(),
                                    |ip| format!("{ip} → {remote}"),
                                )
                            },
                            loss_permille: a.quality.loss_permille,
                            peak_inject_us: a.quality.peak,
                            clipboard: a.clip.ready(),
                            peer_audio_allow: a.audio_allow,
                            peer_audio_want: a.audio_want,
                            peer_audio_supported: a.audio_supported,
                            audio_receiving: self.audio.receiving.contains(id),
                            audio_sending: self.audio.sending.contains(id),
                        },
                    )
                })
                .collect(),
            layout_undo: self.undo.as_ref().map(|u| u.token),
            current_preset: self.current_preset(),
            pinned: self
                .vault
                .presets
                .iter()
                .filter(|(_, p)| p.pinned)
                .take(3)
                .map(|(name, _)| name.clone())
                .collect(),
            layout_only: self
                .vault
                .presets
                .keys()
                .filter(|name| self.same_inputs(name))
                .cloned()
                .collect(),
            presets: self.vault.presets.keys().cloned().collect(),
            relay: self.vault.relay.clone().filter(|_| {
                self.vault.relay_outputs.len() == self.local_displays.len()
                    && self
                        .local_displays
                        .iter()
                        .all(|d| self.vault.relay_outputs.contains(&d.id))
            }),
            panels: self.vault.panels.clone(),
            local_id: local.id.clone(),
            name: local.name.clone(),
            os: std::env::consts::OS.to_owned(),
            local_displays,
            local_wallpapers: self.wallpapers.local_paths.clone(),
            peer_wallpapers: self.wallpapers.peer_paths.clone(),
            devices,
            neighbors: self
                .live
                .iter()
                .filter(|(_, a)| a.state == State::Connected && !a.neighbors.is_empty())
                .map(|(id, a)| (id.clone(), a.neighbors.clone()))
                .collect(),
            screen_locked: self.locks.locked,
            lock_results: self.locks.results.clone(),
            notice: self.notice,
            permissions_unsaved: self.protection.dirty,
            review_permissions: self.protection.review,
            service_stopped: false,
            ready: true,
            keyboard: self.vault.keyboard,
            mac_shortcuts: self.vault.mac_shortcuts,
            share_enabled: self.vault.share_enabled,
            share_config: self.vault.share_config,
            receiving_input: self.shares.values().any(|s| s.stop.receiving_input()),
            share_state: self.share_state(),
            incidents: self.incidents.recent.iter().copied().collect(),
            hide_offline: self.vault.hide_offline,
            beta_updates: self.vault.beta_updates,
            cli_enabled: self.vault.cli_enabled,
            verbose_input: self.vault.verbose_input,
            audio_capture_supported: self.audio.capture_supported(),
            audio_sound_active: self.audio.is_sound_active(),
            now_playing: self.active_now_playing(),
            cursor_locate_seq: self.cursor_locate_seq,
            audio_error: self.audio.last_error.clone(),
            theme_mode: self.vault.theme_mode,
            language: self.vault.language,
        };
        snapshot.infer_inputs(|id| self.live.get(id).is_some_and(|a| a.received_displays));
        snapshot
    }
}
