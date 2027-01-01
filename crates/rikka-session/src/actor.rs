//! Desktop client and the background actor's event loop. Only the actor mutates Hub.
use super::*;
use discovery::Discovery;
use mdns_sd::ServiceEvent;
use tokio::sync::Notify;

#[derive(Clone)]
pub struct Client {
    tx: mpsc::Sender<Command>,
    control: mpsc::UnboundedSender<Command>,
    shutdown: Arc<Notify>,
    rx: watch::Receiver<Snapshot>,
}
pub(super) fn current_boot_id() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        #[repr(C)]
        struct Timeval {
            tv_sec: i64,
            tv_usec: i32,
            _pad: i32,
        }
        unsafe extern "C" {
            fn sysctlbyname(
                name: *const std::ffi::c_char,
                oldp: *mut std::ffi::c_void,
                oldlenp: *mut usize,
                newp: *mut std::ffi::c_void,
                newlen: usize,
            ) -> i32;
        }
        let mut tv = Timeval {
            tv_sec: 0,
            tv_usec: 0,
            _pad: 0,
        };
        let mut len = std::mem::size_of::<Timeval>();
        // SAFETY: `kern.boottime` is NUL-terminated and writes into `tv` of size `len`.
        let rc = unsafe {
            sysctlbyname(
                c"kern.boottime".as_ptr(),
                (&raw mut tv).cast(),
                &raw mut len,
                std::ptr::null_mut(),
                0,
            )
        };
        if rc == 0 && tv.tv_sec > 0 {
            return Some(format!("boot:{}", tv.tv_sec));
        }
        None
    }
    #[cfg(target_os = "linux")]
    {
        let id = std::fs::read_to_string("/proc/sys/kernel/random/boot_id").ok()?;
        let id = id.trim();
        (!id.is_empty()).then(|| format!("boot:{id}"))
    }
    #[cfg(windows)]
    {
        use std::ffi::c_void;
        const TOKEN_QUERY: u32 = 0x0008;
        const TOKEN_STATISTICS_CLASS: u32 = 10;

        #[repr(C)]
        struct Luid {
            low_part: u32,
            high_part: i32,
        }
        #[repr(C)]
        struct TokenStatistics {
            token_id: Luid,
            authentication_id: Luid,
            expiration_time: i64,
            token_type: u32,
            impersonation_level: u32,
            dynamic_charged: u32,
            dynamic_available: u32,
            group_count: u32,
            privilege_count: u32,
            modified_id: Luid,
        }

        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut c_void;
            fn CloseHandle(handle: *mut c_void) -> i32;
        }
        #[link(name = "advapi32")]
        unsafe extern "system" {
            fn OpenProcessToken(
                process_handle: *mut c_void,
                desired_access: u32,
                token_handle: *mut *mut c_void,
            ) -> i32;
            fn GetTokenInformation(
                token_handle: *mut c_void,
                token_information_class: u32,
                token_information: *mut c_void,
                token_information_length: u32,
                return_length: *mut u32,
            ) -> i32;
        }

        let mut token = std::ptr::null_mut();
        // SAFETY: `GetCurrentProcess()` returns a pseudo-handle; `token` is closed before returning.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) } == 0
            || token.is_null()
        {
            return None;
        }
        // SAFETY: `TokenStatistics` is a plain C struct matching Win32 `TOKEN_STATISTICS` (56 bytes).
        let mut stats: TokenStatistics = unsafe { std::mem::zeroed() };
        let mut returned = 0u32;
        // SAFETY: `token` is a valid open process token with `TOKEN_QUERY`, and
        // `stats` is a writable `TokenStatistics` buffer of matching byte length.
        let ok = unsafe {
            GetTokenInformation(
                token,
                TOKEN_STATISTICS_CLASS,
                (&raw mut stats).cast(),
                std::mem::size_of::<TokenStatistics>() as u32,
                &raw mut returned,
            )
        };
        // SAFETY: `token` was opened by `OpenProcessToken` above and is closed once.
        unsafe { CloseHandle(token) };
        if ok != 0
            && (stats.authentication_id.low_part != 0 || stats.authentication_id.high_part != 0)
        {
            return Some(format!(
                "boot:{:08x}{:08x}",
                stats.authentication_id.high_part as u32, stats.authentication_id.low_part
            ));
        }
        None
    }
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    {
        None
    }
}

