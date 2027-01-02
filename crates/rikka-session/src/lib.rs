//! A single background actor owns discovery, pending approvals and live connections.
mod actor;
mod audio;
mod automation;
mod clipboard;
mod commands;
mod discovery;
mod files;
mod hotplug;
mod identity;
mod kvm;
#[cfg(target_os = "macos")]
mod network_policy;
pub use identity::application_id;
mod layout;
mod layout_undo;
mod lock;
mod media;
pub use media::PeerMedia;
mod screen;
mod wallpaper;
pub use screen::LockResult;
mod notice;
pub use notice::SessionNotice;
mod options;
mod pairing;
mod panels;
mod paste_file;
mod paths;
mod presets;
mod quality;
mod recovery;
mod safety;
mod scenes;
mod sharing;
mod telemetry;
pub use recovery::{Disconnect, SessionIncident};
pub use rikka_input::InputFailure;
pub use rikka_input::{
    physical_left_button_down, set_remote_drag_active, set_verbose_diagnostics, verbose_diagnostics,
};
mod snapshot;
mod store;
mod switching;
mod windows;
mod wire;
mod wol;

pub use actor::Client;
mod backup;
pub use backup::BackupStatus;
#[cfg(target_os = "macos")]
pub use rikka_input::mac::request_input_access;
pub fn input_access() -> bool {
    rikka_input::session::preflight().is_ok()
}

pub use rikka_input::windows_ipc::SERVICE_NAME as WINDOWS_INPUT_SERVICE_NAME;

#[cfg(windows)]
pub fn run_windows_input_service() -> i32 {
    rikka_input::windows::service::run_service()
}

#[cfg(not(windows))]
pub fn run_windows_input_service() -> i32 {
    1
}

#[cfg(windows)]
pub fn run_windows_input_worker() -> i32 {
    rikka_input::windows::service::run_worker()
}

#[cfg(not(windows))]
pub fn run_windows_input_worker() -> i32 {
    1
}

#[cfg(windows)]
pub fn windows_input_helper_available() -> bool {
    rikka_input::windows::service::helper_available()
}

#[cfg(not(windows))]
pub fn windows_input_helper_available() -> bool {
    false
}

pub use automation::{
    AppIdentity, AutomationEdit, AutomationStatus, Desktop, Rule, RuleAction, Trigger,
};
pub use clipboard::{RemoteClipKind, RemoteClipPreview, write_local_text};
pub use commands::Command;
pub use files::{
    DragState, DragTicket, DropDestination, FileAction, FilePhase, FilePromise, Transfer,
};
pub use kvm::{KvmHost, KvmState};
use layout::Layout;
pub use options::{
    AudioMode, ClipboardMode, DEFAULT_ISLAND_SHORTCUT, KeyRemapProfile, KeyRemapScope, Options,
};
pub use panels::{PanelEdit, PanelLink, PanelPlan, Wiring};
pub use paste_file::{clipboard_to_file_on_pasteboard, paste_clipboard_as_file};
use quality::Quality;
use rikka_input::StopHandle;
pub use rikka_input::{Edge, EdgeModifier, KeyRemap, RemapKey, ShareConfig};
pub use scenes::{Progress, Scene};
pub use snapshot::{Device, Diagnostics, ShareState, Snapshot, State};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
pub use store::{
    DisplayInfo, InputStatus, LanguagePref, Probe, ThemeMode, backup_before_stable_return,
};
use store::{TrustedDevice, Vault};
pub use switching::{MonitorIo, SwitchStatus};
pub use telemetry::{LinkSample, TelemetryRange, live_link_samples, query_link_history};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::timeout,
};
pub use windows::running_apps;
pub use windows::{WindowAction, WindowStatus};
use wire::{Link, Local, Peer};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
pub type Id = String;
type ShareFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
type ShareRunner = fn(quinn::Connection, bool, ShareConfig, StopHandle) -> ShareFuture;

fn platform_share(
    conn: quinn::Connection,
    initiator: bool,
    config: ShareConfig,
    stop: StopHandle,
) -> ShareFuture {
    Box::pin(rikka_input::run_bidirectional(
        conn, initiator, config, stop,
    ))
}

