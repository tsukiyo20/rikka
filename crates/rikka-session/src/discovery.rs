//! Replace only multicast discovery. The QUIC endpoint, identity, approvals and
//! active streams belong to the session and survive a rescan.
use super::{Duration, Hub, Instant, Local, Result, paths, wire::SERVICE};
use mdns_sd::{IfKind, Receiver, ServiceDaemon, ServiceEvent};
use tokio::time::timeout;

struct Active {
    daemon: ServiceDaemon,
    events: Receiver<ServiceEvent>,
    name: String,
}

impl Active {
    fn start(local: &Local) -> Result<Self> {
        let ad = local.advertisement()?;
        let name = ad.get_fullname().to_owned();
        let daemon = ServiceDaemon::new()?;
        let setup = || -> Result<_> {
            if option_env!("RIKKA_P0").is_some() {
                daemon.disable_interface(IfKind::All)?;
                daemon.enable_interface(IfKind::LoopbackV4)?;
            } else {
                daemon.disable_interface(vec![IfKind::IPv6, IfKind::LoopbackV4])?;
            }
            daemon.register(ad)?;
            Ok(daemon.browse(SERVICE)?)
        };
        match setup() {
            Ok(events) => Ok(Self {
                daemon,
                events,
                name,
            }),
            Err(e) => {
                let _ = daemon.shutdown();
                Err(e)
            }
        }
    }
}

impl Drop for Active {
    fn drop(&mut self) {
        // No goodbye on refresh. The new daemon advertises the same service.
        let _ = self.daemon.shutdown();
    }
}

#[derive(Default)]
pub(super) struct Discovery {
    active: Option<Active>,
    retry: Option<Instant>,
    // An empty LAN alone never proves denial. Limit speculative retries.
    warmup: usize,
    probe: Option<tokio::task::JoinHandle<Option<bool>>>,
    check_again: Option<Instant>,
}

const WARMUP: [u64; 3] = [4, 8, 16];

impl Discovery {
    pub fn start(local: &Local, hub: &mut Hub, updated: bool) -> Self {
        let mut d = Self {
            warmup: if updated { 0 } else { WARMUP.len() },
            ..Default::default()
        };
        if updated {
            hub.lan_available = paths::lan_available();
            // Give the OS a chance to refresh its network policy after replacement.
            d.retry = Some(Instant::now() + Duration::from_secs(1));
        } else {
            d.refresh(local, hub);
        }
        d
    }

    pub fn on_wake(&mut self, local: &Local, hub: &mut Hub) {
        self.warmup = 0;
        self.refresh(local, hub);
    }

    pub fn refresh(&mut self, local: &Local, hub: &mut Hub) {
        hub.lan_available = paths::lan_available();
        // Keep a functioning browser if the replacement fails to bind.
        match Active::start(local) {
            Ok(next) => {
                self.active = Some(next);
                hub.found.clear();
                hub.retry.clear();
                self.retry = self.next_warmup(Instant::now());
            }
            Err(e) => {
                tracing::warn!(error = %e, "LAN discovery could not start");
                self.retry = Some(Instant::now() + Duration::from_secs(15));
            }
        }
        hub.discovery_running = self.active.is_some();
        self.check_policy();
    }

    fn next_warmup(&mut self, now: Instant) -> Option<Instant> {
        let delay = WARMUP.get(self.warmup)?;
        self.warmup += 1;
        Some(now + Duration::from_secs(*delay))
    }

    fn check_policy(&mut self) {
        #[cfg(target_os = "macos")]
        if self.probe.is_none() {
            self.probe = Some(tokio::task::spawn_blocking(super::network_policy::allowed));
        }
    }

    pub async fn event(&self) -> Option<ServiceEvent> {
        match &self.active {
            Some(a) => a.events.recv_async().await.ok(),
            None => std::future::pending().await,
        }
    }

    pub fn disconnected(&mut self, hub: &mut Hub) {
        self.active = None;
        hub.discovery_running = false;
        self.retry = Some(Instant::now() + Duration::from_secs(2));
    }

    pub fn verify(&self, name: &str) {
        if let Some(a) = &self.active {
            let _ = a.daemon.verify(name.to_owned(), Duration::from_secs(4));
        }
    }

