//! Desktop client and the background actor's event loop. Only the actor mutates Hub.
use super::*;
use mdns_sd::{ServiceDaemon, ServiceEvent};
use tokio::sync::Notify;
use wire::SERVICE;

#[derive(Clone)]
pub struct Client {
    tx: mpsc::Sender<Command>,
    shutdown: Arc<Notify>,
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
        if matches!(cmd, Command::Shutdown) {
            // A full UI queue must never prevent input teardown.
            self.shutdown.notify_one();
        } else if let Err(mpsc::error::TrySendError::Full(_)) = self.tx.try_send(cmd) {
            eprintln!("Rikka command queue full");
        }
    }
    pub fn stop(&self) {
        self.send(Command::Shutdown);
        for _ in 0..100 {
            if self.rx.has_changed().is_err() {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }
    pub fn start() -> Self {
        Self::with_monitor(|_, _, _| false)
    }
    pub fn with_monitor(monitor_io: MonitorIo) -> Self {
        Self::launch(monitor_io, Vault::load, Vault::save)
    }
    fn launch(
        monitor_io: MonitorIo,
        load: impl FnOnce() -> Result<(std::fs::File, Vault)> + Send + 'static,
        save: fn(&Vault) -> Result<()>,
    ) -> Self {
        let (tx, mut commands) = mpsc::channel(32);
        let (updates, rx) = watch::channel(Snapshot::default());
        let shutdown = Arc::new(Notify::new());
        let exit = shutdown.clone();
        let replay = tx.downgrade();
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                let (guard, vault) = load()?;
                // The exclusive lock spans the entire run. A nonempty lock file
                // indicates that teardown did not finish on the previous run.
                let interrupted = guard.metadata()?.len() != 0;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    let mut displays = None;
                    let mut probes = None;
                    if interrupted {
                        updates.send_modify(|s| {
                            s.recovery = true;
                            s.language = vault.language;
                            s.theme_mode = vault.theme_mode;
                        });
                        loop {
                            match next_command(&mut commands, &exit).await {
                                Some(Command::ResumeStartup) => break,
                                Some(Command::ReportLocalDisplays(v)) => displays = Some(v),
                                Some(Command::ProbeResults(v)) => probes = Some(v),
                                None | Some(Command::Shutdown) => return Ok(()),
                                _ => {}
                            }
                        }
                    }
                    let name = wire::clean(&gethostname::gethostname().to_string_lossy());
                    let local = Local::new(
                        if name.is_empty() {
                            "Rikka".into()
                        } else {
                            name
                        },
                        vault.key()?,
                    )?;
                    guard.set_len(1)?;
                    if let Some(tx) = replay.upgrade() {
                        if let Some(v) = displays {
                            tx.try_send(Command::ReportLocalDisplays(v))?;
                        }
                        if let Some(v) = probes {
                            tx.try_send(Command::ProbeResults(v))?;
                        }
                    }
                    run_actor(
                        Arc::new(local),
                        vault,
                        commands,
                        exit,
                        &updates,
                        save,
                        monitor_io,
                    )
                    .await?;
                    guard.set_len(0)?;
                    Ok(())
                })
            };
            if let Err(err) = run() {
                eprintln!("Rikka: {err}");
                updates.send_modify(|s| {
                    s.ready = false;
                    s.recovery = false;
                    s.devices.clear();
                    s.notice = if err.to_string().contains("already running") {
                        "Rikka 已在运行，请切换到原窗口。"
                    } else {
                        "启动失败，请检查本地数据目录写入权限和局域网权限后重新打开。"
                    }
                    .into()
                });
            }
        });
        Self { tx, rx, shutdown }
    }
}
async fn next_command(
    commands: &mut mpsc::Receiver<Command>,
    shutdown: &Notify,
) -> Option<Command> {
    tokio::select! {
        biased;
        _ = shutdown.notified() => None,
        cmd = commands.recv() => cmd,
    }
}

pub(super) async fn run_actor(
    local: Arc<Local>,
    vault: Vault,
    mut commands: mpsc::Receiver<Command>,
    shutdown: Arc<Notify>,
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
    hub.lan_available = paths::lan_available();
    let mut tasks = JoinSet::new();
    let mut progress = tokio::time::interval(Duration::from_millis(200));
    progress.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut rules = tokio::time::interval(Duration::from_millis(750));
    rules.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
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
            _ = hub.drop_changed.notified() => {
                for (id, a) in &mut hub.live {
                    let hovered = hub.shares.get(id).is_some_and(|s| {
                        s.stop.drop_target.hovered.load(std::sync::atomic::Ordering::Acquire)
                    });
                    a.direct.hover &= hovered;
                }
                hub.reconcile(&local, &mut tasks);
            }
            _ = hub.drag_ready.notified() => {},
            _ = progress.tick(), if hub.files.values().any(files::Job::running) => {},
            cmd = next_command(&mut commands, &shutdown) => {
                let Some(cmd) = cmd else { break };
                if matches!(cmd, Command::Shutdown) { break }
                if matches!(cmd, Command::Scan) {
                    hub.lan_available=paths::lan_available();
                    daemon.stop_browse(SERVICE)?;
                    events = daemon.browse(SERVICE)?;
                    verify = Instant::now();
                }
                hub.command(cmd, &local, &mut tasks)
            }
            event = events.recv_async() => discover(&mut hub, &local, event?),
            Some(incoming) = local.ep.accept(), if tasks.len() < 64 => {
                let node = local.clone();
                tasks.spawn(async move {
                    let identify = async { node.identify(incoming.await?, None).await };
                    let link = timeout(Duration::from_secs(6), identify).await.ok().and_then(Result::ok);
                    Event::Inbound(link)
                });
            }
            Some(event) = tasks.join_next() => hub.handle(event?, &local, &mut tasks),
            _ = rules.tick(), if hub.watching() => hub.poll_rules(&mut tasks),
            _ = tick.tick() => maintain(&mut hub, &local, &daemon, &mut verify, &mut tasks),
        }
    }
    hub.stop_share();
    hub.files.clear();
    hub.live.clear();
    local.ep.close(0u32.into(), b"quit");
    if let Ok(done) = daemon.unregister(&fullname) {
        let _ = timeout(Duration::from_millis(350), done.recv_async()).await;
    }
    let _ = daemon.shutdown();
    Ok(())
}

