//! Page models deliberately exclude transfer payloads and display trees.
//! Keep workspace topology on its own full device model.
use rikka_session::{
    AppIdentity, BackupStatus, Diagnostics, EdgeModifier, LanguagePref, SessionNotice, ShareConfig,
    ShareState, Snapshot, State, ThemeMode,
};
use std::collections::{BTreeMap, BTreeSet};

#[derive(Clone, PartialEq)]
pub(super) struct Peer {
    pub id: String,
    pub name: String,
    pub os: String,
    pub app_version: Option<String>,
    pub trusted: bool,
    pub state: State,
}

fn peers(s: &Snapshot) -> Vec<Peer> {
    s.devices
        .iter()
        .map(|d| Peer {
            id: d.id.clone(),
            name: d.name.clone(),
            os: d.os.clone(),
            app_version: d.app_version.clone(),
            trusted: d.trusted,
            state: d.state.clone(),
        })
        .collect()
}

#[derive(Clone, PartialEq)]
pub(super) struct Devices {
    pub devices: Vec<Peer>,
    pub language: LanguagePref,
    pub notice: Option<SessionNotice>,
    pub ready: bool,
    pub network_denied: bool,
    pub all_paused: bool,
    pub wake_macs: BTreeSet<String>,
    pub introductions: BTreeMap<String, BTreeSet<String>>,
}

