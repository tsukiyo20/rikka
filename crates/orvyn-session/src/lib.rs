//! A single background actor owns discovery, pending approvals and live connections.
mod automation;
pub use automation::{AppIdentity, AutomationEdit, AutomationStatus, Desktop, Rule, Trigger};
pub use windows::running_apps;
mod clipboard;
mod files;
pub use files::{
    DragState, DragTicket, DropDestination, FileAction, FilePhase, FilePromise, Transfer,
};
mod panels;
mod scenes;
mod windows;
pub use windows::{WindowAction, WindowStatus};
mod switching;
pub use scenes::{Progress, Scene};
pub use switching::{MonitorIo, SwitchStatus};
mod paths;
#[derive(Clone, Default, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Options {
    pub drop_destinations: BTreeMap<Id, DropDestination>,
    pub direct_files: Option<Id>,
    pub rules: Vec<Rule>,
    pub automation_paused: bool,
    pub corners: bool,
    pub fullscreen: bool,
    pub speed: BTreeMap<Id, u16>,
    pub game: BTreeSet<Id>,
    pub block_send: BTreeSet<Id>,
    pub block_receive: BTreeSet<Id>,
    pub clipboard: BTreeSet<Id>,
}
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Diagnostics {
    pub lazy_files: bool,
    pub continuous: bool,
    pub direct_files: bool,
    pub drop_preview: bool,
    pub drop_zone: Option<orvyn_core::topology::Rect>,
    pub files: bool,
    pub peer_blocks_input: bool,
    pub generation: u64,
    pub game_ready: bool,
    pub playing: bool,
    pub path: String,
    pub loss_permille: u32,
    pub peak_inject_us: u32,
    pub clipboard: bool,
}
mod presets;
pub use panels::{PanelEdit, PanelLink, PanelPlan, Wiring};
mod layout;
use layout::Layout;
mod store;
mod wire;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use orvyn_input::StopHandle;
pub use orvyn_input::{Edge, ShareConfig};
use std::{
    collections::{BTreeMap, BTreeSet},
    future::Future,
    pin::Pin,
    sync::Arc,
    time::{Duration, Instant},
};
pub use store::{DisplayInfo, InputStatus, LanguagePref, Probe, ThemeMode};
use store::{TrustedDevice, Vault};
use tokio::{
    sync::{mpsc, oneshot, watch},
    task::JoinSet,
    time::timeout,
};
use wire::{Link, Local, Peer, SERVICE};

type Error = Box<dyn std::error::Error + Send + Sync>;
type Result<T> = std::result::Result<T, Error>;
pub type Id = String;
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum ShareState {
    #[default]
    Idle,
    Active(Id),
    Paused,
    Unavailable(String),
}