fn discover(hub: &mut Hub, local: &Local, event: ServiceEvent) {
    match event {
        ServiceEvent::ServiceResolved(info) => {
            let Some(peer) = Peer::parse(&info).filter(|p| p.id != local.id) else {
                return;
            };
            let previous = hub.found.get(&peer.id);
            if hub.found.len() >= 128
                && previous.is_none()
                && !hub.vault.trusted.contains_key(&peer.id)
            {
                return;
            }
            if previous.is_none_or(|old| old.addrs != peer.addrs || old.cert != peer.cert) {
                hub.retry.remove(&peer.id);
            }
            hub.found.insert(peer.id.clone(), peer);
        }
        ServiceEvent::ServiceRemoved(_, service) => hub.found.retain(|_, p| p.service != service),
        _ => {}
    }
}

fn maintain(
    hub: &mut Hub,
    local: &Arc<Local>,
    daemon: &ServiceDaemon,
    verify: &mut Instant,
    tasks: &mut JoinSet<Event>,
) {
    for (id, a) in &mut hub.live {
        if a.state != State::Connected {
            continue;
        }
        let path = a.conn.stats().path;
        a.quality.sample(
            path.sent_packets,
            path.lost_packets,
            path.rtt.as_millis() as u32,
        );
        if local.id < *id
            && let std::net::IpAddr::V4(ip) = a.conn.remote_address().ip()
        {
            let h = hub.history.entry(id.clone()).or_default();
            let key = (a.source, ip);
            if h.last != Some(key) {
                h.penalty = 0;
            }
            h.last = Some(key);
            h.sampled = Some(Instant::now());
            let penalty = (a.quality.jitter * 2 + a.quality.loss_permille / 2).min(100);
            h.penalty = (h.penalty * 3 / 4).max(penalty);
        }
        if let Some(session) = hub.shares.get(id) {
            a.quality.peak = session
                .stop
                .inject_us
                .swap(0, std::sync::atomic::Ordering::Relaxed);
            session.stop.rate.store(
                a.quality.rate(hub.vault.share_config.hz),
                std::sync::atomic::Ordering::Relaxed,
            );
        }
    }
    let now = Instant::now();
    if now >= *verify {
        for p in hub.found.values() {
            let _ = daemon.verify(p.service.clone(), Duration::from_secs(4));
        }
        *verify = now + Duration::from_secs(20);
    }
    let ids: Vec<_> = hub
        .vault
        .trusted
        .keys()
        .filter(|id| local.id < **id && hub.retry.get(*id).is_none_or(|at| *at <= now))
        .cloned()
        .collect();
    for id in ids {
        hub.dial(local, id, false, tasks)
    }
}

#[cfg(test)]
#[tokio::test]
async fn shutdown_preempts_full_command_queue() {
    let (tx, mut commands) = mpsc::channel(1);
    let (_, rx) = watch::channel(Snapshot::default());
    let client = Client {
        tx,
        rx,
        shutdown: Default::default(),
    };
    client.send(Command::Scan);
    client.clone().send(Command::Shutdown);
    assert!(
        next_command(&mut commands, &client.shutdown)
            .await
            .is_none()
    );
    assert!(matches!(commands.try_recv(), Ok(Command::Scan)));
}

#[cfg(test)]
fn interrupted_client() -> Result<(Client, std::fs::File)> {
    let file = tempfile::tempfile()?;
    file.set_len(1)?;
    let guard = file.try_clone()?;
    let c = Client::launch(
        |_, _, _| false,
        move || Ok((guard, Vault::new()?)),
        |_| Ok(()),
    );
    Ok((c, file))
}

#[cfg(test)]
#[tokio::test]
async fn interrupted_session_does_not_start_on_scan_or_quit() -> Result<()> {
    let (mut c, file) = interrupted_client()?;
    let s = timeout(Duration::from_secs(2), c.changed()).await?.unwrap();
    assert!(s.recovery && !s.ready);
    c.send(Command::Scan);
    c.stop();
    assert!(c.rx.has_changed().is_err());
    assert!(!c.snapshot().ready);
    assert_eq!(file.metadata()?.len(), 1);
    Ok(())
}

#[cfg(test)]
#[tokio::test]
#[ignore = "starts LAN discovery with a temporary identity"]
async fn resume_and_clean_exit_clear_marker() -> Result<()> {
    let (mut c, file) = interrupted_client()?;
    timeout(Duration::from_secs(5), async {
        assert!(c.changed().await.unwrap().recovery);
        c.send(Command::ResumeStartup);
        let s = c.changed().await.unwrap();
        assert!(s.ready && !s.recovery);
        c.stop();
    })
    .await?;
    assert_eq!(file.metadata()?.len(), 0);
    Ok(())
}