    pub async fn tick(&mut self, local: &Local, hub: &mut Hub) {
        let now = Instant::now();
        if self.probe.as_ref().is_some_and(|task| task.is_finished())
            && let Some(task) = self.probe.take()
        {
            let previous = hub.network_denied;
            // A timeout after a grant may mean there are no peers to answer.
            // Rebuild once on that transition instead of retaining stale denial.
            let verdict = task.await.ok().flatten();
            hub.network_denied = verdict == Some(false);
            if previous && !hub.network_denied {
                self.warmup = 0;
                self.refresh(local, hub);
            }
            self.check_again = hub.network_denied.then(|| now + Duration::from_secs(15));
        }
        if self.check_again.is_some_and(|at| now >= at) {
            self.check_again = None;
            self.check_policy();
        }
        if self.retry.is_some_and(|at| now >= at) {
            let all_trusted_live = !hub.vault.trusted.is_empty()
                && hub.vault.trusted.keys().all(|id| {
                    hub.live
                        .get(id)
                        .is_some_and(|a| a.state == crate::State::Connected)
                });
            if self.active.is_some()
                && (all_trusted_live
                    || (hub.vault.trusted.is_empty() && !hub.found.is_empty())
                    || hub.network_denied)
            {
                self.retry = None;
                self.warmup = WARMUP.len();
                return;
            }
            if paths::lan_available() == Some(false) {
                hub.lan_available = Some(false);
                self.retry = Some(now + Duration::from_secs(6));
                return;
            }
            self.refresh(local, hub);
        }
    }

    pub async fn stop(self) {
        if let Some(a) = self.active
            && let Ok(done) = a.daemon.unregister(&a.name)
        {
            let _ = timeout(Duration::from_millis(350), done.recv_async()).await;
        }
    }
}

#[test]
fn empty_lan_retries_are_bounded() {
    let mut d = Discovery::default();
    let now = Instant::now();
    for delay in [4, 8, 16] {
        assert_eq!(d.next_warmup(now), Some(now + Duration::from_secs(delay)));
    }
    assert_eq!(d.next_warmup(now), None);
    assert_eq!(d.next_warmup(now), None);
    // Waking from sleep restarts the bounded warmup sequence.
    d.warmup = 0;
    assert_eq!(d.next_warmup(now), Some(now + Duration::from_secs(4)));
}

#[tokio::test]
async fn policy_denial_schedules_a_recheck_without_touching_pairings() -> Result<()> {
    let vault = crate::Vault::new()?;
    let local = Local::new("PolicyTest".into(), vault.key()?)?;
    let mut hub = Hub::new(vault, |_| Ok(()));
    let mut d = Discovery::start(&local, &mut hub, true);
    assert!(d.active.is_none());
    d.probe = Some(tokio::spawn(async { Some(false) }));
    while !d.probe.as_ref().unwrap().is_finished() {
        tokio::task::yield_now().await;
    }
    d.tick(&local, &mut hub).await;
    assert!(hub.network_denied);
    assert!(d.check_again.is_some());
    assert!(hub.live.is_empty());
    Ok(())
}

#[tokio::test]
#[ignore = "real multicast sockets with simulated macOS policy transitions"]
async fn mdns_policy_recovery_renews_advertising_without_replacing_quic() -> Result<()> {
    let vault = crate::Vault::new()?;
    let local = Local::new("RikkaTestRecovery".into(), vault.key()?)?;
    let addr = local.ep.local_addr()?;
    let mut hub = Hub::new(vault, |_| Ok(()));
    let mut d = Discovery::start(&local, &mut hub, true);
    hub.network_denied = true;
    d.probe = Some(tokio::spawn(async { Some(true) }));
    while !d.probe.as_ref().unwrap().is_finished() {
        tokio::task::yield_now().await;
    }
    d.tick(&local, &mut hub).await;
    assert!(!hub.network_denied);
    assert!(hub.discovery_running);
    assert!(d.check_again.is_none());
    assert_eq!(local.ep.local_addr()?, addr);
    d.disconnected(&mut hub);
    assert!(!hub.discovery_running);
    assert!(d.retry.is_some());
    d.retry = Some(Instant::now());
    d.tick(&local, &mut hub).await;
    assert!(hub.discovery_running);
    assert_eq!(local.ep.local_addr()?, addr);
    d.stop().await;
    Ok(())
}
