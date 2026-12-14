use super::*;

fn mock_share(
    _conn: quinn::Connection,
    _initiator: bool,
    _config: ShareConfig,
    stop: StopHandle,
) -> ShareFuture {
    Box::pin(async move {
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
        Ok(Self {
            local: Arc::new(Local::new(name.into(), vault.key()?)?),
            hub: Hub::with_runner(vault, |_| Ok(()), runner),
            tasks: JoinSet::new(),
        })
    }
    fn peer(&self) -> Result<Peer> {
        Ok(Peer {
            id: self.local.id.clone(),
            name: self.local.name.clone(),
            os: std::env::consts::OS.to_owned(),
            service: String::new(),
            addrs: vec![([127, 0, 0, 1], self.local.ep.local_addr()?.port()).into()],
            cert: self.local.cert.clone(),
        })
    }
    fn command(&mut self, c: Command) {
        self.hub.command(c, &self.local, &mut self.tasks)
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
async fn dual_consent_relaunch_and_offline_revocation() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("PC", Vault::new()?)?;
    b.open(&mut a, true).await?;
    let (n, code) = a.confirm();
    let (m, other) = b.confirm();
    assert_eq!(code, other);
    assert_eq!(code.len(), 6);
    a.command(Command::Allow(b.local.id.clone(), n));
    assert!(a.hub.vault.trusted.is_empty());
    assert!(b.hub.vault.trusted.is_empty());
    b.command(Command::Allow(a.local.id.clone(), m));
    tokio::try_join!(a.step(), b.step())?;
    assert_eq!(a.state(), State::Connected);
    assert_eq!(b.state(), State::Connected);
    let backup = |node: &Node| -> Result<Vault> {
        Ok(serde_json::from_slice(&serde_json::to_vec(
            &node.hub.vault,
        )?)?)
    };
    let (av, bv) = (backup(&a)?, backup(&b)?);
    drop((a, b));
    let mut a = Node::new("Mac", av)?;
    let mut b = Node::new("Renamed PC", bv)?;
    a.open(&mut b, false).await?;
    tokio::try_join!(a.step(), b.step())?;
    assert_eq!(a.state(), State::Connected);
    assert_eq!(b.state(), State::Connected);
    let bv = backup(&b)?;
    let id = b.local.id.clone();
    drop(b);
    a.command(Command::Forget(id));
    assert!(a.hub.vault.trusted.is_empty());
    let av = backup(&a)?;
    drop(a);
    let mut a = Node::new("Mac", av)?;
    let mut b = Node::new("Renamed PC", bv)?;
    b.open(&mut a, false).await?;
    b.step().await?;
    assert!(a.hub.live.is_empty() && b.hub.live.is_empty());
    Ok(())
}
#[tokio::test]
async fn stale_click_and_cancel_cannot_grant_trust() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Windows", Vault::new()?)?;
    a.open(&mut b, true).await?;
    let (n, _) = a.confirm();
    a.command(Command::Allow(b.local.id.clone(), n + 1));
    assert_eq!(a.confirm().0, n);
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    a.command(Command::Cancel(b.local.id.clone(), n));
    tokio::try_join!(a.step(), b.step())?;
    assert!(a.hub.live.is_empty() && b.hub.live.is_empty());
    assert!(a.hub.vault.trusted.is_empty() && b.hub.vault.trusted.is_empty());
    Ok(())
}
#[tokio::test]
async fn advertised_identity_must_match_signed_proof() -> Result<()> {
    let a = Node::new("A", Vault::new()?)?;
    let b = Node::new("B", Vault::new()?)?;
    let mut forged = b.peer()?;
    forged.id = "00".repeat(32);
    let accept = async {
        b.local
            .identify(b.local.ep.accept().await.unwrap().await.unwrap(), None)
            .await
    };
    let (result, _) = tokio::join!(a.local.dial(&forged, true), accept);
    assert!(result.is_err());
    Ok(())
}
#[tokio::test]
async fn auto_start_pause_reconfigure_and_failure_keep_connection() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("PC", Vault::new()?)?;
    a.open(&mut b, true).await?;
    let (n, _) = a.confirm();
    let (m, _) = b.confirm();
    a.command(Command::Allow(b.local.id.clone(), n));
    b.command(Command::Allow(a.local.id.clone(), m));
    tokio::try_join!(a.step(), b.step())?;

    // Auto-started sharing immediately on Connected.
    assert_eq!(
        a.hub.snapshot(&a.local).share_state,
        ShareState::Active(b.local.id.clone())
    );
    assert_eq!(
        b.hub.snapshot(&b.local).share_state,
        ShareState::Active(a.local.id.clone())
    );

    // Pausing stops sharing while preserving the trusted QUIC connection.
    a.command(Command::SetShareEnabled(false));
    assert_eq!(a.hub.snapshot(&a.local).share_state, ShareState::Paused);
    assert_eq!(a.state(), State::Connected);

    // Resuming restarts sharing automatically.
    a.command(Command::SetShareEnabled(true));
    assert_eq!(
        a.hub.snapshot(&a.local).share_state,
        ShareState::Active(b.local.id.clone())
    );

    // Updating share config restarts the share session with the new config.
    let next_cfg = ShareConfig::new(Edge::Left, 1000)?;
    a.command(Command::SetShareConfig(next_cfg));
    let snap = a.hub.snapshot(&a.local);
    assert_eq!(snap.share_config, next_cfg);
    assert_eq!(snap.share_state, ShareState::Active(b.local.id.clone()));

    // Permission failure surfaces Unavailable without dropping the device link.
    let mut c = Node::with_runner("MacNoPerm", Vault::new()?, failing_share)?;
    let mut d = Node::new("PC2", Vault::new()?)?;
    c.open(&mut d, true).await?;
    let (cn, _) = c.confirm();
    let (dm, _) = d.confirm();
    c.command(Command::Allow(d.local.id.clone(), cn));
    d.command(Command::Allow(c.local.id.clone(), dm));
    tokio::try_join!(c.step(), d.step())?;
    c.step().await?;
    assert_eq!(c.state(), State::Connected);
    assert!(matches!(
        c.hub.snapshot(&c.local).share_state,
        ShareState::Unavailable(_)
    ));
    Ok(())
}
#[tokio::test]
#[ignore = "multicast on a private LAN"]
async fn mdns_pair_and_reconnect() -> Result<()> {
    let av = Vault::new()?;
    let bv = Vault::new()?;
    let a = Arc::new(Local::new("OrvynTestA".into(), av.key()?)?);
    let b = Arc::new(Local::new("OrvynTestB".into(), bv.key()?)?);
    let (at, ar) = mpsc::channel(8);
    let (bt, br) = mpsc::channel(8);
    let (ax, mut ay) = watch::channel(Snapshot::default());
    let (bx, mut by) = watch::channel(Snapshot::default());
    let drive = async {
        let state = |s: &Snapshot, id: &Id| {
            s.devices
                .iter()
                .find(|d| d.id == *id)
                .map(|d| d.state.clone())
        };
        ay.wait_for(|s| state(s, &b.id) == Some(State::Nearby))
            .await
            .map_err(|_| "A stopped")?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Nearby))
            .await
            .map_err(|_| "B stopped")?;
        at.send(Command::Pair(b.id.clone())).await?;
        let code = |s: &Snapshot, id: &Id| {
            if let Some(State::Confirm(n, c)) = state(s, id) {
                Some((n, c))
            } else {
                None
            }
        };
        let (n, c) = code(&*ay.wait_for(|s| code(s, &b.id).is_some()).await?, &b.id).unwrap();
        let (m, d) = code(&*by.wait_for(|s| code(s, &a.id).is_some()).await?, &a.id).unwrap();
        assert_eq!(c, d);
        at.send(Command::Allow(b.id.clone(), n)).await?;
        bt.send(Command::Allow(a.id.clone(), m)).await?;
        ay.wait_for(|s| state(s, &b.id) == Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Connected))
            .await?;
        at.send(Command::Disconnect).await?;
        ay.wait_for(|s| state(s, &b.id) != Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) != Some(State::Connected))
            .await?;
        ay.wait_for(|s| state(s, &b.id) == Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Connected))
            .await?;
        at.send(Command::Forget(b.id.clone())).await?;
        by.wait_for(|s| state(s, &a.id) != Some(State::Connected))
            .await?;
        drop((at, bt));
        Ok::<_, Error>(())
    };
    timeout(Duration::from_secs(25), async {
        tokio::try_join!(
            run_actor(a.clone(), av, ar, &ax, |_| Ok(())),
            run_actor(b.clone(), bv, br, &bx, |_| Ok(())),
            drive
        )
    })
    .await??;
    Ok(())
}
