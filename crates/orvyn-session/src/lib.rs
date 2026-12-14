//! A single background actor owns discovery, pending approvals and live connections.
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
pub use store::{DisplayInfo, LanguagePref, ThemeMode};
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
    pub name: String,
    pub os: String,
    pub local_displays: Vec<DisplayInfo>,
    pub devices: Vec<Device>,
    pub notice: String,
    pub ready: bool,
    pub share_enabled: bool,
    pub share_config: ShareConfig,
    pub share_state: ShareState,
    pub hide_offline: bool,
    pub theme_mode: ThemeMode,
    pub language: LanguagePref,
}
impl Default for Snapshot {
    fn default() -> Self {
        Self {
            name: String::new(),
            os: std::env::consts::OS.to_owned(),
            local_displays: Vec::new(),
            devices: Vec::new(),
            notice: String::new(),
            ready: false,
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
    Pair(Id),
    Allow(Id, u64),
    Cancel(Id, u64),
    Forget(Id),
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
    ReportLocalDisplays(Vec<DisplayInfo>),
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
                    run_actor(Arc::new(local), vault, commands, &updates, Vault::save).await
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
    id: Id,
    generation: u64,
    stop: StopHandle,
}
impl Drop for ShareSession {
    fn drop(&mut self) {
        self.stop.stop();
    }
}

struct Active {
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
    vault: Vault,
    local_displays: Vec<DisplayInfo>,
    found: BTreeMap<Id, Peer>,
    live: BTreeMap<Id, Active>,
    dialing: BTreeMap<Id, u64>,
    retry: BTreeMap<Id, Instant>,
    notice: String,
    seq: u64,
    share: Option<ShareSession>,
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
            vault,
            local_displays: Vec::new(),
            found: BTreeMap::new(),
            live: BTreeMap::new(),
            dialing: BTreeMap::new(),
            retry: BTreeMap::new(),
            notice: String::new(),
            seq: 0,
            share: None,
            share_error: None,
            save,
            run_share,
        }
    }
    fn share_state(&self) -> ShareState {
        if let Some(s) = &self.share {
            ShareState::Active(s.id.clone())
        } else if let Some(err) = &self.share_error {
            ShareState::Unavailable(err.clone())
        } else if !self.vault.share_enabled {
            ShareState::Paused
        } else {
            ShareState::Idle
        }
    }
    fn stop_share(&mut self) {
        self.share = None;
    }
    fn maybe_start_share(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        if !self.vault.share_enabled || self.share.is_some() {
            return;
        }
        let Some((id, conn)) = self
            .live
            .iter()
            .find(|(_, a)| matches!(a.state, State::Connected))
            .map(|(id, a)| (id.clone(), a.conn.clone()))
        else {
            return;
        };
        self.seq += 1;
        let generation = self.seq;
        let stop = StopHandle::new();
        let initiator = local.id < id;
        let edge = self
            .vault
            .trusted
            .get(&id)
            .map(|d| d.edge)
            .unwrap_or(self.vault.share_config.edge);
        let config = ShareConfig {
            edge,
            hz: self.vault.share_config.hz,
        };
        let runner = self.run_share;
        self.share_error = None;
        self.share = Some(ShareSession {
            id: id.clone(),
            generation,
            stop: stop.clone(),
        });
        tasks.spawn(async move {
            let err = runner(conn, initiator, config, stop)
                .await
                .err()
                .map(|e| e.to_string());
            Event::ShareEnded(id, generation, err)
        });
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
            let displays = trusted.map(|t| t.displays.clone()).unwrap_or_default();
            devices.push(Device {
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
                d.hidden = self.vault.local_hidden_displays.contains(&d.id);
                d
            })
            .collect();
        Snapshot {
            name: local.name.clone(),
            os: std::env::consts::OS.to_owned(),
            local_displays,
            devices,
            notice: self.notice.clone(),
            ready: true,
            share_enabled: self.vault.share_enabled,
            share_config: self.vault.share_config,
            share_state: self.share_state(),
            hide_offline: self.vault.hide_offline,
            theme_mode: self.vault.theme_mode,
            language: self.vault.language,
        }
    }
    fn persist(&mut self, next: Vault) -> Result<()> {
        (self.save)(&next)?;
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
        let edge = existing
            .as_ref()
            .map(|t| t.edge)
            .unwrap_or(next.share_config.edge);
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
    fn remove_trusted(&mut self, id: &Id) -> Result<()> {
        let mut next = self.vault.clone();
        next.trusted.remove(id);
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
        let local = local.clone();
        tasks.spawn(async move {
            let link = timeout(Duration::from_secs(14), local.dial(&peer, manual))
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
                let conn = a.conn.clone();
                tasks.spawn(async move {
                    conn.closed().await;
                    Event::Closed(id, n)
                });
                self.maybe_start_share(local, tasks);
            }
            Event::Closed(id, n) if self.live.get(&id).is_some_and(|a| a.generation == n) => {
                if self.share.as_ref().is_some_and(|s| s.id == id) {
                    self.stop_share();
                }
                self.live.remove(&id);
                self.maybe_start_share(local, tasks);
            }
            Event::ShareEnded(id, n, err)
                if self
                    .share
                    .as_ref()
                    .is_some_and(|s| s.id == id && s.generation == n) =>
            {
                self.share = None;
                if let Some(msg) = err {
                    self.share_error = Some(msg);
                } else if self
                    .live
                    .get(&id)
                    .is_some_and(|a| matches!(a.state, State::Connected))
                {
                    // Clean exit (e.g. Esc pressed on either computer) pauses sharing
                    // instead of looping immediately.
                    let mut next = self.vault.clone();
                    next.share_enabled = false;
                    let _ = self.persist(next);
                }
            }
            _ => {}
        }
    }
    fn command(&mut self, cmd: Command, local: &Arc<Local>, tasks: &mut JoinSet<Event>) {
        self.notice.clear();
        match cmd {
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
            Command::Forget(id) => {
                if self.share.as_ref().is_some_and(|s| s.id == id) {
                    self.stop_share();
                }
                self.live.remove(&id);
                self.dialing.remove(&id);
                if self.remove_trusted(&id).is_err() {
                    self.notice = "解除失败，无法写入本地数据库。".into()
                }
            }
            Command::SetShareEnabled(enabled) => {
                let mut next = self.vault.clone();
                next.share_enabled = enabled;
                if self.persist(next).is_err() {
                    self.notice = "保存共享开关失败。".into();
                    return;
                }
                self.share_error = None;
                if enabled {
                    self.maybe_start_share(local, tasks);
                } else {
                    self.stop_share();
                }
            }
            Command::SetShareConfig(config) => {
                if self.vault.share_config != config {
                    let mut next = self.vault.clone();
                    next.share_config = config;
                    if self.persist(next).is_err() {
                        self.notice = "保存共享配置失败。".into();
                        return;
                    }
                    self.share_error = None;
                    if self.share.is_some() {
                        self.stop_share();
                        self.maybe_start_share(local, tasks);
                    }
                }
            }
            Command::SetPeerEdge(id, edge) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.edge = edge;
                    dev.pos = None;
                    if self.persist(next).is_err() {
                        self.notice = "保存设备方位失败。".into();
                        return;
                    }
                }
                if self.share.as_ref().is_some_and(|s| s.id == id) {
                    self.share_error = None;
                    self.stop_share();
                    self.maybe_start_share(local, tasks);
                }
            }
            Command::SetPeerPosition(id, x, y, edge) => {
                let mut next = self.vault.clone();
                if let Some(dev) = next.trusted.get_mut(&id) {
                    dev.pos = Some((x, y));
                    dev.edge = edge;
                    if self.persist(next).is_err() {
                        self.notice = "保存设备位置失败。".into();
                        return;
                    }
                }
                if self.share.as_ref().is_some_and(|s| s.id == id) {
                    self.share_error = None;
                    self.stop_share();
                    self.maybe_start_share(local, tasks);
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
            Command::ReportLocalDisplays(displays) => {
                self.local_displays = displays;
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
                if self.persist(next).is_err() {
                    self.notice = "重置布局失败。".into();
                }
            }
            Command::Scan => self.retry.clear(),
            Command::Shutdown => {
                self.stop_share();
            }
            #[cfg(test)]
            Command::Disconnect => {
                self.stop_share();
                self.live.clear();
            }
        }
    }
}
enum Event {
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
) -> Result<()> {
    let daemon = ServiceDaemon::new()?;
    daemon.disable_interface(vec![mdns_sd::IfKind::IPv6, mdns_sd::IfKind::LoopbackV4])?;
    let ad = local.advertisement()?;
    let fullname = ad.get_fullname().to_owned();
    daemon.register(ad)?;
    let mut events = daemon.browse(SERVICE)?;
    let mut hub = Hub::new(vault, save);
    let mut tasks = JoinSet::new();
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
            _=tick.tick()=>{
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
    local.ep.close(0u32.into(), b"quit");
    if let Ok(done) = daemon.unregister(&fullname) {
        let _ = timeout(Duration::from_millis(350), done.recv_async()).await;
    }
    let _ = daemon.shutdown();
    Ok(())
}

#[cfg(test)]
mod tests;
