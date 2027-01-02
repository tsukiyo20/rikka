//! Per-peer grants and sharing preferences. Revocations take effect even on write failure.
use super::*;

pub const DEFAULT_ISLAND_SHORTCUT: &str = "ctrl+alt+shift+f";

fn default_true() -> bool {
    true
}

fn default_island_shortcut() -> String {
    DEFAULT_ISLAND_SHORTCUT.to_owned()
}

fn default_island_auto_hide_secs() -> u32 {
    30
}

fn default_telemetry_retention_days() -> u16 {
    7
}

/// Last-known reachable LAN addresses and pinned TLS certificate for a paired
/// peer, enabling direct QUIC reconnects when mDNS is silent (e.g. sleep).
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CachedEndpoint {
    #[serde(default)]
    pub addrs: Vec<String>,
    #[serde(default)]
    pub cert: String,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ClipboardMode {
    /// Automatically write incoming peer copies into the local OS clipboard.
    #[default]
    AutoSync,
    /// Keep incoming peer copies in memory per device without overwriting the
    /// local OS clipboard; pull on demand via shortcut or Rikka Island.
    LocalFirst,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AudioMode {
    /// Low-bandwidth pure-Rust Opus (~128 kbps, 5 ms CELT + PLC).
    #[default]
    Opus,
    /// Uncompressed 48 kHz stereo 16-bit PCM (~1.5 Mbps, zero codec latency).
    LosslessPcm,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeyRemapScope {
    /// Apply custom remaps only when controlling a computer running a different OS (e.g. macOS <-> Windows).
    #[default]
    CrossOsOnly,
    /// Apply custom remaps when controlling any remote computer (including same-OS peers).
    AllPeers,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct KeyRemapProfile {
    pub rules: Vec<KeyRemap>,
    pub scope: KeyRemapScope,
    /// Lamport revision counter for LWW sync across paired devices running the same OS.
    pub rev: u64,
}

pub(crate) fn sanitize_key_remaps(rules: Vec<KeyRemap>) -> Vec<KeyRemap> {
    let mut dedup = Vec::new();
    for rule in rules.into_iter().take(64) {
        if rule.from != rule.to
            && rule.from.is_valid()
            && rule.to.is_valid()
            && !dedup.iter().any(|r: &KeyRemap| r.from == rule.from)
        {
            dedup.push(rule);
        }
    }
    dedup
}

#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    // Earlier builds marked this complete simply by pairing.
    #[serde(rename = "guided_setup_done")]
    pub setup_done: bool,
    pub all_paused: bool,
    pub drop_destinations: BTreeMap<Id, DropDestination>,
    /// Independent save location for File Drop Island & explicit sends (defaults to Downloads).
    #[serde(default)]
    pub island_destination: DropDestination,
    pub direct_files: Option<Id>,
    #[serde(default = "default_true")]
    pub edge_drag_drop: bool,
    /// Master switch for Rikka Island. When `false`, no automatic event or
    /// shortcut opens the floating Island (background transfers/audio unaffected).
    #[serde(default = "default_true")]
    pub island_enabled: bool,
    #[serde(default = "default_island_shortcut")]
    pub island_shortcut: String,
    /// Seconds of inactivity before a manually opened Rikka Island auto-hides (`0` = never).
    #[serde(default = "default_island_auto_hide_secs")]
    pub island_auto_hide_secs: u32,
    /// Whether active LAN audio sending/receiving automatically surfaces a compact Live Activity pill.
    #[serde(default = "default_true")]
    pub island_audio_live: bool,
    /// Days to retain persisted per-device link quality history (`0` = live-only, `1`, `7`, `30`).
    #[serde(default = "default_telemetry_retention_days")]
    pub telemetry_retention_days: u16,
    /// Optional global shortcut to switch pointer/keyboard focus to the next computer.
    pub switch_shortcut: String,
    /// Optional per-peer global shortcuts to jump pointer/keyboard focus directly to a specific computer.
    #[serde(default)]
    pub peer_shortcuts: BTreeMap<Id, String>,
    /// Show a brief cursor-locator halo when switching computers by shortcut or triggering Locate Cursor.
    #[serde(default = "default_true")]
    pub locate_cursor: bool,
    /// Optional global shortcut to briefly highlight the active cursor location (local or remote).
    #[serde(default)]
    pub locate_cursor_shortcut: String,
    /// Optional global shortcut to cycle the shared monitor (Single-Monitor KVM).
    pub kvm_shortcut: String,
    /// Automatically keep input relay aligned with the shared monitor's active host.
    pub kvm_auto_relay: bool,
    #[serde(default)]
    pub key_remaps: Vec<KeyRemap>,
    /// OS-grouped custom key remap profiles (`"macos"`, `"windows"`, ...),
    /// synced across paired devices using per-OS LWW revision counters.
    #[serde(default)]
    pub key_remap_profiles: BTreeMap<String, KeyRemapProfile>,
    pub rules: Vec<Rule>,
    pub automation_paused: bool,
    #[serde(default = "default_true")]
    pub corners: bool,
    /// Minimum dwell time at a crossing edge in milliseconds (`0` = instant).
    #[serde(default)]
    pub edge_delay_ms: u16,
    #[serde(default)]
    pub edge_double_bump: bool,
    /// Optional modifier key that must be held to cross a screen edge.
    #[serde(default)]
    pub edge_modifier: EdgeModifier,
    pub fullscreen: bool,
    /// Fullscreen applications allowed to cross screen edges even when fullscreen lock is enabled.
    #[serde(default)]
    pub fullscreen_ignored_apps: Vec<AppIdentity>,
    pub cursor_locked: bool,
    pub block_lock: BTreeSet<Id>,
    /// Automatically broadcast local OS lock events.
    pub sync_lock: bool,
    #[serde(default = "default_true")]
    pub forward_gestures: bool,
    #[serde(default = "default_true")]
    pub auto_clipboard: bool,
    pub speed: BTreeMap<Id, u16>,
    /// Peers for which outgoing vertical scroll wheel direction is inverted.
    #[serde(default)]
    pub invert_scroll: BTreeSet<Id>,
    pub game: BTreeSet<Id>,
    pub block_send: BTreeSet<Id>,
    pub block_receive: BTreeSet<Id>,
    pub clipboard: BTreeSet<Id>,
    /// Whether incoming peer clipboard items overwrite the local OS clipboard
    /// automatically (`AutoSync`) or stay isolated per peer until pulled on demand (`LocalFirst`).
    #[serde(default)]
    pub clipboard_mode: ClipboardMode,
    /// Optional global shortcut to load the latest remote clipboard item onto
    /// the local OS clipboard for immediate pasting.
    #[serde(default)]
    pub remote_paste_shortcut: String,
    /// Local applications whose clipboard copies are never exported to peers.
    #[serde(default)]
    pub clipboard_excluded_apps: Vec<AppIdentity>,
    /// Peers whose system audio this computer wants to receive and play locally.
    #[serde(default)]
    pub audio_receive: BTreeSet<Id>,
    /// Active desk-wide Audio Output Hub device ID (`None` = off / local playback,
    /// `Some(id)` = all other connected peers stream their system audio to `id`).
    /// Synced across connected peers via `audio_sink_rev`.
    #[serde(default)]
    pub audio_sink: Option<Id>,
    /// Lamport revision counter for `audio_sink` so any computer on the desk
    /// can switch or turn off the active audio output hub in one click.
    #[serde(default)]
    pub audio_sink_rev: u64,
    /// Per-device LAN audio routing map (`source_device_id -> target_device_id`).
    /// Absent source devices play on their own local speakers/headphones.
    /// Invariant: max 1-hop forest (no device is simultaneously a source and a target),
    /// making loopback structurally impossible while supporting multiple independent
    /// headphone receivers (e.g. `C -> A` and `D -> B` simultaneously).
    #[serde(default)]
    pub audio_routes: BTreeMap<Id, Id>,
    /// Lamport revision counter for `audio_routes`, synced across connected peers.
    #[serde(default)]
    pub audio_routes_rev: u64,
    /// Trusted peers explicitly blocked from receiving this computer's system
    /// audio. Empty by default so paired devices can listen in one click.
    #[serde(default)]
    pub audio_block_send: BTreeSet<Id>,
    /// Per-peer audio receive volume percentage (`0..=100`, defaults to 100).
    #[serde(default)]
    pub audio_volume: BTreeMap<Id, u16>,
    /// Per-peer audio receive mute toggles.
    #[serde(default)]
    pub audio_muted: BTreeSet<Id>,
    /// Preferred codec for LAN audio (`Opus` ~256 kbps or `LosslessPcm` ~1.5 Mbps),
    /// synced bidirectionally across connected peers via `audio_mode_rev`.
    #[serde(default)]
    pub audio_mode: AudioMode,
    /// Lamport revision counter for `audio_mode` so either peer can change the
    /// active transport mode and have the other end sync automatically.
    #[serde(default)]
    pub audio_mode_rev: u64,
    /// When true (default), mute this computer's local speakers while actively
    /// forwarding its system audio to another device.
    #[serde(default = "default_true")]
    pub audio_mute_local: bool,
    /// Peers that require explicit local confirmation before saving incoming files.
    /// Empty by default (paired devices auto-receive verified files into Downloads).
    pub confirm_files: BTreeSet<Id>,
    pub ddc_grants: BTreeMap<Id, BTreeMap<String, (String, Wiring)>>,
    pub ddc_blocked: BTreeMap<Id, BTreeSet<String>>,
    /// Cached unicast MAC addresses for trusted peers, used to send a one-shot
    /// Wake-on-LAN magic packet on startup or manual scan when a peer is asleep.
    pub wake_macs: BTreeMap<Id, String>,
    pub last_endpoints: BTreeMap<Id, CachedEndpoint>,
    /// Computers the user chose to connect to each other. Maps a peer to the
    /// peers this computer vouches for to it. Always stored symmetrically.
    pub introductions: BTreeMap<Id, BTreeSet<Id>>,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            setup_done: false,
            all_paused: false,
            drop_destinations: BTreeMap::new(),
            island_destination: DropDestination::Downloads,
            direct_files: None,
            edge_drag_drop: true,
            island_enabled: true,
            island_shortcut: default_island_shortcut(),
            island_auto_hide_secs: default_island_auto_hide_secs(),
            island_audio_live: true,
            telemetry_retention_days: default_telemetry_retention_days(),
            switch_shortcut: String::new(),
            peer_shortcuts: BTreeMap::new(),
            locate_cursor: true,
            locate_cursor_shortcut: String::new(),
            kvm_shortcut: String::new(),
            kvm_auto_relay: false,
            key_remaps: Vec::new(),
            key_remap_profiles: BTreeMap::new(),
            rules: Vec::new(),
            automation_paused: false,
            corners: true,
            edge_delay_ms: 0,
            edge_double_bump: false,
            edge_modifier: EdgeModifier::None,
            fullscreen: false,
            fullscreen_ignored_apps: Vec::new(),
            cursor_locked: false,
            sync_lock: false,
            block_lock: Default::default(),
            forward_gestures: true,
            auto_clipboard: true,
            speed: BTreeMap::new(),
            invert_scroll: BTreeSet::new(),
            game: BTreeSet::new(),
            block_send: BTreeSet::new(),
            block_receive: BTreeSet::new(),
            clipboard: BTreeSet::new(),
            clipboard_mode: ClipboardMode::AutoSync,
            remote_paste_shortcut: String::new(),
            clipboard_excluded_apps: Vec::new(),
            audio_receive: BTreeSet::new(),
            audio_sink: None,
            audio_sink_rev: 0,
            audio_routes: BTreeMap::new(),
            audio_routes_rev: 0,
            audio_block_send: BTreeSet::new(),
            audio_volume: BTreeMap::new(),
            audio_muted: BTreeSet::new(),
            audio_mode: AudioMode::Opus,
            audio_mode_rev: 0,
            audio_mute_local: true,
            confirm_files: BTreeSet::new(),
            ddc_grants: BTreeMap::new(),
            ddc_blocked: BTreeMap::new(),
            wake_macs: BTreeMap::new(),
            last_endpoints: BTreeMap::new(),
            introductions: BTreeMap::new(),
        }
    }
}

impl Options {
    /// Update a single device's audio output target while preserving the max
    /// 1-hop forest invariant (no device can simultaneously send and receive).
    pub fn set_audio_route(&mut self, source: Id, target: Option<Id>) {
        match target {
            Some(dst) if dst != source => {
                // Target becomes a local receiver; any prior forwarding from `dst` stops.
                self.audio_routes.remove(&dst);
                // Source stops receiving from anyone so audio is never chained 2+ hops.
                self.audio_routes.retain(|_, v| v != &source);
                self.audio_routes.insert(source, dst);
            }
            _ => {
                self.audio_routes.remove(&source);
            }
        }
        self.audio_routes_rev = self.audio_routes_rev.saturating_add(1);
    }

    /// Enforce the 1-hop forest invariant on an externally synced route map.
    pub fn sanitize_audio_routes(&mut self) {
        self.audio_routes.retain(|src, dst| src != dst);
        let targets: BTreeSet<Id> = self.audio_routes.values().cloned().collect();
        self.audio_routes.retain(|src, _| !targets.contains(src));
    }

    /// Effective custom key remap profile for a given host OS (`"macos"`, `"windows"`, etc.).
    /// Falls back to legacy `key_remaps` when no OS-grouped profile has been saved yet.
    pub fn key_remap_profile_for(&self, os: &str) -> KeyRemapProfile {
        if let Some(profile) = self.key_remap_profiles.get(os) {
            return profile.clone();
        }
        if os == std::env::consts::OS && !self.key_remaps.is_empty() {
            return KeyRemapProfile {
                rules: self.key_remaps.clone(),
                scope: KeyRemapScope::CrossOsOnly,
                rev: 0,
            };
        }
        KeyRemapProfile::default()
    }

    /// Effective custom key remap profile for this computer's OS.
    pub fn local_key_remap_profile(&self) -> KeyRemapProfile {
        self.key_remap_profile_for(std::env::consts::OS)
    }
}

impl Hub {
    pub(super) fn update_options(&mut self, cmd: Command, local_id: &str) -> bool {
        let revoke = cmd.restricts();
        let mut next = self.vault.clone();
        match cmd {
            Command::SetupDone(v) => next.options.setup_done = v,
            Command::SetCorners(v) => next.options.corners = v,
            Command::SetEdgeDelayMs(ms) => {
                next.options.edge_delay_ms = ms.min(2000);
                next.options.edge_double_bump = false;
            }
            Command::SetEdgeDoubleBump => next.options.edge_double_bump = true,
            Command::SetEdgeModifier(m) => next.options.edge_modifier = m,
            Command::SetFullscreen(v) => next.options.fullscreen = v,
            Command::AddFullscreenIgnoredApp(app) => {
                if next.options.fullscreen_ignored_apps.len() >= 64
                    || next
                        .options
                        .fullscreen_ignored_apps
                        .iter()
                        .any(|existing| existing.key() == app.key())
                {
                    return false;
                }
                next.options.fullscreen_ignored_apps.push(app);
            }
            Command::RemoveFullscreenIgnoredApp(key) => {
                let before = next.options.fullscreen_ignored_apps.len();
                next.options
                    .fullscreen_ignored_apps
                    .retain(|app| app.key() != key);
                if next.options.fullscreen_ignored_apps.len() == before {
                    return false;
                }
            }
            Command::SetCursorLock(v) => next.options.cursor_locked = v,
            Command::SetRemoteLock(id, allow) if next.trusted.contains_key(&id) => {
                if allow {
                    next.options.block_lock.remove(&id);
                } else {
                    next.options.block_lock.insert(id);
                }
            }
            Command::SetSyncLock(v) => next.options.sync_lock = v,
            Command::SetForwardGestures(v) => next.options.forward_gestures = v,
            Command::SetAutoClipboard(v) => next.options.auto_clipboard = v,
            Command::SetSendInput(id, enabled) if next.trusted.contains_key(&id) => {
                if enabled {
                    next.options.block_send.remove(&id);
                } else {
                    next.options.block_send.insert(id);
                }
            }
            Command::SetReceiveInput(id, enabled) if next.trusted.contains_key(&id) => {
                if enabled {
                    next.options.block_receive.remove(&id);
                } else {
                    next.options.block_receive.insert(id);
                }
            }
            Command::CopyPointer {
                source,
                targets,
                os,
            } => {
                // Validate the exact confirmed recipients together. Never copy consent or shortcuts.
                if !matches!(os.as_str(), "macos" | "windows" | "linux")
                    || targets.is_empty()
                    || targets
                        .iter()
                        .chain([&source])
                        .any(|id| next.trusted.get(id).is_none_or(|d| d.os != os))
                {
                    return false;
                }
                let speed = next.options.speed.get(&source).copied().unwrap_or(100);
                let inverted = next.options.invert_scroll.contains(&source);
                for id in targets {
                    next.options.speed.insert(id.clone(), speed);
                    if inverted {
                        next.options.invert_scroll.insert(id);
                    } else {
                        next.options.invert_scroll.remove(&id);
                    }
                }
            }
            Command::SetSpeed(id, v)
                if next.trusted.contains_key(&id) && (50..=200).contains(&v) =>
            {
                next.options.speed.insert(id, v);
            }
            Command::SetInvertScroll(id, true) if next.trusted.contains_key(&id) => {
                next.options.invert_scroll.insert(id);
            }
            Command::SetInvertScroll(id, false) => {
                next.options.invert_scroll.remove(&id);
            }
            Command::SetGame(id, true) if next.trusted.contains_key(&id) => {
                next.options.game.insert(id);
            }
            Command::SetGame(id, false) => {
                next.options.game.remove(&id);
            }
            Command::SetDropDestination(id, dest) if next.trusted.contains_key(&id) => {
                if matches!(&dest, DropDestination::Folder(p) if !p.is_absolute() || p.to_str().is_none())
                {
                    return false;
                }
                next.options.drop_destinations.insert(id, dest);
            }
            Command::SetIslandDestination(dest) => {
                if !matches!(
                    &dest,
                    DropDestination::Downloads
                        | DropDestination::Desktop
                        | DropDestination::Folder(_)
                ) || matches!(&dest, DropDestination::Folder(p) if !p.is_absolute() || p.to_str().is_none())
                {
                    return false;
                }
                next.options.island_destination = dest;
            }
            Command::SetDirectFiles(id, true) if next.trusted.contains_key(&id) => {
                next.options.direct_files = Some(id)
            }
            Command::SetDirectFiles(id, false)
                if next.options.direct_files.as_ref() == Some(&id) =>
            {
                next.options.direct_files = None;
            }
            Command::SetConfirmFiles(id, true) if next.trusted.contains_key(&id) => {
                next.options.confirm_files.insert(id);
            }
            Command::SetConfirmFiles(id, false) => {
                next.options.confirm_files.remove(&id);
            }
            Command::SetEdgeDragDrop(v) => next.options.edge_drag_drop = v,
            Command::SetIslandEnabled(v) => {
                next.options.island_enabled = v;
            }
            Command::SetIslandShortcut(raw) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                next.options.island_shortcut = cleaned;
            }
            Command::SetIslandAutoHideSecs(secs) => {
                next.options.island_auto_hide_secs = secs.min(300);
            }
            Command::SetIslandAudioLive(v) => {
                next.options.island_audio_live = v;
            }
            Command::SetTelemetryRetentionDays(days) => {
                let clamped = match days {
                    0 => 0,
                    1 => 1,
                    2..=7 => 7,
                    _ => 30,
                };
                next.options.telemetry_retention_days = clamped;
            }
            Command::SetSwitchShortcut(raw) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                next.options.switch_shortcut = cleaned;
            }
            Command::SetPeerShortcut(id, raw) if next.trusted.contains_key(&id) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                if cleaned.is_empty() {
                    next.options.peer_shortcuts.remove(&id);
                } else {
                    next.options.peer_shortcuts.insert(id, cleaned);
                }
            }
            Command::SetLocateCursor(v) => next.options.locate_cursor = v,
            Command::SetLocateCursorShortcut(raw) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                next.options.locate_cursor_shortcut = cleaned;
            }
            Command::SetKvmShortcut(raw) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                next.options.kvm_shortcut = cleaned;
            }
            Command::SetKvmAutoRelay(v) => next.options.kvm_auto_relay = v,
            Command::SetKeyRemaps(rules) => {
                let dedup = sanitize_key_remaps(rules);
                let os = std::env::consts::OS.to_owned();
                let current = next.options.local_key_remap_profile();
                let next_rev = current.rev.saturating_add(1);
                next.options.key_remaps = dedup.clone();
                next.options.key_remap_profiles.insert(
                    os,
                    KeyRemapProfile {
                        rules: dedup,
                        scope: current.scope,
                        rev: next_rev,
                    },
                );
            }
            Command::SetKeyRemapScope(scope) => {
                let os = std::env::consts::OS.to_owned();
                let current = next.options.local_key_remap_profile();
                if current.scope == scope && next.options.key_remap_profiles.contains_key(&os) {
                    return false;
                }
                let next_rev = current.rev.saturating_add(1);
                next.options.key_remaps = current.rules.clone();
                next.options.key_remap_profiles.insert(
                    os,
                    KeyRemapProfile {
                        rules: current.rules,
                        scope,
                        rev: next_rev,
                    },
                );
            }
            Command::SetClipboard(id, true) if next.trusted.contains_key(&id) => {
                next.options.clipboard.insert(id);
            }
            Command::SetClipboard(id, false) => {
                next.options.clipboard.remove(&id);
            }
            Command::SetClipboardMode(mode) => {
                next.options.clipboard_mode = mode;
            }
            Command::SetRemotePasteShortcut(raw) => {
                let cleaned = raw.trim().to_ascii_lowercase();
                if cleaned.len() > 48
                    || cleaned
                        .chars()
                        .any(|c| !c.is_ascii() || c.is_ascii_control())
                {
                    return false;
                }
                next.options.remote_paste_shortcut = cleaned;
            }
            Command::AddClipboardExcludedApp(app) => {
                if next.options.clipboard_excluded_apps.len() >= 64
                    || next
                        .options
                        .clipboard_excluded_apps
                        .iter()
                        .any(|existing| existing.key() == app.key())
                {
                    return false;
                }
                next.options.clipboard_excluded_apps.push(app);
            }
            Command::RemoveClipboardExcludedApp(key) => {
                let before = next.options.clipboard_excluded_apps.len();
                next.options
                    .clipboard_excluded_apps
                    .retain(|app| app.key() != key);
                if next.options.clipboard_excluded_apps.len() == before {
                    return false;
                }
            }
            Command::SetAudioRoute { source, target } => {
                next.options.set_audio_route(source, target);
                next.options.audio_sink = None;
                next.options.audio_sink_rev = next.options.audio_sink_rev.saturating_add(1);
            }
            Command::SetAudioSink(target) => {
                next.options.audio_routes.clear();
                if let Some(sink) = target.as_ref() {
                    if local_id != sink.as_str() {
                        next.options
                            .audio_routes
                            .insert(local_id.to_owned(), sink.clone());
                    }
                    for peer_id in self
                        .live
                        .iter()
                        .filter(|(_, a)| a.state == State::Connected)
                        .map(|(id, _)| id)
                    {
                        if peer_id != sink {
                            next.options
                                .audio_routes
                                .insert(peer_id.clone(), sink.clone());
                        }
                    }
                }
                next.options.audio_routes_rev = next.options.audio_routes_rev.saturating_add(1);
                next.options.audio_sink = target;
                next.options.audio_sink_rev = next.options.audio_sink_rev.saturating_add(1);
            }
            Command::SetAudioReceive(id, true) if next.trusted.contains_key(&id) => {
                next.options.audio_receive.insert(id);
            }
            Command::SetAudioReceive(id, false) => {
                next.options.audio_receive.remove(&id);
            }
            Command::SetAudioAllowSend(id, true) if next.trusted.contains_key(&id) => {
                next.options.audio_block_send.remove(&id);
            }
            Command::SetAudioAllowSend(id, false) if next.trusted.contains_key(&id) => {
                next.options.audio_block_send.insert(id);
            }
            Command::SetAudioVolume(id, v) if next.trusted.contains_key(&id) && v <= 100 => {
                next.options.audio_volume.insert(id, v);
            }
            Command::SetAudioMuted(id, true) if next.trusted.contains_key(&id) => {
                next.options.audio_muted.insert(id);
            }
            Command::SetAudioMuted(id, false) => {
                next.options.audio_muted.remove(&id);
            }
            Command::SetAudioMode(mode) => {
                next.options.audio_mode = mode;
                next.options.audio_mode_rev = next.options.audio_mode_rev.saturating_add(1);
            }
            Command::SetAudioMuteLocal(mute) => {
                next.options.audio_mute_local = mute;
            }
            _ => return false,
        }
        if self.commit(next, revoke).is_err() {
            self.notice = Some(SessionNotice::PreferencesNotSaved);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_pointer_is_atomic_and_does_not_grant_access() {
        let mut v = Vault::new().unwrap();
        for (id, os) in [("a", "windows"), ("b", "windows"), ("c", "macos")] {
            v.trusted.insert(
                id.into(),
                TrustedDevice {
                    name: id.into(),
                    os: os.into(),
                    edge: Edge::Right,
                    pos: None,
                    hidden: false,
                    displays: vec![],
                },
            );
        }
        v.options.block_send.insert("b".into());
        v.options.invert_scroll.insert("a".into());
        v.options.speed.insert("a".into(), 125);
        let mut h = Hub::new(v, |_| Ok(()));
        let cmd = |targets: Vec<&str>| Command::CopyPointer {
            source: "a".into(),
            os: "windows".into(),
            targets: targets.into_iter().map(String::from).collect(),
        };
        for bad in ["c", "removed"] {
            assert!(!h.update_options(cmd(vec!["b", bad]), "local"));
            assert!(!h.vault.options.speed.contains_key("b"));
        }
        assert!(h.update_options(cmd(vec!["b"]), "local"));
        assert_eq!(h.vault.options.speed["b"], 125);
        assert!(h.vault.options.invert_scroll.contains("b"));
        assert!(h.vault.options.block_send.contains("b"));
    }
    #[test]
    fn key_remap_profiles_fallback_and_keep_os_groups_separate() {
        let legacy_rule = KeyRemap {
            from: RemapKey::CapsLock,
            to: RemapKey::Escape,
        };
        let mut opts = Options {
            key_remaps: vec![legacy_rule],
            ..Options::default()
        };
        let local = opts.local_key_remap_profile();
        assert_eq!(local.rules, vec![legacy_rule]);
        assert_eq!(local.scope, KeyRemapScope::CrossOsOnly);
        assert_eq!(local.rev, 0);

        let win_rule = KeyRemap {
            from: RemapKey::Scan(0x138),
            to: RemapKey::Scan(0x11d),
        };
        opts.key_remap_profiles.insert(
            "windows".into(),
            KeyRemapProfile {
                rules: vec![win_rule],
                scope: KeyRemapScope::AllPeers,
                rev: 3,
            },
        );
        opts.key_remap_profiles.insert(
            "macos".into(),
            KeyRemapProfile {
                rules: vec![legacy_rule],
                scope: KeyRemapScope::CrossOsOnly,
                rev: 2,
            },
        );

        let win = opts.key_remap_profile_for("windows");
        let mac = opts.key_remap_profile_for("macos");
        assert_eq!(win.rules, vec![win_rule]);
        assert_eq!(win.scope, KeyRemapScope::AllPeers);
        assert_eq!(mac.rules, vec![legacy_rule]);
        assert_eq!(mac.scope, KeyRemapScope::CrossOsOnly);

        let sanitized = sanitize_key_remaps(vec![
            legacy_rule,
            legacy_rule,
            KeyRemap {
                from: RemapKey::Escape,
                to: RemapKey::Escape,
            },
        ]);
        assert_eq!(sanitized, vec![legacy_rule]);
    }
}