#[derive(Clone, Debug, PartialEq)]
pub struct Snapshot {
    pub transfers: BTreeMap<Id, Transfer>,
    pub automation: AutomationStatus,
    pub remembered: BTreeMap<String, usize>,
    pub window_status: WindowStatus,
    pub shortcuts: BTreeMap<String, u8>,
    pub scenes: BTreeMap<String, Scene>,
    pub progress: Option<Progress>,
    pub grants: BTreeMap<(Id, String), bool>,
    pub switch_status: SwitchStatus,
    pub options: Options,
    pub diagnostics: BTreeMap<Id, Diagnostics>,
    pub presets: Vec<String>,
    pub relay: Option<Id>,
    pub panels: BTreeMap<Id, PanelPlan>,
    pub name: String,
    pub os: String,
    pub local_displays: Vec<DisplayInfo>,
    pub devices: Vec<Device>,
    pub notice: String,
    pub ready: bool,
    pub keyboard: bool,
    pub mac_shortcuts: bool,
    pub share_enabled: bool,
    pub share_config: ShareConfig,
    pub share_state: ShareState,
    pub hide_offline: bool,
    pub theme_mode: ThemeMode,
    pub language: LanguagePref,
}
impl Snapshot {
    pub fn can_map_mac(&self, peer: &Device) -> bool {
        self.os == "windows" && peer.trusted && peer.state == State::Connected && peer.os == "macos"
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
            options: Default::default(),
            diagnostics: Default::default(),
            presets: vec![],
            relay: None,
            panels: Default::default(),
            name: String::new(),
            os: std::env::consts::OS.to_owned(),
            local_displays: Vec::new(),
            devices: Vec::new(),
            notice: String::new(),
            ready: false,
            keyboard: false,
            mac_shortcuts: false,
            share_enabled: true,
            share_config: ShareConfig::default(),
            share_state: ShareState::Idle,
            hide_offline: false,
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
}
#[derive(Clone, Debug)]
pub enum Command {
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
    Allow(Id, u64),
    Cancel(Id, u64),
    Forget(Id),
    SetRelay(Option<Id>),
    SavePreset(String),
    ApplyPreset(String),
    SwitchPreset(Scene),
    Windows(String, WindowAction),
    BindPreset(String, u8),
    DeletePreset(String),
    SetCorners(bool),
    SetFullscreen(bool),
    SetSendInput(Id, bool),
    SetReceiveInput(Id, bool),
    SetSpeed(Id, u16),
    SetGame(Id, bool),
    SetClipboard(Id, bool),
    SetDropDestination(Id, DropDestination),
    SetDirectFiles(Id, bool),
    SetKeyboard(bool),
    SetMacShortcuts(bool),
    SetShareEnabled(bool),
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
    ProbeResults(Vec<(String, Probe)>),
    SetThemeMode(ThemeMode),
    SetLanguage(LanguagePref),
    ResetLayout,
    Scan,
    Shutdown,
    #[cfg(test)]
    Disconnect,
}
#[derive(Clone)]
pub struct Client {
    tx: mpsc::Sender<Command>,
    rx: watch::Receiver<Snapshot>,
}
impl Client {
    pub async fn changed(&mut self) -> Option<Snapshot> {
        self.rx.changed().await.ok()?;
        Some(self.rx.borrow_and_update().clone())
    }
    pub fn snapshot(&self) -> Snapshot {
        self.rx.borrow().clone()
    }
    pub fn send(&self, cmd: Command) {
        let _ = self.tx.try_send(cmd);
    }
    pub fn stop(&self) {
        self.send(Command::Shutdown);
        for _ in 0..40 {
            if self.tx.is_closed() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn start() -> Self {
        Self::with_monitor(|_, _, _| false)
    }
    pub fn with_monitor(monitor_io: MonitorIo) -> Self {
        let (tx, commands) = mpsc::channel(32);
        let (updates, rx) = watch::channel(Snapshot::default());
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                let (_guard, vault) = Vault::load()?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let name = wire::clean(&gethostname::gethostname().to_string_lossy());
                    let local = Local::new(
                        if name.is_empty() {
                            "Orvyn".into()
                        } else {
                            name
                        },
                        vault.key()?,
                    )?;
                    run_actor(
                        Arc::new(local),
                        vault,
                        commands,
                        &updates,
                        Vault::save,
                        monitor_io,
                    )
                    .await
                })
            };
            if let Err(err) = run() {
                eprintln!("Orvyn: {err}");
                updates.send_modify(|s| {
                    s.ready = false;
                    s.devices.clear();
                    s.notice = if err.to_string().contains("already running") {
                        "Orvyn 已在运行，请切换到原窗口。"
                    } else {
                        "启动失败，请检查本地数据目录写入权限和局域网权限后重新打开。"
                    }
                    .into()
                });
            }
        });
        Self { tx, rx }
    }
}
type ShareFuture = Pin<Box<dyn Future<Output = Result<()>> + Send>>;
type ShareRunner = fn(quinn::Connection, bool, ShareConfig, StopHandle) -> ShareFuture;

fn platform_share(
    conn: quinn::Connection,
    initiator: bool,
    config: ShareConfig,
    stop: StopHandle,
) -> ShareFuture {
    Box::pin(orvyn_input::run_bidirectional(
        conn, initiator, config, stop,
    ))
}