pub(super) fn devices(s: &Snapshot) -> Devices {
    Devices {
        devices: peers(s),
        language: s.language,
        notice: s.notice,
        ready: s.ready,
        network_denied: s.network_denied,
        all_paused: s.options.all_paused,
        wake_macs: s.options.wake_macs.keys().cloned().collect(),
        introductions: s.options.introductions.clone(),
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct Sharing {
    pub devices: Vec<Peer>,
    pub language: LanguagePref,
    pub all_paused: bool,
    pub clipboard: BTreeSet<String>,
    pub clipboard_mode: rikka_session::ClipboardMode,
    pub remote_paste_shortcut: String,
    pub clipboard_excluded_apps: Vec<AppIdentity>,
    pub game: BTreeSet<String>,
    pub speed: BTreeMap<String, u16>,
    pub confirm_files: std::collections::BTreeSet<String>,
    pub invert_scroll: BTreeSet<String>,
    pub audio_block_send: BTreeSet<String>,
    pub block_send: BTreeSet<String>,
    pub block_receive: BTreeSet<String>,
    pub block_lock: BTreeSet<String>,
    pub switch_shortcut: String,
    pub peer_shortcuts: BTreeMap<String, String>,
    pub locate_cursor: bool,
    pub locate_cursor_shortcut: String,
    pub corners: bool,
    pub edge_delay_ms: Option<u16>,
    pub edge_modifier: EdgeModifier,
    pub fullscreen: bool,
    pub fullscreen_ignored_apps: Vec<AppIdentity>,
    pub sync_lock: bool,
    pub forward_gestures: bool,
    pub audio_mute_local: bool,
    pub key_remaps: Vec<rikka_session::KeyRemap>,
    pub key_remap_scope: rikka_session::KeyRemapScope,
    pub keyboard: bool,
    pub mac_shortcuts: bool,
    pub share_config: ShareConfig,
    pub os: String,
    pub audio_capture_supported: bool,
    pub can_map_mac: bool,
    pub diagnostics: BTreeMap<String, Diagnostics>,
}

pub(super) fn sharing(s: &Snapshot) -> Sharing {
    Sharing {
        devices: peers(s),
        language: s.language,
        all_paused: s.options.all_paused,
        clipboard: s.options.clipboard.clone(),
        clipboard_mode: s.options.clipboard_mode,
        remote_paste_shortcut: s.options.remote_paste_shortcut.clone(),
        clipboard_excluded_apps: s.options.clipboard_excluded_apps.clone(),
        game: s.options.game.clone(),
        speed: s.options.speed.clone(),
        confirm_files: s.options.confirm_files.clone(),
        invert_scroll: s.options.invert_scroll.clone(),
        audio_block_send: s.options.audio_block_send.clone(),
        block_send: s.options.block_send.clone(),
        block_receive: s.options.block_receive.clone(),
        block_lock: s.options.block_lock.clone(),
        switch_shortcut: s.options.switch_shortcut.clone(),
        peer_shortcuts: s.options.peer_shortcuts.clone(),
        locate_cursor: s.options.locate_cursor,
        locate_cursor_shortcut: s.options.locate_cursor_shortcut.clone(),
        corners: s.options.corners,
        edge_delay_ms: (!s.options.edge_double_bump).then_some(s.options.edge_delay_ms),
        edge_modifier: s.options.edge_modifier,
        fullscreen: s.options.fullscreen,
        fullscreen_ignored_apps: s.options.fullscreen_ignored_apps.clone(),
        sync_lock: s.options.sync_lock,
        forward_gestures: s.options.forward_gestures,
        audio_mute_local: s.options.audio_mute_local,
        key_remaps: s.options.local_key_remap_profile().rules,
        key_remap_scope: s.options.local_key_remap_profile().scope,
        keyboard: s.keyboard,
        mac_shortcuts: s.mac_shortcuts,
        share_config: s.share_config,
        os: s.os.clone(),
        audio_capture_supported: s.audio_capture_supported,
        can_map_mac: s.devices.iter().any(|d| s.can_map_mac(d)),
        diagnostics: s
            .diagnostics
            .iter()
            .map(|(id, d)| {
                (
                    id.clone(),
                    Diagnostics {
                        clipboard: d.clipboard,
                        playing: d.playing,
                        game_ready: d.game_ready,
                        peer_game: d.peer_game,
                        peer_keyboard: d.peer_keyboard,
                        peer_blocks_input: d.peer_blocks_input,
                        audio_sending: d.audio_sending,
                        ..Default::default()
                    },
                )
            })
            .collect(),
    }
}

#[derive(Clone, PartialEq)]
pub(super) struct General {
    pub language: LanguagePref,
    pub theme_mode: ThemeMode,
    pub backup_status: BackupStatus,
    pub name: String,
    pub beta_updates: bool,
    pub cli_enabled: bool,
    pub verbose_input: bool,
    pub notice: Option<SessionNotice>,
    pub share_state: ShareState,
    pub discovering: bool,
    pub trusted: usize,
    pub online: usize,
    pub found: usize,
}

pub(super) fn general(s: &Snapshot) -> General {
    General {
        language: s.language,
        theme_mode: s.theme_mode,
        backup_status: s.backup_status,
        name: s.name.clone(),
        beta_updates: s.beta_updates,
        cli_enabled: s.cli_enabled,
        verbose_input: s.verbose_input,
        notice: s.notice,
        share_state: s.share_state.clone(),
        discovering: s.discovery_running && !s.network_denied && s.lan_available != Some(false),
        trusted: s.devices.iter().filter(|d| d.trusted).count(),
        online: s
            .devices
            .iter()
            .filter(|d| d.state == State::Connected)
            .count(),
        found: s
            .devices
            .iter()
            .filter(|d| d.state != State::Offline)
            .count(),
    }
}

pub(super) fn workspace(s: &Snapshot) -> std::rc::Rc<Snapshot> {
    let mut model = s.without_live_telemetry();
    model.transfers.clear();
    model.incidents = Vec::new();
    std::rc::Rc::new(model)
}

/// Narrower projection for the 2D Workspace canvas so toggling switches inside
/// an open peer popover or dragging an audio volume slider never tears down the
/// canvas or closes the popover mid-interaction.
pub(super) fn workspace_canvas(s: &Snapshot) -> std::rc::Rc<Snapshot> {
    let mut model = s.without_live_telemetry();
    model.transfers.clear();
    model.incidents = Vec::new();
    model.switch_status = Default::default();
    model.notice = None;
    model.audio_error = None;
    model.receiving_input = false;
    if !matches!(model.share_state, rikka_session::ShareState::Unavailable(_)) {
        model.share_state = rikka_session::ShareState::Idle;
    }
    for dev in &mut model.devices {
        dev.controlling = false;
    }
    model.options.audio_routes.clear();
    model.options.audio_volume.clear();
    model.options.audio_muted.clear();
    model.options.clipboard.clear();
    model.options.invert_scroll.clear();
    model.options.block_send.clear();
    model.options.block_receive.clear();
    model.options.block_lock.clear();
    model.options.game.clear();
    model.options.speed.clear();
    model.options.kvm_shortcut.clear();
    std::rc::Rc::new(model)
}

/// Narrower projection for the Workspace Audio Output card that strips
/// `audio_volume` so dragging a peer's volume slider never recreates the card.
pub(super) fn workspace_audio(s: &Snapshot) -> std::rc::Rc<Snapshot> {
    let mut model = s.without_live_telemetry();
    model.transfers.clear();
    model.incidents = Vec::new();
    model.options.audio_volume.clear();
    std::rc::Rc::new(model)
}

#[derive(Clone, PartialEq)]
pub(super) struct Island {
    pub language: LanguagePref,
    pub mac: bool,
    pub island_enabled: bool,
    pub island_shortcut: String,
    pub island_auto_hide_secs: u32,
    pub island_audio_live: bool,
}

pub(super) fn island(s: &Snapshot) -> Island {
    Island {
        language: s.language,
        mac: s.os == "macos",
        island_enabled: s.options.island_enabled,
        island_shortcut: s.options.island_shortcut.clone(),
        island_auto_hide_secs: s.options.island_auto_hide_secs,
        island_audio_live: s.options.island_audio_live,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rikka_session::{Device, Edge, FilePhase, Transfer};

    fn fixture() -> Snapshot {
        let mut s = Snapshot::default();
        s.devices.push(Device {
            id: "peer".into(),
            name: "Laptop".into(),
            os: "windows".into(),
            app_version: None,
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![],
            trusted: true,
            state: State::Connected,
            jitter_ms: 0,
            effective_hz: 500,
            rtt_ms: None,
            sharing: true,
            controlling: false,
        });
        s.diagnostics.insert("peer".into(), Diagnostics::default());
        s.transfers.insert(
            "peer".into(),
            Transfer {
                phase: FilePhase::Receiving,
                ..Default::default()
            },
        );
        s
    }

    #[test]
    fn progress_and_link_metrics_do_not_invalidate_pages() {
        let before = fixture();
        let mut after = before.clone();
        after.devices[0].rtt_ms = Some(13);
        after.devices[0].effective_hz = 8000;
        after.diagnostics.get_mut("peer").unwrap().loss_permille = 3;
        let transfer = after.transfers.get_mut("peer").unwrap();
        transfer.done = 42;
        transfer.received.push("example.txt".into());
        assert!(devices(&before) == devices(&after));
        assert!(sharing(&before) == sharing(&after));
        assert!(general(&before) == general(&after));
        assert!(island(&before) == island(&after));
        assert_eq!(workspace(&before), workspace(&after));
        assert!(workspace(&after).transfers.is_empty());
    }

    #[test]
    fn active_peer_audio_routes_and_settings_still_refresh() {
        let mut s = fixture();
        let initial = workspace(&s);
        s.devices[0].controlling = true;
        let active = workspace(&s);
        assert_ne!(initial, active);
        assert!(active.devices[0].controlling);
        s.options.audio_routes.insert("local".into(), "peer".into());
        assert_ne!(workspace(&s), active);
        let prev = sharing(&s);
        s.options.audio_mute_local = !s.options.audio_mute_local;
        assert!(prev != sharing(&s));
        let prev = sharing(&s);
        s.options.edge_delay_ms = 200;
        assert!(prev != sharing(&s));
        let prev = sharing(&s);
        s.options.edge_double_bump = true;
        assert!(prev != sharing(&s));
        let prev = sharing(&s);
        s.options.edge_modifier = EdgeModifier::Ctrl;
        assert!(prev != sharing(&s));
        let prev = sharing(&s);
        s.options
            .peer_shortcuts
            .insert("peer".into(), "ctrl+alt+1".into());
        assert!(prev != sharing(&s));
        let prev = sharing(&s);
        s.diagnostics.get_mut("peer").unwrap().audio_sending = true;
        assert!(prev != sharing(&s));
        let prev = general(&s);
        s.beta_updates = !s.beta_updates;
        assert!(prev != general(&s));
        let prev = devices(&s);
        s.devices[0].app_version = Some("1.3.0".into());
        assert!(prev != devices(&s));
    }

    #[test]
    fn workspace_canvas_and_audio_projections_isolate_gesture_updates() {
        let base = Snapshot::default();
        let mut toggled = base.clone();
        toggled.options.invert_scroll.insert("peer".into());
        toggled.options.clipboard.insert("peer".into());
        toggled.options.audio_volume.insert("peer".into(), 65);
        toggled.receiving_input = true;
        toggled.share_state = rikka_session::ShareState::Active("peer".into());
        assert_eq!(workspace_canvas(&base), workspace_canvas(&toggled));

        let mut volume_only = base.clone();
        volume_only.options.audio_volume.insert("peer".into(), 42);
        assert_eq!(workspace_audio(&base), workspace_audio(&volume_only));
    }
}