struct ShareSession {
    task: tokio::task::Id,
    geometry: recovery::Geometry,
    restarting: bool,
    started: Instant,
    generation: u64,
    stop: StopHandle,
}
impl Drop for ShareSession {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

struct Active {
    received_displays: bool,
    pending_layout: Option<Layout>,
    announce_pending: bool,
    direct: files::Direct,
    files: bool,
    ddc: switching::Channel,
    source: Option<std::net::IpAddr>,
    game: bool,
    auto_game: bool,
    clip: clipboard::Channel,
    quality: Quality,
    announce: Option<(mpsc::Sender<Layout>, Layout)>,
    keyboard: bool,
    blocks_input: bool,
    handoff: bool,
    extended_keys: bool,
    extended_mouse: bool,
    extended_gestures: bool,
    wallpapers: bool,
    audio_want: bool,
    audio_allow: bool,
    audio_supported: bool,
    audio_opus: bool,
    audio_lossless: bool,
    relay: bool,
    willing: bool,
    recovery: recovery::Recovery,
    generation: u64,
    name: String,
    app_version: String,
    introduced: BTreeSet<Id>,
    neighbors: BTreeMap<Id, (i32, i32)>,
    screen: screen::PeerLock,
    locate_out: u64,
    locate_in: u64,
    conn: quinn::Connection,
    permit: Option<oneshot::Sender<()>>,
    state: State,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.conn.close(0u32.into(), b"session ended");
    }
}
struct Hub {
    protection: safety::Protection,
    receiving_epoch: fn(&StopHandle, u64) -> bool,
    input_ready: Arc<tokio::sync::Notify>,
    drag_ready: Arc<tokio::sync::Notify>,
    drop_changed: Arc<tokio::sync::Notify>,
    clip_changed: Arc<tokio::sync::Notify>,
    staged: files::Staged,
    files: BTreeMap<Id, files::Job>,
    lazy_clips: BTreeMap<Id, files::LazyClipJob>,
    downloads: Option<std::path::PathBuf>,
    automation: automation::Engine,
    audio: audio::AudioHub,
    media: media::MediaState,
    wallpapers: wallpaper::WallpaperState,
    monitor_io: MonitorIo,
    windows: windows::Manager,
    scene: Option<scenes::Batch>,
    switch_job: Option<switching::Job>,
    switch_status: SwitchStatus,
    kvm_delegate: Option<kvm::DelegateJob>,
    kvm_trigger: Option<Arc<dyn Fn() + Send + Sync>>,
    peer_switch_trigger: Option<Arc<dyn Fn(String) + Send + Sync>>,
    undo: Option<layout_undo::Checkpoint>,
    vault: Vault,
    local_displays: Vec<DisplayInfo>,
    found: BTreeMap<Id, Peer>,
    live: BTreeMap<Id, Active>,
    dialing: BTreeMap<Id, u64>,
    history: BTreeMap<Id, paths::History>,
    telemetry: telemetry::Collector,
    retry: BTreeMap<Id, Instant>,
    /// True on startup or after an explicit Scan so offline trusted peers with
    /// a cached MAC receive at most one Wake-on-LAN magic packet (never re-waking
    /// a machine the user intentionally put to sleep later).
    wol_armed: bool,
    notice: Option<SessionNotice>,
    seq: u64,
    shares: BTreeMap<Id, ShareSession>,
    last_switched: Option<Id>,
    cursor_locate_seq: u64,
    focus: rikka_input::routing::Focus,
    lan_available: Option<bool>,
    network_denied: bool,
    discovery_running: bool,
    backup_status: BackupStatus,
    pending_import: Option<backup::Preferences>,
    incidents: recovery::Incidents,
    save: fn(&Vault) -> Result<()>,
    run_share: ShareRunner,
    locks: screen::Locks,
    lock_fn: fn() -> bool,
}
impl Hub {
    fn new(vault: Vault, save: fn(&Vault) -> Result<()>) -> Self {
        Self::with_runner(vault, save, platform_share)
    }
    fn with_runner(vault: Vault, save: fn(&Vault) -> Result<()>, run_share: ShareRunner) -> Self {
        Self {
            protection: Default::default(),
            automation: Default::default(),
            audio: Default::default(),
            media: Default::default(),
            wallpapers: Default::default(),
            receiving_epoch: StopHandle::receiving_epoch,
            input_ready: Default::default(),
            drag_ready: Default::default(),
            drop_changed: Default::default(),
            clip_changed: Default::default(),
            staged: Default::default(),
            files: Default::default(),
            lazy_clips: Default::default(),
            downloads: None,
            monitor_io: |_, _, _| false,
            windows: Default::default(),
            scene: None,
            switch_job: None,
            switch_status: Default::default(),
            kvm_delegate: None,
            kvm_trigger: None,
            peer_switch_trigger: None,
            undo: None,
            vault,
            local_displays: Vec::new(),
            found: BTreeMap::new(),
            live: BTreeMap::new(),
            dialing: BTreeMap::new(),
            history: BTreeMap::new(),
            telemetry: telemetry::Collector::default(),
            retry: BTreeMap::new(),
            wol_armed: true,
            notice: None,
            seq: 0,
            shares: BTreeMap::new(),
            last_switched: None,
            cursor_locate_seq: 0,
            focus: Default::default(),
            lan_available: None,
            network_denied: false,
            discovery_running: false,
            backup_status: BackupStatus::Idle,
            pending_import: None,
            incidents: Default::default(),
            save,
            run_share,
            locks: Default::default(),
            lock_fn: lock::lock_local_screen,
        }
    }
    fn persist(&mut self, next: Vault) -> Result<()> {
        self.commit(next, false)
    }
    fn commit(&mut self, mut next: Vault, revoke: bool) -> Result<()> {
        next.options.rules.retain(|r| {
            next.presets.contains_key(&r.preset)
                && !matches!(&r.trigger,Trigger::Connected(id) if !next.trusted.contains_key(id))
        });
        if revoke {
            self.protection.dirty = true;
            if let Err(err) = self.protection.mark(true) {
                tracing::warn!(error = %err, "failed to write pending revocation marker");
            }
        }
        let saved = (self.save)(&next);
        if let Err(err) = &saved {
            tracing::warn!(error = %err, revoke, "failed to persist vault state");
        }
        if saved.is_ok() && self.protection.dirty {
            if let Err(err) = self.protection.mark(self.protection.review) {
                tracing::warn!(error = %err, "failed to clear revocation protection marker");
                self.protection.dirty = true;
            } else {
                self.protection.dirty = false;
            }
        }
        if saved.is_err() && !revoke {
            return saved;
        }
        if next.options.rules != self.vault.options.rules
            || next.options.automation_paused != self.vault.options.automation_paused
        {
            self.automation.reset();
        }
        // A concurrent remote edit or a preset switch invalidates the previous target.
        self.undo = None;
        self.vault = next;
        saved
    }
    fn handle(&mut self, event: Event, local: &Local, tasks: &mut JoinSet<Event>) {
        match event {
            Event::Backup(result) => {
                self.backup_status = match result {
                    Ok(Some(prefs)) => {
                        self.pending_import = Some(prefs);
                        BackupStatus::Confirm
                    }
                    Ok(None) => BackupStatus::Saved,
                    Err(err) => {
                        tracing::warn!(error = %err, "settings backup/import failed");
                        BackupStatus::Failed
                    }
                };
                return;
            }
            Event::FileCopy(id, generation, grant, revision, paths) => {
                self.copied_files(id, generation, grant, revision, paths, tasks);
                return;
            }
            Event::File(id, n, tag, token, rx)
                if self
                    .live
                    .get(&id)
                    .is_some_and(|a| a.generation == n && a.state == State::Connected) =>
            {
                layout::listen(tasks, self.live[&id].conn.clone(), id.clone(), n);
                self.file_stream(id, tag, token, rx);
                return;
            }
            Event::Automation(revision, started, app) => {
                if !self.evaluate(revision, started, app, local, tasks) {
                    return;
                }
            }
            Event::Windows(result) => self.complete_windows(result),
            Event::SceneWake => {}
            Event::Monitor(n, c) => self.monitor_event(n, c, tasks),
            Event::Inbound(Some(link)) => self.attach(link, tasks),
            Event::DirectDialed(Some(link)) => self.attach(link, tasks),
            Event::DirectDialed(None) => {
                tracing::info!("direct IP dial failed");
                self.notice = Some(SessionNotice::DirectConnectionFailed);
            }
            Event::Dialed(id, n, manual, link) if self.dialing.get(&id) == Some(&n) => {
                self.dialing.remove(&id);
                self.retry
                    .insert(id.clone(), Instant::now() + Duration::from_secs(6));
                if let Some(link) = link {
                    self.attach(link, tasks)
                } else {
                    tracing::info!(peer = %id, manual, "outbound dial to peer failed");
                    if manual && !self.vouched(&id) {
                        self.notice = Some(SessionNotice::PeerUnavailable)
                    }
                }
            }
            Event::Approved(id, n, ok) => {
                let Some(a) = self.live.get(&id).filter(|a| a.generation == n) else {
                    return;
                };
                if !ok || a.conn.close_reason().is_some() {
                    if matches!(a.state, State::Confirm(..) | State::Waiting(..)) {
                        self.notice = Some(SessionNotice::PairingEnded)
                    }
                    self.live.remove(&id);
                    return;
                }
                let name = a.name.clone();
                let need_save = self.vault.trusted.get(&id).is_none_or(|t| {
                    t.name != name
                        || self
                            .found
                            .get(&id)
                            .is_some_and(|p| !p.os.is_empty() && t.os != p.os)
                });
                if need_save && self.upsert_trusted(&id, name).is_err() {
                    self.notice = Some(SessionNotice::TrustNotSaved);
                    self.live.remove(&id);
                    return;
                }
                let remote_addr = self.live[&id].conn.remote_address();
                let a = self.live.get_mut(&id).unwrap();
                a.state = State::Connected;
                tracing::info!(
                    peer = %id,
                    name = %a.name,
                    addr = %remote_addr,
                    "peer connected"
                );
                self.remember_endpoint(&id, remote_addr);
                if let std::net::IpAddr::V4(ip) = remote_addr.ip()
                    && !ip.is_loopback()
                    && !self.vault.options.wake_macs.contains_key(&id)
                {
                    let peer_id = id.clone();
                    tasks.spawn_blocking(move || {
                        Event::PeerMac(peer_id, wol::lookup_mac(ip).map(wol::format_mac))
                    });
                }
                // Backoff belongs to a failed attempt, never a confirmed link.
                self.retry.remove(&id);
                self.notice = None;
            }
            Event::Closed(id, n) if self.live.get(&id).is_some_and(|a| a.generation == n) => {
                let reason = Disconnect::reason(&self.live[&id].conn);
                tracing::info!(
                    peer = %id,
                    ?reason,
                    raw_close = ?self.live[&id].conn.close_reason(),
                    "peer connection closed"
                );
                self.incidents.push(SessionIncident::Disconnected(reason));
                self.live.remove(&id);
                self.retry.remove(&id);
                self.clear_peer_media(&id);
            }
            Event::Screen(id, n, msg) if self.live.get(&id).is_some_and(|a| a.generation == n) => {
                layout::listen(tasks, self.live[&id].conn.clone(), id.clone(), n);
                self.screen_message(id, msg, tasks);
            }
            Event::Media(id, n, msg) if self.live.get(&id).is_some_and(|a| a.generation == n) => {
                layout::listen(tasks, self.live[&id].conn.clone(), id.clone(), n);
                self.on_peer_media(id, msg);
            }
            Event::LocalMedia(now) => self.on_local_media(now, tasks),
            Event::Wallpapers(id, n, msg)
                if self.live.get(&id).is_some_and(|a| a.generation == n) =>
            {
                layout::listen(tasks, self.live[&id].conn.clone(), id.clone(), n);
                self.on_peer_wallpapers(id, msg);
            }
            Event::LocalWallpapers(thumbs) => self.on_local_wallpapers(thumbs, tasks),
            Event::LockTimeout(k) => self.lock_timeout(k, tasks),
            Event::LockFailed(k) => self.lock_failed(k, tasks),
            Event::Layout(id, n, layout)
                if self.live.get(&id).is_some_and(|a| a.generation == n) =>
            {
                self.receive_layout(id, n, *layout, local, tasks);
            }
            Event::ShareEnded(id, n, err)
                if self.shares.get(&id).is_some_and(|s| s.generation == n) =>
            {
                self.share_ended(id, n, err, tasks);
            }
            Event::PeerMac(id, Some(mac)) => {
                if self.vault.trusted.contains_key(&id)
                    && self.vault.options.wake_macs.get(&id) != Some(&mac)
                {
                    let mut next = self.vault.clone();
                    next.options.wake_macs.insert(id, mac);
                    let _ = self.persist(next);
                }
            }
            Event::RetryShare(id, n) => {
                if let Some(a) = self.live.get_mut(&id)
                    && a.recovery.waiting == Some(n)
                {
                    a.recovery.waiting = None;
                    self.incidents.push(SessionIncident::Retrying);
                }
            }
            _ => {}
        }
        self.reconcile(local, tasks);
    }
}
enum Event {
    Screen(Id, u64, screen::Message),
    Media(Id, u64, media::Message),
    LocalMedia(Option<rikka_audio::NowPlaying>),
    Wallpapers(Id, u64, wallpaper::Message),
    LocalWallpapers(BTreeMap<String, Vec<u8>>),
    LockTimeout(u64),
    LockFailed(u64),
    Backup(Result<Option<backup::Preferences>>),
    FileCopy(Id, u64, u64, u64, Vec<std::path::PathBuf>),
    File(Id, u64, u8, u64, quinn::RecvStream),
    Automation(u64, Instant, Option<String>),
    Windows(windows::Completed),
    SceneWake,
    Monitor(u64, switching::Completion),
    Layout(Id, u64, Box<Layout>),
    Inbound(Option<Link>),
    DirectDialed(Option<Link>),
    Dialed(Id, u64, bool, Option<Link>),
    Approved(Id, u64, bool),
    Closed(Id, u64),
    ShareEnded(Id, u64, InputFailure),
    RetryShare(Id, u64),
    PeerMac(Id, Option<String>),
}
#[cfg(test)]
mod tests;