fn was_interrupted(guard: &mut std::fs::File, boot_id: Option<&str>) -> Result<bool> {
    use std::io::{Read, Seek, SeekFrom};
    if guard.metadata()?.len() == 0 {
        return Ok(false);
    }
    guard.seek(SeekFrom::Start(0))?;
    let mut raw = Vec::new();
    guard.take(128).read_to_end(&mut raw)?;
    if let (Some(current), Ok(saved)) = (boot_id, std::str::from_utf8(&raw)) {
        let saved = saved.trim();
        if saved.starts_with("boot:") && saved != current {
            // The previous session ended during an OS shutdown/reboot rather than a same-boot crash.
            return Ok(false);
        }
    }
    Ok(true)
}

fn write_marker(guard: &mut std::fs::File, boot_id: Option<&str>) -> Result<()> {
    use std::io::{Seek, SeekFrom, Write};
    guard.set_len(0)?;
    guard.seek(SeekFrom::Start(0))?;
    if let Some(id) = boot_id {
        guard.write_all(id.as_bytes())?;
    } else {
        guard.set_len(1)?;
    }
    Ok(())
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
        if !self.try_send(cmd) {
            tracing::warn!("rikka session stopped or queue full; command dropped");
        }
    }
    /// True means enqueued, not necessarily applied.
    pub fn try_send(&self, cmd: Command) -> bool {
        if matches!(cmd, Command::Shutdown) {
            // A full UI queue must never prevent input teardown.
            self.shutdown.notify_one();
            true
        } else if cmd.control() {
            self.control.send(cmd).is_ok()
        } else {
            self.tx.try_send(cmd).is_ok()
        }
    }
    pub fn stop(&self) {
        self.send(Command::Shutdown);
        for _ in 0..200 {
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
        Self::with_startup(monitor_io, false)
    }
    pub fn with_startup(monitor_io: MonitorIo, after_update: bool) -> Self {
        Self::with_app_version(monitor_io, after_update, "")
    }
    pub fn with_app_version(
        monitor_io: MonitorIo,
        after_update: bool,
        app_version: impl Into<String>,
    ) -> Self {
        Self::launch(
            monitor_io,
            after_update,
            app_version.into(),
            store::audio_guard_path(),
            Vault::load,
            Vault::save,
        )
    }
    fn launch(
        monitor_io: MonitorIo,
        after_update: bool,
        app_version: String,
        audio_guard_path: Option<std::path::PathBuf>,
        load: impl FnOnce() -> Result<(std::fs::File, Vault)> + Send + 'static,
        save: fn(&Vault) -> Result<()>,
    ) -> Self {
        let (tx, rx_commands) = mpsc::channel(32);
        let (control, priority) = mpsc::unbounded_channel();
        let kvm_control = control.clone();
        let peer_switch_control = control.clone();
        let mut commands = Inbox {
            normal: rx_commands,
            priority,
            protection: Default::default(),
            after_update,
            audio_guard_path,
            audio_crash_tripped: false,
            kvm_trigger: Some(Arc::new(move || {
                let _ = kvm_control.send(Command::CycleKvm(None));
            })),
            peer_switch_trigger: Some(Arc::new(move |id: String| {
                let _ = peer_switch_control.send(Command::SwitchToPeer(id));
            })),
        };
        let (updates, rx) = watch::channel(Snapshot::default());
        let shutdown = Arc::new(Notify::new());
        let exit = shutdown.clone();
        let replay = tx.downgrade();
        std::thread::spawn(move || {
            let run = || -> Result<()> {
                let (mut guard, mut vault) = load()?;
                rikka_input::set_verbose_diagnostics(vault.verbose_input);
                // If the previous run crashed during native audio startup, clear
                // persisted audio switches immediately so the app cannot enter a
                // restart crash loop.
                if let Some(guard_path) = commands.audio_guard_path.as_deref()
                    && audio::recover_from_crash_guard(guard_path, &mut vault)
                {
                    commands.audio_crash_tripped = true;
                    if let Err(err) = save(&vault) {
                        tracing::warn!(
                            error = %err,
                            "failed to persist vault after audio crash-loop recovery"
                        );
                    }
                }
                // The exclusive lock spans the entire run. A nonempty lock file from
                // the same boot indicates that teardown did not finish on the previous run.
                let boot_id = current_boot_id();
                commands.protection = safety::Protection::startup(&mut guard, &mut vault)?;
                let review = commands.protection.review;
                let interrupted = !review && was_interrupted(&mut guard, boot_id.as_deref())?;
                let runtime = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                runtime.block_on(async {
                    tokio::task::spawn_blocking(|| {
                        files::prune_stale_staging_dirs();
                        media::prune_stale_artwork();
                    });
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
                    let local = Local::with_app_version(
                        if name.is_empty() {
                            "rikka".into()
                        } else {
                            name
                        },
                        app_version,
                        vault.key()?,
                    )?;
                    if !review {
                        write_marker(&mut guard, boot_id.as_deref())?;
                    }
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
                    if !safety::pending(&mut guard)? {
                        guard.set_len(0)?;
                    }
                    Ok(())
                })
            };
            if let Err(err) = run() {
                tracing::error!(error = %err, "rikka session stopped with error");
                updates.send_modify(|s| {
                    s.ready = false;
                    s.recovery = false;
                    s.devices.clear();
                    s.notice = Some(if err.to_string().contains("already running") {
                        SessionNotice::AlreadyRunning
                    } else {
                        SessionNotice::StartupFailed
                    });
                });
            }
        });
        Self {
            tx,
            rx,
            shutdown,
            control,
        }
    }
}
pub(super) struct Inbox {
    normal: mpsc::Receiver<Command>,
    priority: mpsc::UnboundedReceiver<Command>,
    protection: safety::Protection,
    after_update: bool,
    audio_guard_path: Option<std::path::PathBuf>,
    audio_crash_tripped: bool,
    kvm_trigger: Option<Arc<dyn Fn() + Send + Sync>>,
    peer_switch_trigger: Option<Arc<dyn Fn(String) + Send + Sync>>,
}
#[cfg(test)]
impl Inbox {
    pub(super) fn after_update(normal: mpsc::Receiver<Command>) -> Self {
        Self {
            after_update: true,
            ..normal.into()
        }
    }
}
#[cfg(test)]
impl From<mpsc::Receiver<Command>> for Inbox {
    fn from(normal: mpsc::Receiver<Command>) -> Self {
        Self {
            normal,
            priority: mpsc::unbounded_channel().1,
            protection: Default::default(),
            after_update: false,
            audio_guard_path: None,
            audio_crash_tripped: false,
            kvm_trigger: None,
            peer_switch_trigger: None,
        }
    }
}
async fn next_command(commands: &mut Inbox, shutdown: &Notify) -> Option<Command> {
    tokio::select! {
        biased;
        _ = shutdown.notified() => None,
        Some(cmd) = commands.priority.recv() => Some(cmd),
        cmd = commands.normal.recv() => cmd,
    }
}

