use super::*;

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

    assert!(a.hub.shares.is_empty());
    tokio::try_join!(a.step(), b.step())?;
    tokio::task::yield_now().await;
    assert_eq!(a.hub.snapshot(&a.local).devices[0].displays[0].name, "PC");
    // Sharing starts only after trusted peers exchange display metadata.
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
    tokio::task::yield_now().await;
    assert_eq!(
        a.hub.snapshot(&a.local).share_state,
        ShareState::Active(b.local.id.clone())
    );

    // Updating the rate leaves the active session alive.
    let generation = a.hub.shares[&b.local.id].generation;
    let next_cfg = ShareConfig::new(Edge::Left, 1000)?;
    a.command(Command::SetShareConfig(next_cfg));
    let snap = a.hub.snapshot(&a.local);
    assert_eq!(snap.share_config, next_cfg);
    assert_eq!(generation, a.hub.shares[&b.local.id].generation);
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
        eprintln!("waiting for discovery");
        ay.wait_for(|s| state(s, &b.id) == Some(State::Nearby))
            .await
            .map_err(|_| "A stopped")?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Nearby))
            .await
            .map_err(|_| "B stopped")?;
        eprintln!("waiting for confirmation");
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
        eprintln!("waiting for trust");
        at.send(Command::Allow(b.id.clone(), n)).await?;
        bt.send(Command::Allow(a.id.clone(), m)).await?;
        ay.wait_for(|s| state(s, &b.id) == Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Connected))
            .await?;
        eprintln!("waiting for disconnect");
        at.send(Command::Disconnect).await?;
        ay.wait_for(|s| state(s, &b.id) != Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) != Some(State::Connected))
            .await?;
        ay.wait_for(|s| state(s, &b.id) == Some(State::Connected))
            .await?;
        by.wait_for(|s| state(s, &a.id) == Some(State::Connected))
            .await?;
        eprintln!("waiting for revocation");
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

#[tokio::test]
async fn two_peers_update_independent_routes_and_pause() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Left", Vault::new()?)?;
    let mut c = Node::new("Right", Vault::new()?)?;
    for peer in [&mut b, &mut c] {
        a.open(peer, true).await?;
        a.command(Command::Allow(peer.local.id.clone(), a.confirm().0));
        peer.command(Command::Allow(a.local.id.clone(), peer.confirm().0));
        tokio::try_join!(a.step(), peer.step())?;
        tokio::try_join!(a.step(), peer.step())?;
    }
    a.command(Command::SetPeerPosition(
        b.local.id.clone(),
        -1920,
        200,
        Edge::Left,
    ));
    a.command(Command::SetPeerPosition(
        c.local.id.clone(),
        1920,
        0,
        Edge::Right,
    ));
    assert_eq!(a.hub.shares.len(), 2);
    assert_eq!(
        a.hub.shares[&b.local.id]
            .stop
            .routes
            .read()
            .unwrap()
            .as_ref()
            .unwrap()
            .offset,
        (-1920, 200)
    );
    a.command(Command::SetPeerHidden(b.local.id.clone(), true));
    assert_eq!(a.hub.shares.len(), 1);
    assert!(a.hub.shares.contains_key(&c.local.id));
    b.step().await?;
    assert!(b.hub.shares.is_empty());
    Ok(())
}

#[test]
fn automatic_rate_backs_off_and_waits_before_recovery() {
    let mut q = Quality::default();
    q.sample(0, 0, 5);
    q.sample(200, 4, 5);
    assert_eq!(q.rate(0), 250);
    assert_eq!(q.rate(1000), 1000);
    q.sample(400, 4, 5);
    q.sample(600, 4, 5);
    assert_eq!(q.rate(0), 250);
    q.sample(800, 4, 5);
    assert_eq!(q.rate(0), 500);
}

#[test]
fn layout_rejects_invalid_coordinates_and_duplicate_ids() {
    let d = DisplayInfo {
        id: "main".into(),
        name: "Primary".into(),
        x: 0,
        y: 0,
        width: 1920,
        height: 1080,
        scale: 1.,
        primary: true,
        hidden: false,
    };
    let mut layout = Layout {
        enabled: true,
        displays: vec![d.clone()],
    };
    assert!(layout.valid());
    layout.displays.push(d);
    assert!(!layout.valid());
    layout.displays.pop();
    layout.displays[0].x = i32::MIN;
    assert!(!layout.valid());
    layout.displays[0].x = 0;
    layout.displays[0].scale = f32::NAN;
    assert!(!layout.valid());
}

#[tokio::test]
async fn hidden_monitors_preserve_virtual_desktop_origin() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("PC", Vault::new()?)?;
    let mut secondary = b.hub.local_displays[0].clone();
    secondary.id = "secondary".into();
    secondary.primary = false;
    secondary.x = -1920;
    b.hub.local_displays.push(secondary);
    b.command(Command::SetDisplayHidden {
        peer_id: None,
        display_id: "secondary".into(),
        hidden: true,
    });
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    a.command(Command::SetPeerEdge(b.local.id.clone(), Edge::Right));
    let route = a.hub.shares[&b.local.id]
        .stop
        .routes
        .read()
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(route.remote.len(), 1);
    assert_eq!(route.remote[0].x, 1920);
    assert_eq!(route.offset, (0, 0));
    let reverse = b.hub.shares[&a.local.id]
        .stop
        .routes
        .read()
        .unwrap()
        .clone()
        .unwrap();
    assert_eq!(reverse.origin, (-1920, 0));
    Ok(())
}
