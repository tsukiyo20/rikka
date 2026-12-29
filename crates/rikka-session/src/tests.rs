//! Shared loopback peers. Each test module drives the same production Hub.
use super::*;

mod audio;
mod clipboard_sync;
mod displays;
mod input;
mod pairing;
mod resilience;
mod screen_lock;
mod switching;
mod transfers;
mod workspace;

fn mock_share(
    _conn: quinn::Connection,
    _initiator: bool,
    _config: ShareConfig,
    stop: StopHandle,
) -> ShareFuture {
    Box::pin(async move {
        stop.ready.store(true, std::sync::atomic::Ordering::Release);
        stop.cancelled().await;
        Ok(())
    })
}

fn failing_share(
    _conn: quinn::Connection,
    _initiator: bool,
    _config: ShareConfig,
    _stop: StopHandle,
) -> ShareFuture {
    Box::pin(async move { Err("missing accessibility permission".into()) })
}

struct Node {
    local: Arc<Local>,
    hub: Hub,
    tasks: JoinSet<Event>,
}
impl Node {
    fn new(name: &str, vault: Vault) -> Result<Self> {
        Self::with_runner(name, vault, mock_share)
    }
    fn with_runner(name: &str, vault: Vault, runner: ShareRunner) -> Result<Self> {
        let mut node = Self {
            local: Arc::new(Local::new(name.into(), vault.key()?)?),
            hub: Hub::with_runner(vault, |_| Ok(()), runner),
            tasks: JoinSet::new(),
        };
        node.command(Command::ReportLocalDisplays(vec![DisplayInfo {
            probe: Default::default(),
            id: name.into(),
            name: name.into(),
            x: 0,
            y: 0,
            width: 1920,
            height: 1080,
            scale: 1.,
            primary: true,
            hidden: false,
        }]));
        Ok(node)
    }
    fn peer(&self) -> Result<Peer> {
        Ok(Peer {
            id: self.local.id.clone(),
            name: self.local.name.clone(),
            os: std::env::consts::OS.to_owned(),
            protocol_version: wire::PROTOCOL_VERSION,
            app_version: (!self.local.app_version.is_empty())
                .then(|| self.local.app_version.clone()),
            service: String::new(),
            addrs: vec![([127, 0, 0, 1], self.local.ep.local_addr()?.port()).into()],
            cert: self.local.cert.clone(),
        })
    }
    fn command(&mut self, c: Command) {
        self.hub.command(c, &self.local, &mut self.tasks)
    }
    async fn until(&mut self, ready: impl Fn(&Hub) -> bool) -> Result<()> {
        timeout(Duration::from_secs(3), async {
            while !ready(&self.hub) {
                self.step().await?;
            }
            Ok::<_, Error>(())
        })
        .await?
    }
    async fn step(&mut self) -> Result<()> {
        let event = timeout(Duration::from_secs(3), self.tasks.join_next())
            .await?
            .ok_or("empty")??;
        self.hub.handle(event, &self.local, &mut self.tasks);
        Ok(())
    }
    fn state(&self) -> State {
        self.hub.snapshot(&self.local).devices[0].state.clone()
    }
    async fn open(&mut self, other: &mut Self, manual: bool) -> Result<()> {
        let peer = other.peer()?;
        self.hub.found.insert(peer.id.clone(), peer.clone());
        other.hub.found.insert(self.local.id.clone(), self.peer()?);
        self.hub.dial(&self.local, peer.id, manual, &mut self.tasks);
        let node = other.local.clone();
        other.tasks.spawn(async move {
            let incoming = node.ep.accept().await.unwrap().await.unwrap();
            Event::Inbound(Some(node.identify(incoming, None).await.unwrap()))
        });
        tokio::try_join!(self.step(), other.step())?;
        Ok(())
    }
    fn confirm(&self) -> (u64, String) {
        match self.state() {
            State::Confirm(n, code) => (n, code),
            other => panic!("expected code, got {other:?}"),
        }
    }
}

#[tokio::test]
async fn beta_is_opt_in_and_requires_a_successful_write() -> Result<()> {
    let mut node = Node::new("Desktop", Vault::new()?)?;
    assert!(!node.hub.vault.beta_updates);
    node.command(Command::SetBetaUpdates(true));
    assert!(node.hub.vault.beta_updates);
    node.hub.save = |_| Err("disk full".into());
    node.command(Command::SetBetaUpdates(false));
    assert!(node.hub.vault.beta_updates);
    Ok(())
}

#[tokio::test]
async fn preferences_require_confirmation_and_survive_a_failed_write() -> Result<()> {
    let mut node = Node::new("Desktop", Vault::new()?)?;
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("settings.json");
    node.command(Command::SetThemeMode(ThemeMode::Dark));
    node.command(Command::ExportSettings(path.clone()));
    node.until(|h| h.backup_status == BackupStatus::Saved)
        .await?;
    node.command(Command::SetThemeMode(ThemeMode::Light));
    for (apply, fail) in [(false, false), (true, true), (true, false)] {
        node.command(Command::ImportSettings(path.clone()));
        node.until(|h| h.backup_status == BackupStatus::Confirm)
            .await?;
        assert_eq!(node.hub.vault.theme_mode, ThemeMode::Light);
        node.hub.save = if fail {
            |_| Err("disk full".into())
        } else {
            |_| Ok(())
        };
        node.command(Command::ConfirmImport(apply));
        assert_eq!(
            node.hub.vault.theme_mode,
            if apply && !fail {
                ThemeMode::Dark
            } else {
                ThemeMode::Light
            }
        );
        assert_eq!(
            node.hub.backup_status,
            if fail {
                BackupStatus::Failed
            } else if apply {
                BackupStatus::Restored
            } else {
                BackupStatus::Idle
            }
        );
    }
    Ok(())
}