struct ShareSession {
    generation: u64,
    stop: StopHandle,
}
impl Drop for ShareSession {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

#[derive(Default)]
struct Quality {
    last: Option<(u64, u64, u32)>,
    jitter: u32,
    loss_permille: u32,
    healthy: u8,
    auto: u32,
    peak: u32,
}
impl Quality {
    fn sample(&mut self, sent: u64, lost: u64, rtt: u32) {
        let Some((prev, errs, old)) = self.last.replace((sent, lost, rtt)) else {
            return;
        };
        let count = sent.saturating_sub(prev);
        self.jitter = (self.jitter * 3 + rtt.abs_diff(old)) / 4;
        self.loss_permille = if count >= 32 {
            (lost.saturating_sub(errs) * 1000 / count).min(1000) as u32
        } else {
            0
        };
        let limit = if self.loss_permille >= 50 || rtt >= 80 || self.jitter >= 18 {
            125
        } else if self.loss_permille >= 10 || rtt >= 35 || self.jitter >= 8 {
            250
        } else if rtt >= 20 || self.jitter >= 4 || self.loss_permille > 2 {
            500
        } else if rtt <= 6 && self.jitter <= 1 && self.loss_permille == 0 && count >= 256 {
            1000
        } else {
            500
        };
        let current = self.rate(0);
        if limit < current {
            self.auto = limit;
            self.healthy = 0;
        } else if limit > current
            && count >= 32
            && rtt < 20
            && self.jitter < 4
            && self.loss_permille <= 2
        {
            self.healthy += 1;
            if self.healthy >= if current == 500 { 5 } else { 3 } {
                self.auto = current * 2;
                self.healthy = 0;
            }
        } else {
            self.healthy = 0;
        }
    }
    fn rate(&self, requested: u32) -> u32 {
        match requested {
            0 if self.auto != 0 => self.auto,
            0 => 500,
            other => other,
        }
    }
}
struct Active {
    direct: files::Direct,
    files: bool,
    ddc: switching::Channel,
    source: Option<std::net::Ipv4Addr>,
    game: bool,
    clip: clipboard::Channel,
    quality: Quality,
    announce: Option<(mpsc::Sender<Layout>, Layout)>,
    keyboard: bool,
    blocks_input: bool,
    handoff: bool,
    extended_keys: bool,
    relay: bool,
    willing: bool,
    failed: bool,
    generation: u64,
    name: String,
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
    receiving_epoch: fn(&StopHandle, u64) -> bool,
    drag_ready: Arc<tokio::sync::Notify>,
    drop_changed: Arc<tokio::sync::Notify>,
    staged: files::Staged,
    files: BTreeMap<Id, files::Job>,
    downloads: Option<std::path::PathBuf>,
    automation: automation::Engine,
    monitor_io: MonitorIo,
    windows: windows::Manager,
    scene: Option<scenes::Batch>,
    switch_job: Option<switching::Job>,
    switch_status: SwitchStatus,
    vault: Vault,
    local_displays: Vec<DisplayInfo>,
    found: BTreeMap<Id, Peer>,
    live: BTreeMap<Id, Active>,
    dialing: BTreeMap<Id, u64>,
    history: BTreeMap<Id, paths::History>,
    retry: BTreeMap<Id, Instant>,
    notice: String,
    seq: u64,
    shares: BTreeMap<Id, ShareSession>,
    focus: orvyn_input::routing::Focus,
    share_error: Option<String>,
    save: fn(&Vault) -> Result<()>,
    run_share: ShareRunner,
}
impl Hub {
    fn new(vault: Vault, save: fn(&Vault) -> Result<()>) -> Self {
        Self::with_runner(vault, save, platform_share)
    }
    fn with_runner(vault: Vault, save: fn(&Vault) -> Result<()>, run_share: ShareRunner) -> Self {
        Self {
            automation: Default::default(),
            receiving_epoch: StopHandle::receiving_epoch,
            drag_ready: Default::default(),
            drop_changed: Default::default(),
            staged: Default::default(),
            files: Default::default(),
            downloads: None,
            monitor_io: |_, _, _| false,
            windows: Default::default(),
            scene: None,
            switch_job: None,
            switch_status: Default::default(),
            vault,
            local_displays: Vec::new(),
            found: BTreeMap::new(),
            live: BTreeMap::new(),
            dialing: BTreeMap::new(),
            history: BTreeMap::new(),
            retry: BTreeMap::new(),
            notice: String::new(),
            seq: 0,
            shares: BTreeMap::new(),
            focus: Default::default(),
            share_error: None,
            save,
            run_share,
        }
    }
    fn share_state(&self) -> ShareState {
        if !self.vault.share_enabled {
            return ShareState::Paused;
        }
        let active = self
            .shares
            .iter()
            .filter(|(_, s)| s.stop.ready.load(std::sync::atomic::Ordering::Acquire))
            .max_by_key(|(_, s)| s.stop.engaged.load(std::sync::atomic::Ordering::Acquire));
        if let Some((id, _)) = active {
            ShareState::Active(id.clone())
        } else if let Some(err) = &self.share_error {
            ShareState::Unavailable(err.clone())
        } else {
            ShareState::Idle
        }
    }
    fn stop_share(&mut self) {
        self.shares.clear();
    }
    fn reconcile(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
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
    }
    fn snapshot(&self, local: &Local) -> Snapshot {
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
                    if self.dialing.contains_key(id) {
                        State::Connecting
                    } else {
                        State::Nearby
                    },
                )
            } else {
                (trusted.unwrap().name.clone(), State::Offline)
            };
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
        Snapshot {
            transfers: self
                .files
                .iter()
                .map(|(id, j)| {
                    let mut status = j.status.borrow().clone();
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
            switch_status: if self.scene.is_some() {
                SwitchStatus::Pending
            } else {
                self.switch_status
            },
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
                            continuous: a.direct.enabled
                                && a.direct.continuous
                                && self.vault.options.drop_destinations.get(id)
                                    == Some(&DropDestination::Continuous),
                            direct_files: a.direct.enabled,
                            drop_zone: self.shares.get(id).and_then(|s| s.stop.drop_zone()),
                            drop_preview: a.direct.enabled && a.direct.preview,
                            files: a.files,
                            peer_blocks_input: a.blocks_input,
                            generation: a.generation,
                            game_ready: self.shares.get(id).is_some_and(|s| {
                                s.stop.game.load(std::sync::atomic::Ordering::Acquire)
                            }),
                            playing: self.shares.get(id).is_some_and(|s| {
                                s.stop.in_game.load(std::sync::atomic::Ordering::Acquire)
                            }),
                            path: a.source.map_or_else(
                                || a.conn.remote_address().ip().to_string(),
                                |ip| format!("{} → {}", ip, a.conn.remote_address().ip()),
                            ),
                            loss_permille: a.quality.loss_permille,
                            peak_inject_us: a.quality.peak,
                            clipboard: a.clip.ready(),
                        },
                    )
                })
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
            name: local.name.clone(),
            os: std::env::consts::OS.to_owned(),
            local_displays,
            devices,
            notice: self.notice.clone(),
            ready: true,
            keyboard: self.vault.keyboard,
            mac_shortcuts: self.vault.mac_shortcuts,
            share_enabled: self.vault.share_enabled,
            share_config: self.vault.share_config,
            share_state: self.share_state(),
            hide_offline: self.vault.hide_offline,
            theme_mode: self.vault.theme_mode,
            language: self.vault.language,
        }
    }
    fn persist(&mut self, mut next: Vault) -> Result<()> {
        next.options.rules.retain(|r| {
            next.presets.contains_key(&r.preset)
                && !matches!(&r.trigger,Trigger::Connected(id) if !next.trusted.contains_key(id))
        });
        (self.save)(&next)?;
        if next.options.rules != self.vault.options.rules
            || next.options.automation_paused != self.vault.options.automation_paused
        {
            self.automation.reset();
        }
        self.vault = next;
        Ok(())
    }
    fn upsert_trusted(&mut self, id: &Id, name: String) -> Result<()> {
        let mut next = self.vault.clone();
        let os = self
            .found
            .get(id)
            .map(|p| p.os.clone())
            .filter(|s| !s.is_empty())
            .or_else(|| next.trusted.get(id).map(|t| t.os.clone()))
            .unwrap_or_default();
        let existing = next.trusted.get(id).cloned();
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
        self.persist(next)
    }
    fn remove_trusted(&mut self, local: &Id, id: &Id) -> Result<()> {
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
        self.persist(next)
    }
    fn dial(&mut self, local: &Arc<Local>, id: Id, manual: bool, tasks: &mut JoinSet<Event>) {
        if self.live.contains_key(&id) || self.dialing.contains_key(&id) {
            return;
        }
        let Some(peer) = self.found.get(&id).cloned() else {
            return;
        };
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
    fn attach(&mut self, link: Link, tasks: &mut JoinSet<Event>) {
        let id = link.id.clone();
        if self.live.contains_key(&id) || (!link.manual && !self.vault.trusted.contains_key(&id)) {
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
                keyboard: false,
                blocks_input: false,
                handoff: false,
                extended_keys: false,
                relay: false,
                willing: false,
                failed: false,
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
    fn handle(&mut self, event: Event, local: &Local, tasks: &mut JoinSet<Event>) {
        match event {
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
            Event::Dialed(id, n, manual, link) if self.dialing.get(&id) == Some(&n) => {
                self.dialing.remove(&id);
                self.retry
                    .insert(id, Instant::now() + Duration::from_secs(6));
                if let Some(link) = link {
                    self.attach(link, tasks)
                } else if manual {
                    self.notice = "连接失败，请确认对方在线并允许局域网访问。".into()
                }
            }
            Event::Approved(id, n, ok) => {
                let Some(a) = self.live.get(&id).filter(|a| a.generation == n) else {
                    return;
                };
                if !ok || a.conn.close_reason().is_some() {
                    if matches!(a.state, State::Confirm(..) | State::Waiting(..)) {
                        self.notice = "配对已取消或超时。".into()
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
                    self.notice = "无法保存信任，连接已关闭。".into();
                    self.live.remove(&id);
                    return;
                }
                let a = self.live.get_mut(&id).unwrap();
                a.state = State::Connected;
                self.notice.clear();
            }
            Event::Closed(id, n) if self.live.get(&id).is_some_and(|a| a.generation == n) => {
                self.live.remove(&id);
                self.retry.remove(&id);
            }
            Event::Layout(id, n, layout)
                if self.live.get(&id).is_some_and(|a| a.generation == n) =>
            {
                self.receive_signal(&id, layout.ddc, &layout.plan);
                let a = self.live.get_mut(&id).unwrap();
                layout::listen(tasks, a.conn.clone(), id.clone(), n);
                a.direct.lazy_files = layout.lazy_files;
                a.direct.continuous = layout.continuous;
                a.direct.remote = layout.direct;
                a.direct.preview = layout.drag;
                a.files = layout.files;
                a.game = layout.game && layout.keyboard;
                a.clip.remote = layout.clipboard;
                a.keyboard = layout.keyboard;
                a.blocks_input = layout.blocks_input;
                a.handoff = layout.handoff;
                a.extended_keys = layout.extended_keys;
                a.relay = layout.relay && layout.handoff;
                a.willing = layout.enabled;
                let newer = layout.plan.version
                    > self.vault.panels.get(&id).map_or((0, false), |p| p.version);
                if self
                    .vault
                    .trusted
                    .get(&id)
                    .is_some_and(|d| newer || d.displays != layout.displays)
                {
                    let mut next = self.vault.clone();
                    let device = next.trusted.get_mut(&id).unwrap();
                    device.displays = layout.displays;
                    if newer {
                        let plan = layout.plan.reverse();
                        if let Some((edge, pos)) = plan.placement {
                            device.edge = edge;
                            device.pos = pos;
                        }
                        for link in &plan.links {
                            next.local_hidden_displays.remove(&link.local);
                        }
                        let changes = plan.links.clone();
                        let previous = next.panels.insert(id.clone(), plan).unwrap_or_default();
                        for l in &changes {
                            if !l.elsewhere && !previous.links.contains(l) {
                                next.propagate(
                                    &local.id,
                                    &id,
                                    &l.local,
                                    l.on_peer,
                                    Some(l.wiring.here),
                                );
                            }
                        }
                        for l in previous.links {
                            if l.on_peer && !changes.iter().any(|c| c.local == l.local) {
                                next.propagate(&local.id, &id, &l.local, false, None);
                            }
                        }
                        if !next.wiring_valid() {
                            self.notice = "显示器端口冲突，请重新检查接线。".into();
                            return;
                        }
                    }
                    if self.persist(next).is_err() {
                        self.live.remove(&id);
                        self.notice = "无法保存显示器布局".into();
                    }
                }
            }
            Event::ShareEnded(id, n, err)
                if self.shares.get(&id).is_some_and(|s| s.generation == n) =>
            {
                self.shares.remove(&id);
                if let Some(msg) = err
                    && let Some(a) = self.live.get_mut(&id)
                    && a.conn.close_reason().is_none()
                {
                    a.failed = true;
                    self.share_error = Some(msg);
                } else if let Some(a) = self.live.get_mut(&id) {
                    a.willing = false;
                }
            }
            _ => {}
        }
        self.reconcile(local, tasks);
    }
    fn command(&mut self, cmd: Command, local: &Arc<Local>, tasks: &mut JoinSet<Event>) {
        if !matches!(
            cmd,
            Command::ProbeResults(_) | Command::ReportLocalDisplays(_)
        ) {
            self.notice.clear();
        }
        if (self.scene.is_some() || self.switch_job.is_some())
            && matches!(
                cmd,
                Command::Monitor { .. }
                    | Command::SwitchPreset(_)
                    | Command::ApplyPreset(_)
                    | Command::DeletePreset(_)
                    | Command::SavePreset(_)
                    | Command::SetPeerPosition(..)
                    | Command::SetPeerEdge(..)
                    | Command::SetPeerHidden(..)
                    | Command::SetDisplayHidden { .. }
                    | Command::ConfigurePanel { .. }
                    | Command::EditPanel { .. }
                    | Command::ResetLayout
            )
        {
            return;
        }
        if matches!(
            cmd,
            Command::ApplyPreset(_)
                | Command::SwitchPreset(_)
                | Command::Windows(..)
                | Command::Monitor { grant: None, .. }
                | Command::EditPanel { .. }
                | Command::ConfigurePanel { .. }
                | Command::ResetLayout
                | Command::SetPeerPosition(..)
                | Command::SetPeerEdge(..)
                | Command::SetPeerHidden(..)
                | Command::SetDisplayHidden { .. }
        ) {
            self.automation.manual();
        }
        match cmd {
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
                if self
                    .shares
                    .get(&id)
                    .is_some_and(|s| s.stop.drop_zone().is_some())
                {
                    if !self.finish_drag(&id, &action) {
                        self.file_action(id.clone(), action);
                    }
                    self.file_hover(&id, n, false);
                }
            }
            Command::File(id, action) => {
                self.file_action(id, action);
                return;
            }
            Command::Forget(id) => {
                self.files.remove(&id);
                self.live.remove(&id);
                self.dialing.remove(&id);
                if self.remove_trusted(&local.id, &id).is_err() {
                    self.notice = "解除失败，无法写入本地数据库。".into()
                }
            }
            cmd @ (Command::SetRelay(_)
            | Command::SavePreset(_)
            | Command::BindPreset(..)
            | Command::ApplyPreset(_)
            | Command::DeletePreset(_)) => {
                let apply = if let Command::ApplyPreset(name) = &cmd {
                    Some(name.clone())
                } else {
                    None
                };
                if let Err(err) = self.workspace(&local.id, cmd) {
                    self.notice = err.to_string();
                } else if let Some(name) = apply {
                    self.window_command(local, name, WindowAction::Restore, tasks);
                }
            }
            cmd @ (Command::SetCorners(_)
            | Command::SetFullscreen(_)
            | Command::SetSendInput(..)
            | Command::SetReceiveInput(..)
            | Command::SetSpeed(..)
            | Command::SetGame(..)
            | Command::SetDropDestination(..)
            | Command::SetDirectFiles(..)
            | Command::SetClipboard(..)) => {
                let mut next = self.vault.clone();
                match cmd {
                    Command::SetCorners(v) => next.options.corners = v,
                    Command::SetFullscreen(v) => next.options.fullscreen = v,
                    Command::SetSendInput(id, enabled) if next.trusted.contains_key(&id) => {
                        if enabled {
                            next.options.block_send.remove(&id);
                        } else {
                            self.vault.options.block_send.insert(id.clone());
                            next.options.block_send.insert(id);
                        }
                    }
                    Command::SetReceiveInput(id, enabled) if next.trusted.contains_key(&id) => {
                        if enabled {
                            next.options.block_receive.remove(&id);
                        } else {
                            self.vault.options.block_receive.insert(id.clone());
                            next.options.block_receive.insert(id);
                        }
                    }
                    Command::SetSpeed(id, v)
                        if next.trusted.contains_key(&id) && (50..=200).contains(&v) =>
                    {
                        next.options.speed.insert(id, v);
                    }
                    Command::SetGame(id, true) if next.trusted.contains_key(&id) => {
                        next.options.game.insert(id);
                    }
                    Command::SetGame(id, false) => {
                        self.vault.options.game.remove(&id);
                        next.options.game.remove(&id);
                    }
                    Command::SetDropDestination(id, dest) if next.trusted.contains_key(&id) => {
                        if matches!(&dest, DropDestination::Folder(p) if !p.is_absolute() || p.to_str().is_none())
                        {
                            return;
                        }
                        next.options.drop_destinations.insert(id, dest);
                    }
                    Command::SetDirectFiles(id, true) if next.trusted.contains_key(&id) => {
                        next.options.direct_files = Some(id)
                    }
                    Command::SetDirectFiles(id, false)
                        if next.options.direct_files.as_ref() == Some(&id) =>
                    {
                        self.vault.options.direct_files = None;
                        next.options.direct_files = None;
                    }
                    Command::SetClipboard(id, true) if next.trusted.contains_key(&id) => {
                        next.options.clipboard.insert(id);
                    }
                    Command::SetClipboard(id, false) => {
                        self.vault.options.clipboard.remove(&id);
                        next.options.clipboard.remove(&id);
                    }
                    _ => return,
                }
                if self.persist(next).is_err() {
                    self.notice = "无法保存协同设置。".into();
                }
            }
            Command::SetMacShortcuts(enabled) => {
                let mut next = self.vault.clone();
                next.mac_shortcuts = enabled;
                if self.persist(next).is_err() {
                    self.notice = "保存 Mac 键盘映射设置失败。".into();
                }
            }
            Command::SetKeyboard(enabled) => {
                let mut next = self.vault.clone();
                next.keyboard = enabled;
                if self.persist(next).is_err() {
                    self.notice = "保存键盘共享设置失败。".into();
                    if !enabled {
                        self.vault.keyboard = false;
                    }
                }
            }
            Command::SetShareEnabled(enabled) => {
                let mut next = self.vault.clone();
                next.share_enabled = enabled;
                if self.persist(next).is_err() {
                    self.notice = "保存共享开关失败。".into();
                    if !enabled {
                        self.vault.share_enabled = false;
                        self.reconcile(local, tasks);
                    }
                    return;
                }
                self.share_error = None;
                for a in self.live.values_mut() {
                    a.failed = false;
                }
            }
            Command::SetShareConfig(config) => {
                if config.hz != 0 && ShareConfig::new(config.edge, config.hz).is_err() {
                    return;
                }
                if self.vault.share_config != config {
                    let mut next = self.vault.clone();
                    next.share_config = config;
                    if self.persist(next).is_err() {
                        self.notice = "保存共享配置失败。".into();
                        return;
                    }
                    self.share_error = None;
                }
            }
            Command::SetPeerEdge(id, edge) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.edge = edge;
                    dev.pos = None;
                    next.sync_placement(&local.id, &id);
                    if self.persist(next).is_err() {
                        self.notice = "保存设备方位失败。".into();
                        return;
                    }
                }
            }
            Command::SetPeerPosition(id, x, y, edge) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.pos = Some((x, y));
                    dev.edge = edge;
                    next.sync_placement(&local.id, &id);
                    if self.persist(next).is_err() {
                        self.notice = "保存设备位置失败。".into();
                        return;
                    }
                }
            }
            Command::SetPeerHidden(id, hidden) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.hidden = hidden;
                    if self.persist(next).is_err() {
                        self.notice = "保存设备可见性失败。".into();
                    }
                }
            }
            Command::SetHideOffline(hide) => {
                let mut next = self.vault.clone();
                next.hide_offline = hide;
                if self.persist(next).is_err() {
                    self.notice = "保存离线设备隐藏设置失败。".into();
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
                if self.persist(next).is_err() {
                    self.notice = "保存显示器可见性失败。".into();
                }
            }
            Command::EditPanel {
                peer,
                expected,
                edit,
            } => {
                if self.edit_panel(&local.id, &peer, &expected, edit).is_err() {
                    self.notice =
                        "接线或布局未保存。请将鼠标移回本机，检查连接并重新打开菜单。".into();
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
                    self.notice = "无法关联，请检查屏幕和端口是否重复。".into();
                }
            }
            Command::ProbeResults(results) => {
                // A failed scan must not leave an old input source on screen.
                for d in &mut self.local_displays {
                    d.probe = results
                        .iter()
                        .find(|(id, _)| id == &d.id)
                        .map(|(_, p)| p.clone())
                        .unwrap_or_default();
                    if let Some(model) = &d.probe.model {
                        d.name = model.clone();
                    }
                }
            }
            Command::ReportLocalDisplays(mut displays) => {
                for d in &mut displays {
                    if let Some(old) = self.local_displays.iter().find(|old| old.id == d.id) {
                        d.probe = old.probe.clone();
                        if let Some(model) = &d.probe.model {
                            d.name = model.clone();
                        }
                    }
                }
                if (Layout {
                    direct: false,
                    lazy_files: false,
                    continuous: false,
                    drag: false,
                    files: true,
                    ddc: Default::default(),
                    game: false,
                    clipboard: 0,
                    blocks_input: false,
                    handoff: true,
                    extended_keys: true,
                    relay: false,
                    keyboard: false,
                    plan: Default::default(),
                    enabled: true,
                    displays: displays.clone(),
                })
                .valid()
                {
                    if !self.local_displays.is_empty() && self.local_displays != displays {
                        // Re-negotiate virtual desktop size and origin on hotplug.
                        self.live.retain(|_, a| a.state != State::Connected);
                        self.retry.clear();
                    }
                    self.local_displays = displays;
                }
            }
            Command::SetThemeMode(mode) => {
                let mut next = self.vault.clone();
                next.theme_mode = mode;
                if self.persist(next).is_err() {
                    self.notice = "保存外观设置失败。".into();
                }
            }
            Command::SetLanguage(lang) => {
                let mut next = self.vault.clone();
                next.language = lang;
                if self.persist(next).is_err() {
                    self.notice = "保存语言设置失败。".into();
                }
            }
            Command::ResetLayout => {
                let mut next = self.vault.clone();
                for dev in next.trusted.values_mut() {
                    dev.pos = None;
                    dev.hidden = false;
                }
                next.local_hidden_displays.clear();
                for id in self.vault.panels.keys() {
                    next.sync_placement(&local.id, id);
                }
                if self.persist(next).is_err() {
                    self.notice = "重置布局失败。".into();
                }
            }
            Command::Scan => self.retry.clear(),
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
enum Event {
    FileCopy(Id, u64, u64, u64, Vec<std::path::PathBuf>),
    File(Id, u64, u8, u64, quinn::RecvStream),
    Automation(u64, Instant, Option<String>),
    Windows(windows::Completed),
    SceneWake,
    Monitor(u64, switching::Completion),
    Layout(Id, u64, Layout),
    Inbound(Option<Link>),
    Dialed(Id, u64, bool, Option<Link>),
    Approved(Id, u64, bool),
    Closed(Id, u64),
    ShareEnded(Id, u64, Option<String>),
}
async fn run_actor(
    local: Arc<Local>,
    vault: Vault,
    mut commands: mpsc::Receiver<Command>,
    updates: &watch::Sender<Snapshot>,
    save: fn(&Vault) -> Result<()>,
    monitor_io: MonitorIo,
) -> Result<()> {
    let daemon = ServiceDaemon::new()?;
    daemon.disable_interface(vec![mdns_sd::IfKind::IPv6, mdns_sd::IfKind::LoopbackV4])?;
    let ad = local.advertisement()?;
    let fullname = ad.get_fullname().to_owned();
    daemon.register(ad)?;
    let mut events = daemon.browse(SERVICE)?;
    let mut hub = Hub::new(vault, save);
    hub.monitor_io = monitor_io;
    let mut tasks = JoinSet::new();
    let mut progress = tokio::time::interval(Duration::from_millis(200));
    progress.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut rules = tokio::time::interval(Duration::from_millis(750));
    rules.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    let mut verify = Instant::now() + Duration::from_secs(15);
    loop {
        let next = hub.snapshot(&local);
        updates.send_if_modified(|old| {
            if *old != next {
                *old = next;
                true
            } else {
                false
            }
        });
        tokio::select! {
            _=hub.drop_changed.notified()=>{
                for (id,a) in &mut hub.live{
                    if !hub.shares.get(id).is_some_and(|s|s.stop.drop_target.hovered.load(std::sync::atomic::Ordering::Acquire)){a.direct.hover=false;}
                }
                hub.reconcile(&local,&mut tasks);
            }
            _=hub.drag_ready.notified()=>{},
            _=progress.tick(),if hub.files.values().any(|j|j.running())=>{},
            cmd=commands.recv()=>{
                let Some(cmd)=cmd else{break};
                if matches!(cmd,Command::Shutdown){break}
                if matches!(cmd,Command::Scan){
                    daemon.stop_browse(SERVICE)?;
                    events=daemon.browse(SERVICE)?;
                    verify=Instant::now();
                }
                hub.command(cmd,&local,&mut tasks)
            }
            event=events.recv_async()=>match event?{
                ServiceEvent::ServiceResolved(info)=>{
                    if let Some(peer)=Peer::parse(&info).filter(|p|p.id!=local.id)
                        &&(hub.found.len()<128||hub.found.contains_key(&peer.id)||hub.vault.trusted.contains_key(&peer.id)){
                        if hub.found.get(&peer.id).is_none_or(|old|old.addrs!=peer.addrs||old.cert!=peer.cert){
                            hub.retry.remove(&peer.id);
                        }
                        hub.found.insert(peer.id.clone(),peer);
                    }
                }
                ServiceEvent::ServiceRemoved(_,service)=>hub.found.retain(|_,p|p.service!=service),
                _=>{}
            },
            Some(incoming)=local.ep.accept(),if tasks.len()<64=>{
                let node=local.clone();
                tasks.spawn(async move{
                    let link=timeout(Duration::from_secs(6),async{node.identify(incoming.await?,None).await}).await.ok().and_then(Result::ok);
                    Event::Inbound(link)
                });
            }
            Some(event)=tasks.join_next()=>hub.handle(event?,&local,&mut tasks),
            _=rules.tick(),if hub.watching()=>hub.poll_rules(&mut tasks),
            _=tick.tick()=>{
                for (id,a) in &mut hub.live{
                    if a.state!=State::Connected{continue}
                    let path=a.conn.stats().path;
                    a.quality.sample(path.sent_packets,path.lost_packets,path.rtt.as_millis() as u32);
                    if local.id<*id && let std::net::IpAddr::V4(ip)=a.conn.remote_address().ip(){
                        let h=hub.history.entry(id.clone()).or_default();
                        let key=(a.source,ip);
                        if h.last!=Some(key){h.penalty=0;}
                        h.last=Some(key);
                        h.sampled=Some(Instant::now());
                        let penalty=(a.quality.jitter*2+a.quality.loss_permille/2).min(100);
                        h.penalty=(h.penalty*3/4).max(penalty);
                    }
                    if let Some(session)=hub.shares.get(id){
                        a.quality.peak=session.stop.inject_us.swap(0,std::sync::atomic::Ordering::Relaxed);
                        session.stop.rate.store(a.quality.rate(hub.vault.share_config.hz),std::sync::atomic::Ordering::Relaxed);
                    }
                }
                let now=Instant::now();
                if now>=verify{
                    for p in hub.found.values(){let _=daemon.verify(p.service.clone(),Duration::from_secs(4));}
                    verify=now+Duration::from_secs(20);
                }
                let ids:Vec<_>=hub.vault.trusted.keys().filter(|id|local.id<**id&&hub.retry.get(*id).is_none_or(|at|*at<=now)).cloned().collect();
                for id in ids{hub.dial(&local,id,false,&mut tasks)}
            }
        }
    }
    hub.stop_share();
    local.ep.close(0u32.into(), b"quit");
    if let Ok(done) = daemon.unregister(&fullname) {
        let _ = timeout(Duration::from_millis(350), done.recv_async()).await;
    }
    let _ = daemon.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests;