pub(super) async fn run_actor(
    local: Arc<Local>,
    vault: Vault,
    mut commands: Inbox,
    shutdown: Arc<Notify>,
    updates: &watch::Sender<Snapshot>,
    save: fn(&Vault) -> Result<()>,
    monitor_io: MonitorIo,
) -> Result<()> {
    let mut hub = Hub::new(vault, save);
    hub.protection = std::mem::take(&mut commands.protection);
    hub.audio.configure_crash_guard(
        commands.audio_guard_path.take(),
        commands.audio_crash_tripped,
    );
    hub.kvm_trigger = commands.kvm_trigger.take();
    hub.peer_switch_trigger = commands.peer_switch_trigger.take();
    hub.monitor_io = monitor_io;
    let mut discovery = Discovery::start(&local, &mut hub, commands.after_update);
    let mut tasks = JoinSet::new();
    let mut progress = tokio::time::interval(Duration::from_millis(200));
    progress.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut rules = tokio::time::interval(Duration::from_millis(750));
    rules.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut tick = tokio::time::interval(Duration::from_secs(2));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut verify = Instant::now() + Duration::from_secs(15);
    let mut last_wall = std::time::SystemTime::now();
    let mut hotplug = hotplug::Hotplug::default();
    loop {
        hub.observe_ready();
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
            _ = hub.input_ready.notified() => {},
            _ = hub.clip_changed.notified() => {},
            _ = progress.tick(), if hub.files.values().any(files::Job::running) => {},
            cmd = hotplug.settled() => hub.command(cmd,&local,&mut tasks),
            cmd = next_command(&mut commands, &shutdown) => {
                let Some(cmd) = cmd else { break };
                if matches!(cmd, Command::Shutdown) { break }
                if matches!(cmd, Command::Scan) {
                    discovery.on_wake(&local, &mut hub);
                    verify = Instant::now();
                }
                if let Some(cmd)=hotplug.filter(cmd){hub.command(cmd, &local, &mut tasks)}
            }
            event = discovery.event() => match event {
                Some(event) => discover(&mut hub, &local, event),
                None => discovery.disconnected(&mut hub),
            },
            Some(incoming) = local.ep.accept(), if tasks.len() < 64 => {
                if hub.vault.options.all_paused {incoming.refuse(); continue;}
                let node = local.clone();
                tasks.spawn(async move {
                    let identify = async { node.identify(incoming.await?, None).await };
                    let link = match timeout(Duration::from_secs(6), identify).await {
                        Ok(Ok(link)) => Some(link),
                        Ok(Err(err)) => {
                            tracing::warn!(error = %err, "inbound QUIC handshake/identify failed");
                            None
                        }
                        Err(_) => {
                            tracing::warn!("inbound QUIC handshake/identify timed out");
                            None
                        }
                    };
                    Event::Inbound(link)
                });
            }
            Some(event) = tasks.join_next() => match event {
                Ok(event) => {
                    if let Event::Closed(id, generation) = &event
                        && let Some(peer) = hub.live.get(id)
                        && peer.generation == *generation && peer.state == State::Connected
                    {
                        discovery.link_lost(id, Disconnect::reason(&peer.conn), Instant::now());
                    }
                    hub.handle(event, &local, &mut tasks);
                }
                Err(err) => {
                    if let Some(event) = hub.failed_worker(err.id()) {
                        hub.handle(event,&local,&mut tasks);
                    } else {
                        tracing::error!(error = %err, "session background task failed");
                    }
                }
            },
            _ = rules.tick(), if hub.watching() => hub.poll_rules(&mut tasks),
            _ = tick.tick() => {
                let now_wall = std::time::SystemTime::now();
                if sleep_detected(last_wall, now_wall) {
                    tracing::info!("system wake detected; refreshing LAN discovery and peer reconnects");
                    hub.wol_armed = true;
                    hub.retry_inputs();
                    discovery.on_wake(&local, &mut hub);
                    verify = Instant::now();
                }
                last_wall = now_wall;
                discovery.tick(&local,&mut hub).await;
                maintain(&mut hub, &local, &discovery, &mut verify, &mut tasks)
            },
        }
    }
    commands.priority.close();
    hub.pause_all();
    // A quit immediately after a revoke must not leave the old grant on disk.
    while let Ok(cmd) = commands.priority.try_recv() {
        if cmd.restricts() {
            hub.command(cmd, &local, &mut tasks);
        }
    }
    hub.retry_permissions();
    if hub.protection.dirty || hub.protection.review {
        hub.protection.mark(true)?;
    }
    local.ep.close(0u32.into(), b"quit");
    discovery.stop().await;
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
    discovery: &Discovery,
    verify: &mut Instant,
    tasks: &mut JoinSet<Event>,
) {
    static LAST_STAGING_PRUNE: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    const STAGING_PRUNE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
    let now = Instant::now();
    if let Ok(mut last) = LAST_STAGING_PRUNE.try_lock()
        && last.is_none_or(|t| now.saturating_duration_since(t) >= STAGING_PRUNE_INTERVAL)
    {
        *last = Some(now);
        tokio::task::spawn_blocking(|| {
            files::prune_stale_staging_dirs();
            media::prune_stale_artwork();
        });
    }
    hub.retry_permissions();
    hub.cancel_stalled_inputs(now);
    hub.prune_stale_partials(now);
    hub.retry_layouts(local, tasks);
    hub.poll_local_media(tasks);
    hub.sync_wallpapers_to_peers(tasks);
    let sample_ts = telemetry::now_unix_secs();
    let mut flush_rows = Vec::new();
    for (id, a) in &mut hub.live {
        if a.state != State::Connected {
            continue;
        }
        let path = a.conn.stats().path;
        let rtt_ms = path.rtt.as_millis() as u32;
        a.quality
            .sample(path.sent_packets, path.lost_packets, rtt_ms);
        let effective_hz = a.quality.rate(hub.vault.share_config.hz);
        if let Some(finished) = hub.telemetry.record(
            id,
            telemetry::LinkSample {
                ts: sample_ts,
                rtt_ms,
                max_rtt_ms: rtt_ms,
                jitter_ms: a.quality.jitter,
                loss_permille: a.quality.loss_permille,
                effective_hz,
            },
        ) {
            flush_rows.push(finished);
        }
        if local.id < *id {
            let ip = wire::normalize_ip(a.conn.remote_address().ip());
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
            session
                .stop
                .rate
                .store(effective_hz, std::sync::atomic::Ordering::Relaxed);
            let redundant = a.quality.loss_permille >= 5 || a.quality.jitter >= 6;
            session
                .stop
                .motion_redundancy
                .store(redundant, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let now = Instant::now();
    let retention_days = hub.vault.options.telemetry_retention_days;
    let should_prune = retention_days > 0 && hub.telemetry.should_prune(now);
    if retention_days > 0 && (!flush_rows.is_empty() || should_prune) {
        tokio::task::spawn_blocking(move || {
            if let Err(err) = telemetry::persist_batch(flush_rows, retention_days, should_prune) {
                tracing::debug!(error = %err, "telemetry batch write failed");
            }
        });
    }
    if now >= *verify {
        for p in hub.found.values() {
            discovery.verify(&p.service);
        }
        *verify = now + Duration::from_secs(20);
    }
    let ids: Vec<_> = hub
        .vault
        .trusted
        .keys()
        .filter(|id| {
            let allow_direct =
                local.id < **id || (!hub.found.contains_key(*id) && hub.cached_peer(id).is_some());
            allow_direct && hub.retry.get(*id).is_none_or(|at| *at <= now)
        })
        .cloned()
        .collect();
    for id in ids {
        hub.dial(local, id, false, tasks)
    }
    for id in hub.introduced_dials(&local.id, now) {
        hub.dial(local, id, true, tasks)
    }
    if hub.wol_armed && !hub.vault.options.all_paused {
        hub.wol_armed = false;
        let macs: Vec<[u8; 6]> = hub
            .vault
            .trusted
            .keys()
            .filter(|id| {
                !hub.live.contains_key(*id)
                    && !hub.dialing.contains_key(*id)
                    && !hub.found.contains_key(*id)
            })
            .filter_map(|id| hub.vault.options.wake_macs.get(id))
            .filter_map(|raw| wol::parse_mac(raw))
            .collect();
        if !macs.is_empty() {
            tasks.spawn_blocking(move || {
                for mac in macs {
                    wol::send(mac);
                }
                Event::SceneWake
            });
        }
    }
}

fn sleep_detected(previous: std::time::SystemTime, now: std::time::SystemTime) -> bool {
    now.duration_since(previous)
        .is_ok_and(|elapsed| elapsed >= Duration::from_secs(8))
}

#[cfg(test)]
#[test]
fn sleep_gap_detection_ignores_normal_ticks_and_clock_rollback() {
    let base = std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1_000);
    assert!(!sleep_detected(base, base + Duration::from_secs(2)));
    assert!(!sleep_detected(base, base + Duration::from_secs(7)));
    assert!(!sleep_detected(base, base - Duration::from_secs(60)));
    assert!(sleep_detected(base, base + Duration::from_secs(8)));
    assert!(sleep_detected(base, base + Duration::from_secs(3600)));
}

#[cfg(test)]
#[tokio::test]
async fn shutdown_preempts_full_command_queue() {
    let (tx, normal) = mpsc::channel(1);
    let (control, priority) = mpsc::unbounded_channel();
    let mut commands = Inbox {
        normal,
        priority,
        protection: Default::default(),
        after_update: false,
        audio_guard_path: None,
        audio_crash_tripped: false,
        kvm_trigger: None,
        peer_switch_trigger: None,
    };
    let (_, rx) = watch::channel(Snapshot::default());
    let client = Client {
        tx,
        control,
        rx,
        shutdown: Default::default(),
    };
    client.send(Command::Scan);
    client.send(Command::SetShareEnabled(true));
    client.send(Command::SetShareEnabled(false));
    client.send(Command::Forget("peer".into()));
    for expected in ["on", "off", "forget"] {
        let cmd = next_command(&mut commands, &client.shutdown).await;
        assert_eq!(
            match cmd {
                Some(Command::SetShareEnabled(true)) => "on",
                Some(Command::SetShareEnabled(false)) => "off",
                Some(Command::Forget(_)) => "forget",
                _ => "lost",
            },
            expected
        );
    }
    client.clone().send(Command::Shutdown);
    assert!(
        next_command(&mut commands, &client.shutdown)
            .await
            .is_none()
    );
    assert!(matches!(commands.normal.try_recv(), Ok(Command::Scan)));
}

#[cfg(test)]
fn interrupted_client() -> Result<(Client, std::fs::File)> {
    let file = tempfile::tempfile()?;
    file.set_len(1)?;
    let guard = file.try_clone()?;
    let c = Client::launch(
        |_, _, _| false,
        false,
        String::new(),
        None,
        move || Ok((guard, Vault::new()?)),
        |_| Ok(()),
    );
    Ok((c, file))
}

#[cfg(test)]
#[test]
fn reboot_marker_skips_recovery_while_same_boot_triggers_it() -> Result<()> {
    let mut file = tempfile::tempfile()?;
    write_marker(&mut file, Some("boot:1000"))?;
    assert!(was_interrupted(&mut file, Some("boot:1000"))?);
    assert!(!was_interrupted(&mut file, Some("boot:2000"))?);
    file.set_len(0)?;
    assert!(!was_interrupted(&mut file, Some("boot:2000"))?);
    Ok(())
}

#[cfg(test)]
#[test]
fn session_lock_file_supports_nonempty_read_and_recovery_check() -> Result<()> {
    let dir = tempfile::tempdir()?;
    // Simulate a non-empty lock file left behind by an interrupted update or crash.
    std::fs::write(dir.path().join("session.lock"), [0u8])?;

    let mut guard = store::open_lock(dir.path())?;
    // A second instance must see the lock as busy.
    assert!(store::open_lock(dir.path()).is_err());

    let mut vault = Vault::new()?;
    let protection = safety::Protection::startup(&mut guard, &mut vault)?;
    assert!(!protection.review);
    assert!(was_interrupted(&mut guard, Some("boot:1000"))?);

    // Writing a new boot marker and clearing it must succeed on the same handle.
    write_marker(&mut guard, Some("boot:1000"))?;
    assert!(was_interrupted(&mut guard, Some("boot:1000"))?);
    assert!(!was_interrupted(&mut guard, Some("boot:2000"))?);
    guard.set_len(0)?;
    assert!(!was_interrupted(&mut guard, Some("boot:1000"))?);
    Ok(())
}

#[cfg(all(test, windows))]
#[test]
fn windows_boot_id_returns_stable_logon_session_marker() {
    let first = current_boot_id().expect("Windows logon session LUID should be available");
    let second = current_boot_id().expect("Windows logon session LUID should remain stable");
    assert!(first.starts_with("boot:"));
    assert_eq!(first, second);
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
