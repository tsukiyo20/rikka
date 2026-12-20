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
    assert!(!b.hub.retry.contains_key(&a.local.id));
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

    let allowed = |node: &Node, peer: &Node| {
        node.hub.shares[&peer.local.id]
            .stop
            .keyboard
            .load(std::sync::atomic::Ordering::Acquire)
    };
    a.command(Command::SetKeyboard(true));
    b.step().await?;
    assert!(!allowed(&a, &b) && !allowed(&b, &a));
    b.command(Command::SetKeyboard(true));
    a.step().await?;
    assert!(allowed(&a, &b) && allowed(&b, &a));
    b.command(Command::SetKeyboard(false));
    a.step().await?;
    assert!(!allowed(&a, &b) && !allowed(&b, &a));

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
        let (n, c) = {
            let update = ay
                .wait_for(|s| code(s, &b.id).is_some() || !s.notice.is_empty())
                .await?;
            code(&update, &b.id)
                .ok_or_else(|| format!("pairing failed before confirmation: {}", update.notice))?
        };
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
        eprintln!("waiting for authenticated reconnect");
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
            actor::run_actor(
                a.clone(),
                av,
                ar,
                Default::default(),
                &ax,
                |_| Ok(()),
                |_, _, _| false
            ),
            actor::run_actor(
                b.clone(),
                bv,
                br,
                Default::default(),
                &bx,
                |_| Ok(()),
                |_, _, _| false
            ),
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
    let generation = a.hub.shares[&b.local.id].generation;
    a.command(Command::SetSendInput(b.local.id.clone(), false));
    assert!(!a.hub.shares[&b.local.id].stop.can_send());
    assert!(a.hub.shares[&c.local.id].stop.can_send());
    a.command(Command::SetReceiveInput(b.local.id.clone(), false));
    b.until(|h| !h.shares[&a.local.id].stop.can_send()).await?;
    a.command(Command::SetReceiveInput(b.local.id.clone(), true));
    b.until(|h| h.shares[&a.local.id].stop.can_send()).await?;
    assert!(!a.hub.shares[&b.local.id].stop.can_send());
    a.command(Command::SetSendInput(b.local.id.clone(), true));
    assert!(a.hub.shares[&b.local.id].stop.can_send());
    assert_eq!(generation, a.hub.shares[&b.local.id].generation);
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
        probe: Default::default(),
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

#[tokio::test]
async fn physical_pair_converges_persists_and_unlinks() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let peer = b.local.id.clone();
    let owner = a.local.id.clone();
    for node in [&mut a, &mut b] {
        let mut monitor = node.hub.local_displays[0].clone();
        monitor.id.push_str("-TCL");
        monitor.x = 1920;
        monitor.primary = false;
        monitor.probe.fingerprint = Some("a".repeat(64));
        node.hub.local_displays.push(monitor);
    }
    a.open(&mut b, true).await?;
    a.command(Command::Allow(peer.clone(), a.confirm().0));
    b.command(Command::Allow(owner.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    let mut s = a.hub.snapshot(&a.local);
    let m = &s.local_displays[1];
    assert_eq!(s.matching_display(m, &s.devices[0]).unwrap().id, "Win-TCL");
    s.devices[0].displays[0].probe.fingerprint = m.probe.fingerprint.clone();
    assert!(s.matching_display(m, &s.devices[0]).is_none());
    let link = |local: &str, remote: &str, on_peer| Command::ConfigurePanel {
        screen: local.into(),
        peer: peer.clone(),
        target: Some((remote.into(), on_peer)),
    };
    a.command(link("Mac", "Win", false));
    a.command(link("Mac-TCL", "Win-TCL", true));
    a.command(Command::SetPeerPosition(
        peer.clone(),
        1920,
        100,
        Edge::Right,
    ));
    for _ in 0..3 {
        b.step().await?;
        a.step().await?;
    }
    let sa = a.hub.snapshot(&a.local);
    let sb = b.hub.snapshot(&b.local);
    assert_eq!(sa.panels[&peer].clone().reverse(), sb.panels[&owner]);
    assert_eq!(sb.devices[0].pos, Some((-1920, -100)));
    assert_eq!(sb.devices[0].edge, Edge::Left);
    assert_eq!(sa.local_displays, sb.devices[0].displays);
    assert_eq!(sb.local_displays, sa.devices[0].displays);
    assert!(sa.local_displays[1].hidden && sb.local_displays[0].hidden);
    assert!(!sa.local_displays[0].hidden && !sb.local_displays[1].hidden);
    let routes = sa.routes(&sa.devices[0], sa.positions()[&peer]).unwrap();
    assert_eq!(routes.local.len(), 1);
    assert_eq!(routes.remote.len(), 1);
    assert_eq!(routes.remote[0].x, 1920);
    assert_eq!(routes.offset, (0, 100));
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("panels.db");
    store::save_to_path(&db, &a.hub.vault)?;
    let saved = store::load_from_path(&db)?;
    assert_eq!(saved.panels, sa.panels);
    let other = b.hub.vault.clone();
    drop((a, b));
    let mut a = Node::new("Mac", saved)?;
    let mut b = Node::new("Win", other)?;
    a.command(Command::ConfigurePanel {
        screen: "Mac-TCL".into(),
        peer: peer.clone(),
        target: None,
    });
    a.open(&mut b, false).await?;
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    assert_eq!(b.hub.vault.panels[&owner].links.len(), 1);
    a.command(Command::Forget(peer));
    assert!(a.hub.vault.panels.is_empty());
    Ok(())
}

#[tokio::test]
async fn probe_failure_and_hotplug_do_not_reassign_an_invisible_desktop() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let mut tcl = a.hub.local_displays[0].clone();
    tcl.id = "TCL".into();
    tcl.x = 1920;
    a.hub.local_displays.push(tcl.clone());
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    a.command(Command::ConfigurePanel {
        peer: b.local.id.clone(),
        screen: tcl.id.clone(),
        target: Some(("Win".into(), true)),
    });
    let generation = a.hub.live[&b.local.id].generation;
    a.command(Command::ProbeResults(vec![(
        tcl.id.clone(),
        Probe {
            model: Some("R32U81".into()),
            input: InputStatus::Source(17),
            fingerprint: None,
        },
    )]));
    assert_eq!(a.hub.local_displays[1].name, "R32U81");
    a.command(Command::ProbeResults(vec![]));
    assert_eq!(a.hub.live[&b.local.id].generation, generation);
    assert_eq!(a.hub.local_displays[1].probe.input, InputStatus::Unknown);
    assert!(a.hub.snapshot(&a.local).local_displays[1].hidden);
    a.command(Command::ReportLocalDisplays(vec![tcl]));
    assert!(a.hub.shares.is_empty());
    assert!(layout::bounds(&a.hub.snapshot(&a.local).local_displays).is_none());
    Ok(())
}

#[test]
fn panel_updates_are_bounded_and_reversible() {
    let link = PanelLink {
        wiring: Default::default(),
        elsewhere: false,
        local: "A".into(),
        remote: "B".into(),
        on_peer: true,
    };
    let mut plan = PanelPlan {
        version: (1, true),
        links: vec![link.clone()],
        placement: Some((Edge::Left, Some((-200, 400)))),
    };
    assert!(plan.valid());
    assert_eq!(plan.clone().reverse().reverse(), plan);
    plan.links.push(link);
    assert!(!plan.valid());
    plan.links.pop();
    plan.placement = Some((Edge::Top, Some((0, i32::MIN))));
    assert!(!plan.valid());
}

#[test]
fn legacy_links_have_no_assumed_ports_and_mismatches_require_a_reading() -> Result<()> {
    let mut link: PanelLink =
        serde_json::from_str(r#"{"local":"A","remote":"B","on_peer":false}"#)?;
    assert_eq!(link.wiring, Wiring::default());
    let old: PanelLink = serde_json::from_str(
        r#"{"local":"Desk","remote":"PC","on_peer":true,"wiring":{"here":15,"there":18,"kvm":true}}"#,
    )?;
    assert_eq!(
        old.wiring,
        Wiring {
            here: Some(15),
            there: Some(18)
        }
    );
    assert!(!serde_json::to_string(&old)?.contains("kvm"));
    link.wiring.here = Some(18);
    assert!(!link.wiring.conflicts(InputStatus::NoReply, false));
    assert!(!link.wiring.conflicts(InputStatus::Source(15), true));
    assert!(link.wiring.conflicts(InputStatus::Source(15), false));
    link.wiring.there = Some(18);
    assert!(!link.wiring.valid());
    link.wiring.there = Some(0);
    assert!(!link.wiring.valid());
    Ok(())
}

#[tokio::test]
async fn port_calibration_and_manual_swap_converge_without_relinking() -> Result<()> {
    let mut a = Node::new("M", Vault::new()?)?;
    let mut b = Node::new("W", Vault::new()?)?;
    let peer = b.local.id.clone();
    let owner = a.local.id.clone();
    for node in [&mut a, &mut b] {
        let mut d = node.hub.local_displays[0].clone();
        d.id.push('2');
        d.x = 1920;
        d.primary = false;
        node.hub.local_displays.push(d);
    }
    a.open(&mut b, true).await?;
    a.command(Command::Allow(peer.clone(), a.confirm().0));
    b.command(Command::Allow(owner.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    for (here, there, on_peer) in [("M", "W", false), ("M2", "W2", true)] {
        a.command(Command::ConfigurePanel {
            peer: peer.clone(),
            screen: here.into(),
            target: Some((there.into(), on_peer)),
        });
        b.step().await?;
        a.step().await?;
    }
    let before = a.hub.vault.panels[&peer].clone();
    let edit = |expected: &PanelPlan, edit| Command::EditPanel {
        peer: peer.clone(),
        expected: expected.clone(),
        edit,
    };
    let wiring = Wiring {
        here: Some(15),
        there: Some(17),
    };
    a.command(edit(&before, PanelEdit::Wiring("M2".into(), wiring)));
    b.step().await?;
    let after = a.hub.vault.panels[&peer].clone();
    let mirror = &b.hub.vault.panels[&owner];
    assert_eq!(after.clone().reverse(), *mirror);
    assert_eq!(
        mirror.links[1].wiring,
        Wiring {
            here: Some(17),
            there: Some(15),
        }
    );
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("wiring.db");
    store::save_to_path(&db, &a.hub.vault)?;
    assert_eq!(store::load_from_path(&db)?.panels[&peer], after);
    a.command(edit(&before, PanelEdit::Swap));
    assert_eq!(a.hub.vault.panels[&peer], after);
    let held = a.hub.shares[&peer].stop.engaged.clone();
    held.store(true, std::sync::atomic::Ordering::Release);
    a.command(edit(&after, PanelEdit::Swap));
    assert_eq!(a.hub.vault.panels[&peer], after);
    held.store(false, std::sync::atomic::Ordering::Release);
    let old_edge = a.hub.vault.trusted[&peer].edge;
    a.command(edit(&after, PanelEdit::Swap));
    let pending = a.hub.snapshot(&a.local);
    assert!(pending.local_displays[0].hidden && pending.devices[0].displays[1].hidden);
    b.step().await?;
    a.step().await?;
    let sa = a.hub.snapshot(&a.local);
    let sb = b.hub.snapshot(&b.local);
    assert_eq!(sa.panels[&peer].clone().reverse(), sb.panels[&owner]);
    assert_ne!(sa.devices[0].edge, old_edge);
    assert_eq!(sa.panels[&peer].links[1].wiring, wiring);
    assert_eq!(sa.local_displays, sb.devices[0].displays);
    assert_eq!(sb.local_displays, sa.devices[0].displays);
    Ok(())
}

#[tokio::test]
async fn named_layout_restores_owners_and_relay_needs_local_opt_in() -> Result<()> {
    let mut a = Node::new("Desk", Vault::new()?)?;
    let mut b = Node::new("Laptop", Vault::new()?)?;
    let peer = b.local.id.clone();
    let owner = a.local.id.clone();
    a.open(&mut b, true).await?;
    a.command(Command::Allow(peer.clone(), a.confirm().0));
    b.command(Command::Allow(owner.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    assert_eq!(a.hub.vault.trusted[&peer].edge, Edge::Right);
    assert_eq!(b.hub.vault.trusted[&owner].edge, Edge::Left);
    let assign = |on_peer| Command::ConfigurePanel {
        peer: peer.clone(),
        screen: "Desk".into(),
        target: Some(("Laptop".into(), on_peer)),
    };
    a.command(assign(true));
    assert!(a.hub.shares.is_empty());
    b.step().await?;
    a.step().await?;
    assert!(b.hub.shares.is_empty());
    a.command(Command::SavePreset("Studio".into()));
    a.command(Command::SetRelay(Some(peer.clone())));
    b.until(|h| h.shares.contains_key(&owner)).await?;
    assert!(a.hub.shares[&peer].stop.handoff);
    assert!(a.hub.shares[&peer].stop.extended_keys);
    let routes = a.hub.shares[&peer]
        .stop
        .routes
        .read()
        .unwrap()
        .clone()
        .unwrap();
    assert!(routes.local.is_empty() && !routes.guard && routes.remote.len() == 1);
    let incoming = b.hub.shares[&owner]
        .stop
        .routes
        .read()
        .unwrap()
        .clone()
        .unwrap();
    assert!(incoming.remote.is_empty() && incoming.local.len() == 1);
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("desk.db");
    store::save_to_path(&path, &a.hub.vault)?;
    let loaded = store::load_from_path(&path)?;
    assert!(loaded.presets.contains_key("Studio"));
    assert_eq!(loaded.relay, Some(peer.clone()));
    assert!(loaded.relay_outputs.contains("Desk"));
    let mut other = a.hub.local_displays[0].clone();
    other.id = "detached".into();
    a.hub.local_displays.push(other);
    assert!(a.hub.snapshot(&a.local).relay.is_none());
    a.hub.local_displays.pop();
    let stop = a.hub.shares[&peer].stop.clone();
    a.command(Command::SetRelay(None));
    assert!(stop.is_stopped());
    a.command(assign(false));
    a.command(Command::SavePreset("Solo".into()));
    a.command(Command::ApplyPreset("Studio".into()));
    assert!(a.hub.snapshot(&a.local).local_displays[0].hidden);
    assert!(a.hub.shares.is_empty() && a.hub.vault.relay.is_none());
    a.command(Command::ApplyPreset("Solo".into()));
    assert!(!a.hub.snapshot(&a.local).local_displays[0].hidden);
    a.command(Command::ConfigurePanel {
        peer: peer.clone(),
        screen: "Desk".into(),
        target: None,
    });
    a.command(Command::ApplyPreset("Studio".into()));
    assert!(!a.hub.notice.is_empty());
    assert!(a.hub.vault.panels[&peer].links.is_empty());
    a.command(Command::Forget(peer));
    assert!(a.hub.vault.presets.is_empty());
    Ok(())
}

#[tokio::test]
async fn three_devices_share_one_panel_and_forgetting_owner_recovers_local_output() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let mut c = Node::new("C", Vault::new()?)?;
    for d in [&mut b, &mut c] {
        a.open(d, true).await?;
        a.command(Command::Allow(d.local.id.clone(), a.confirm().0));
        d.command(Command::Allow(a.local.id.clone(), d.confirm().0));
        tokio::try_join!(a.step(), d.step())?;
        tokio::try_join!(a.step(), d.step())?;
    }
    let link = |d: &Node, name: &str| Command::ConfigurePanel {
        peer: d.local.id.clone(),
        screen: "A".into(),
        target: Some((name.into(), true)),
    };
    a.command(link(&b, "B"));
    tokio::try_join!(b.step(), c.step())?;
    a.command(link(&c, "C"));
    let b_id = b.local.id.clone();
    let c_id = c.local.id.clone();
    tokio::try_join!(
        b.until(|h| h.vault.panels.get(&a.local.id)
            == Some(&a.hub.vault.panels[&b_id].clone().reverse())),
        c.until(|h| h.vault.panels.get(&a.local.id)
            == Some(&a.hub.vault.panels[&c_id].clone().reverse()))
    )?;
    let sa = a.hub.snapshot(&a.local);
    assert_eq!(sa.panel("A").unwrap().0.id, c.local.id);
    assert!(sa.local_displays[0].hidden);
    assert!(b.hub.snapshot(&b.local).local_displays[0].hidden);
    assert!(!c.hub.snapshot(&c.local).local_displays[0].hidden);
    assert!(b.hub.vault.panels[&a.local.id].links[0].elsewhere);
    a.command(Command::Forget(c.local.id.clone()));
    assert!(!a.hub.snapshot(&a.local).local_displays[0].hidden);
    Ok(())
}

#[test]
fn auto_needs_sustained_clean_active_link_and_backs_off_immediately() {
    let mut q = Quality::default();
    for i in 0..=5 {
        q.sample(i * 1000, 0, 3);
    }
    assert_eq!(q.rate(0), 1000);
    q.sample(6000, 70, 4);
    assert_eq!(q.rate(0), 125);
    assert_eq!(q.rate(8000), 8000);
    for _ in 0..9 {
        q.sample(6000, 70, 4);
    }
    assert_eq!(q.rate(0), 125);
}

#[tokio::test]
async fn paired_clipboards_skip_existing_data_sync_once_and_revoke() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    a.open(&mut b, true).await?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    let left = Arc::new(std::sync::Mutex::new(clipboard::Simulated::default()));
    let right = Arc::new(std::sync::Mutex::new(clipboard::Simulated::default()));
    a.hub.live.get_mut(&bid).unwrap().clip.board.simulated = Some(left.clone());
    b.hub.live.get_mut(&aid).unwrap().clip.board.simulated = Some(right.clone());
    let copy = |board: &std::sync::Mutex<clipboard::Simulated>, text: &str| {
        let mut state = board.lock().unwrap();
        state.rev += 1;
        state.imported = false;
        state.bytes = vec![0];
        serde_json::to_writer(&mut state.bytes, &serde_json::json!({"text":text})).unwrap();
    };
    copy(&left, "old");
    a.command(Command::SetClipboard(bid.clone(), true));
    b.step().await?;
    assert!(!b.hub.live[&aid].clip.ready());
    b.command(Command::SetClipboard(aid.clone(), true));
    a.step().await?;
    timeout(Duration::from_secs(3), async {
        while !a.hub.live[&bid].clip.ready() || !b.hub.live[&aid].clip.ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;
    tokio::time::sleep(Duration::from_millis(260)).await;
    assert_eq!(right.lock().unwrap().rev, 0);
    for (src, dst, msg) in [(&left, &right, "你好 👋"), (&right, &left, "second")] {
        copy(src, msg);
        let expected = src.lock().unwrap().bytes.clone();
        timeout(Duration::from_secs(3), async {
            while dst.lock().unwrap().bytes != expected {
                tokio::time::sleep(Duration::from_millis(15)).await;
            }
        })
        .await?;
    }
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert_eq!(left.lock().unwrap().rev, 3);
    assert_eq!(right.lock().unwrap().rev, 2);
    copy(&left, "first");
    copy(&left, "latest");
    let expected = left.lock().unwrap().bytes.clone();
    timeout(Duration::from_secs(3), async {
        while right.lock().unwrap().bytes != expected {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await?;
    let exports = left.lock().unwrap().exports;
    copy(&left, &"a".repeat(1_500_000));
    timeout(Duration::from_secs(3), async {
        while left.lock().unwrap().exports == exports {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await?;
    a.command(Command::SetClipboard(bid.clone(), false));
    b.step().await?;
    assert!(!a.hub.live[&bid].clip.ready() && !b.hub.live[&aid].clip.ready());
    tokio::time::sleep(Duration::from_millis(600)).await;
    assert_eq!(right.lock().unwrap().bytes, expected);
    assert_eq!(b.state(), State::Connected);
    b.command(Command::Forget(aid));
    assert!(b.hub.vault.options.clipboard.is_empty());
    Ok(())
}

#[tokio::test]
async fn unreachable_first_path_does_not_delay_authenticated_pairing() -> Result<()> {
    let a = Node::new("A", Vault::new()?)?;
    let b = Node::new("B", Vault::new()?)?;
    let silent = std::net::UdpSocket::bind((std::net::Ipv4Addr::LOCALHOST, 0))?;
    let mut peer = b.peer()?;
    let good = peer.addrs[0];
    peer.addrs.insert(0, silent.local_addr()?);
    let inbound = async {
        let incoming = b.local.ep.accept().await.unwrap().await?;
        b.local.identify(incoming, None).await
    };
    let (client, server) = timeout(Duration::from_secs(2), async {
        tokio::try_join!(a.local.dial(&peer, true), inbound)
    })
    .await??;
    assert_eq!(client.code, server.code);
    assert_eq!(client.conn.remote_address(), good);
    assert_eq!(client.source, Some(std::net::Ipv4Addr::LOCALHOST));
    Ok(())
}

#[tokio::test]
async fn game_mode_requires_both_permissions_on_each_side() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    a.open(&mut b, true).await?;
    let (aid, bid) = (a.local.id.clone(), b.local.id.clone());
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    let active = |node: &Node, id: &Id| {
        node.hub.shares[id]
            .stop
            .game
            .load(std::sync::atomic::Ordering::Acquire)
    };
    a.command(Command::SetGame(bid.clone(), true));
    b.command(Command::SetGame(aid.clone(), true));
    assert!(!active(&a, &bid) && !active(&b, &aid));
    a.command(Command::SetKeyboard(true));
    b.step().await?;
    assert!(!active(&a, &bid) && !active(&b, &aid));
    b.command(Command::SetKeyboard(true));
    a.step().await?;
    assert!(active(&a, &bid) && active(&b, &aid));
    a.command(Command::SetGame(bid.clone(), false));
    b.step().await?;
    assert!(!active(&a, &bid) && !active(&b, &aid));
    assert!(active_keyboard(&a, &bid));
    fn active_keyboard(node: &Node, id: &Id) -> bool {
        node.hub.shares[id]
            .stop
            .keyboard
            .load(std::sync::atomic::Ordering::Acquire)
    }
    Ok(())
}

#[tokio::test]
async fn ddc_round_trip_and_rollback_over_quic() -> Result<()> {
    use std::sync::atomic::{AtomicU16, Ordering::SeqCst};
    static PORT: AtomicU16 = AtomicU16::new(18);
    fn monitor(_: &str, expected: u16, target: u16) -> bool {
        PORT.compare_exchange(expected, target, SeqCst, SeqCst)
            .is_ok()
    }
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    a.hub.monitor_io = monitor;
    b.hub.monitor_io = monitor;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "Mac".into(),
        target: Some(("Win".into(), false)),
    });
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected: a.hub.vault.panels[&bid].clone(),
        edit: PanelEdit::Wiring(
            "Mac".into(),
            Wiring {
                here: Some(18),
                there: Some(15),
            },
        ),
    });
    b.until(|h| {
        h.vault
            .panels
            .get(&aid)
            .is_some_and(|p| p.links[0].wiring.here == Some(15))
    })
    .await?;
    let click = |node: &mut Node, id: &Id, grant| {
        node.command(Command::Monitor {
            peer: id.clone(),
            generation: node.hub.live[id].generation,
            expected: node.hub.vault.panels[id].clone(),
            screen: node.local.name.clone(),
            grant,
        });
    };
    a.command(Command::Monitor {
        peer: bid.clone(),
        generation: a.hub.live[&bid].generation + 1,
        expected: a.hub.vault.panels[&bid].clone(),
        screen: "Mac".into(),
        grant: Some(true),
    });
    assert!(a.hub.permissions().is_empty());
    click(&mut a, &bid, Some(true));
    b.step().await?;
    click(&mut a, &bid, None);
    assert_eq!(a.hub.switch_status, SwitchStatus::Failed);
    assert_eq!(PORT.load(SeqCst), 18);
    click(&mut b, &aid, Some(true));
    a.until(|h| h.permissions().values().any(|v| *v)).await?;
    b.until(|h| h.permissions().values().any(|v| *v)).await?;
    async fn complete(a: &mut Node, b: &mut Node) -> Result<()> {
        timeout(Duration::from_secs(4), async {
            while ![&*a, &*b].iter().all(|node| {
                node.hub.switch_status == SwitchStatus::Verified
                    && node.hub.permissions().values().any(|v| *v)
            }) {
                tokio::select! {r=a.step()=>r?,r=b.step()=>r?}
            }
            Ok::<_, Error>(())
        })
        .await?
    }
    // Destination requests the input from the owner.
    click(&mut b, &aid, None);
    complete(&mut a, &mut b).await?;
    assert_eq!(PORT.load(SeqCst), 15);
    assert!(a.hub.vault.panels[&bid].links[0].on_peer);
    // Current owner initiates the return.
    click(&mut b, &aid, None);
    complete(&mut a, &mut b).await?;
    assert_eq!(PORT.load(SeqCst), 18);
    // Simulate a lost acknowledgement and a user selecting a third input.
    click(&mut a, &bid, None);
    a.until(|_| PORT.load(SeqCst) == 15).await?;
    PORT.store(27, SeqCst);
    let serial = a.hub.switch_job.as_ref().unwrap().serial;
    a.hub.handle(
        Event::Monitor(serial, switching::Completion::Timeout),
        &a.local,
        &mut a.tasks,
    );
    a.until(|h| h.switch_status == SwitchStatus::CheckMonitor)
        .await?;
    assert_eq!(PORT.load(SeqCst), 27);
    assert!(!a.hub.vault.panels[&bid].links[0].on_peer);
    // A disconnected destination cannot confirm a change.
    PORT.store(18, SeqCst);
    click(&mut a, &bid, None);
    a.until(|_| PORT.load(SeqCst) == 15).await?;
    assert!(!a.hub.vault.panels[&bid].links[0].on_peer);
    let generation = a.hub.live[&bid].generation;
    a.hub.handle(
        Event::Closed(bid.clone(), generation),
        &a.local,
        &mut a.tasks,
    );
    a.until(|h| h.switch_status == SwitchStatus::Restored)
        .await?;
    assert_eq!(PORT.load(SeqCst), 18);
    assert!(a.hub.permissions().is_empty());
    assert!(!a.hub.vault.panels[&bid].links[0].on_peer);
    Ok(())
}

#[tokio::test]
async fn multi_panel_scene_preflight_rollback_and_retry() -> Result<()> {
    use std::sync::{
        Mutex,
        atomic::{AtomicBool, Ordering::SeqCst},
    };
    type Hardware = ([u16; 2], Vec<(usize, u16)>);
    static INPUTS: Mutex<Hardware> = Mutex::new(([15, 18], Vec::new()));
    static REFUSE_SECOND: AtomicBool = AtomicBool::new(true);
    fn io(screen: &str, expected: u16, target: u16) -> bool {
        let i = usize::from(screen.ends_with('2'));
        let mut state = INPUTS.lock().unwrap();
        if state.0[i] != expected {
            return false;
        }
        if expected != target {
            state.1.push((i, target));
            if i == 1 && REFUSE_SECOND.load(SeqCst) {
                return false;
            }
            state.0[i] = target;
        }
        true
    }
    async fn pump(a: &mut Node, b: &mut Node, ready: impl Fn(&Hub, &Hub) -> bool) -> Result<()> {
        timeout(Duration::from_secs(6), async {
            while !ready(&a.hub, &b.hub) {
                tokio::select! {r=a.step()=>r?,r=b.step()=>r?}
            }
            Ok::<_, Error>(())
        })
        .await?
    }
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    for node in [&mut a, &mut b] {
        node.hub.monitor_io = io;
        let mut second = node.hub.local_displays[0].clone();
        second.id.push('2');
        second.x = 1920;
        second.primary = false;
        node.hub.local_displays.push(second);
    }
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    let assign = |suffix: &str, on_peer| Command::ConfigurePanel {
        peer: bid.clone(),
        screen: format!("A{suffix}"),
        target: Some((format!("B{suffix}"), on_peer)),
    };
    for suffix in ["", "2"] {
        a.command(assign(suffix, suffix == "2"));
        a.command(Command::EditPanel {
            peer: bid.clone(),
            expected: a.hub.vault.panels[&bid].clone(),
            edit: PanelEdit::Wiring(
                format!("A{suffix}"),
                Wiring {
                    here: Some(18),
                    there: Some(15),
                },
            ),
        });
    }
    a.command(Command::SetPeerPosition(bid.clone(), 1920, 20, Edge::Right));
    a.command(Command::SavePreset("Exchange".into()));
    a.hub.windows.simulate();
    a.command(Command::Windows("Exchange".into(), WindowAction::Remember));
    a.until(|h| h.windows.status == WindowStatus::Saved(1))
        .await?;
    a.command(assign("2", false));
    a.command(Command::SavePreset("Here".into()));
    a.command(assign("", true));
    a.command(assign("2", false));
    a.command(Command::SetPeerPosition(bid.clone(), -1920, 10, Edge::Left));
    a.command(Command::SavePreset("Original".into()));
    pump(&mut a, &mut b, |h, k| {
        k.vault.panels.get(&aid) == Some(&h.vault.panels[&bid].clone().reverse())
    })
    .await?;
    let allow = |node: &mut Node, id: &Id, suffix: &str, value| {
        node.command(Command::Monitor {
            generation: node.hub.live[id].generation,
            peer: id.clone(),
            expected: node.hub.vault.panels[id].clone(),
            screen: format!("{}{suffix}", node.local.name),
            grant: Some(value),
        });
    };
    for suffix in ["", "2"] {
        allow(&mut a, &bid, suffix, true);
    }
    allow(&mut b, &aid, "", true);
    pump(&mut a, &mut b, |h, _| h.permissions().values().any(|v| *v)).await?;
    assert!(!a.hub.scenes().contains_key("Exchange"));
    assert_eq!(a.hub.scenes()["Here"].count(), 1);
    // Automation cannot bypass either side's session grant.
    let automatic = Rule {
        preset: "Exchange".into(),
        trigger: Trigger::Connected(bid.clone()),
        hardware: true,
        enabled: true,
    };
    let after_manual = Instant::now() + Duration::from_secs(15);
    a.hub
        .apply_rule(automatic.clone(), after_manual, &a.local, &mut a.tasks);
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Blocked("Exchange".into())
    );
    assert!(INPUTS.lock().unwrap().1.is_empty());
    allow(&mut b, &aid, "2", true);
    pump(&mut a, &mut b, |h, _| h.scenes().contains_key("Exchange")).await?;
    // Both grants still do not authorize a layout-only rule to move inputs.
    a.hub.apply_rule(
        Rule {
            hardware: false,
            ..automatic.clone()
        },
        after_manual,
        &a.local,
        &mut a.tasks,
    );
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Blocked("Exchange".into())
    );
    assert!(INPUTS.lock().unwrap().1.is_empty());
    let old = a.hub.scenes()["Exchange"].clone();
    assert_eq!(old.count(), 2);
    allow(&mut a, &bid, "2", false);
    a.command(Command::SwitchPreset(old.clone()));
    assert_eq!(a.hub.switch_status, SwitchStatus::Failed);
    assert!(INPUTS.lock().unwrap().1.is_empty());
    allow(&mut a, &bid, "2", true);
    a.command(Command::SwitchPreset(old.clone()));
    assert!(a.hub.scene.is_some());
    a.command(Command::ApplyPreset("Exchange".into()));
    assert!(a.hub.vault.panels[&bid].links[0].on_peer);
    pump(&mut a, &mut b, |h, _| h.scene.is_none()).await?;
    assert_eq!(a.hub.switch_status, SwitchStatus::Restored);
    assert_eq!(a.hub.windows.status, WindowStatus::Saved(1));
    assert_eq!(
        *INPUTS.lock().unwrap(),
        ([15, 18], vec![(0, 18), (1, 15), (0, 15)])
    );
    assert_eq!(a.hub.vault.trusted[&bid].pos, Some((-1920, 10)));
    pump(&mut a, &mut b, |h, _| h.scenes().contains_key("Exchange")).await?;
    a.command(Command::SwitchPreset(old));
    assert!(a.hub.scene.is_none());
    REFUSE_SECOND.store(false, SeqCst);
    a.hub
        .apply_rule(automatic, after_manual, &a.local, &mut a.tasks);
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Switching("Exchange".into())
    );
    a.hub.reconcile(&a.local, &mut a.tasks);
    pump(&mut a, &mut b, |h, _| {
        h.scene.is_none()
            && h.scenes().contains_key("Original")
            && h.windows.status
                == WindowStatus::Restored {
                    matched: 1,
                    total: 1,
                }
    })
    .await?;
    assert_eq!(a.hub.switch_status, SwitchStatus::Verified);
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Applied("Exchange".into())
    );
    assert_eq!(INPUTS.lock().unwrap().0, [18, 15]);
    assert_eq!(a.hub.vault.trusted[&bid].pos, Some((1920, 20)));
    assert_eq!(b.hub.vault.trusted[&aid].pos, Some((-1920, -20)));

    // Both panels now display B after a manual input change. A asks B to
    // switch both, then fails to read the second. B must finish restoring
    // it before the first panel can be switched back.
    a.command(assign("", true));
    *INPUTS.lock().unwrap() = ([15, 15], vec![]);
    pump(&mut a, &mut b, |h, _| {
        h.scenes().get("Here").is_some_and(|s| s.count() == 2)
    })
    .await?;
    a.command(Command::SwitchPreset(a.hub.scenes()["Here"].clone()));
    pump(&mut a, &mut b, |h, _| {
        h.scene
            .as_ref()
            .is_some_and(|batch| batch.progress().index == 2)
            && h.switch_job.as_ref().is_some_and(|j| j.reading())
    })
    .await?;
    let serial = a.hub.switch_job.as_ref().unwrap().serial;
    a.hub.handle(
        Event::Monitor(serial, switching::Completion::Read(false)),
        &a.local,
        &mut a.tasks,
    );
    pump(&mut a, &mut b, |h, k| {
        h.scene.is_none() && k.switch_job.is_none()
    })
    .await?;
    assert_eq!(
        *INPUTS.lock().unwrap(),
        ([15, 15], vec![(0, 18), (1, 18), (1, 15), (0, 15)])
    );
    assert_eq!(a.hub.switch_status, SwitchStatus::CheckMonitor);
    assert!(a.hub.vault.panels[&bid].links.iter().all(|l| l.on_peer));
    Ok(())
}

#[tokio::test]
async fn workspace_keys_are_local_unique_and_persistent() -> Result<()> {
    let mut node = Node::new("Desk", Vault::new()?)?;
    for name in ["Split", "Solo"] {
        node.command(Command::SavePreset(name.into()));
    }
    assert!(node.hub.snapshot(&node.local).shortcuts.is_empty());
    node.command(Command::BindPreset("Solo".into(), 3));
    node.command(Command::BindPreset("Split".into(), 3));
    assert!(!node.hub.notice.is_empty());
    node.command(Command::BindPreset("Split".into(), 10));
    assert!(!node.hub.notice.is_empty());
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("bindings.db");
    store::save_to_path(&path, &node.hub.vault)?;
    let mut node = Node::new("Desk", store::load_from_path(&path)?)?;
    assert_eq!(
        node.hub.snapshot(&node.local).shortcuts,
        BTreeMap::from([("Solo".into(), 3)])
    );
    node.command(Command::BindPreset("Solo".into(), 0));
    node.command(Command::BindPreset("Split".into(), 3));
    node.command(Command::DeletePreset("Split".into()));
    assert!(node.hub.snapshot(&node.local).shortcuts.is_empty());
    Ok(())
}

#[tokio::test]
async fn automation_rules_survive_restart_pause_and_remove_with_preset() -> Result<()> {
    let mut node = Node::new("Desk", Vault::new()?)?;
    for name in ["Office", "Focus"] {
        node.command(Command::SavePreset(name.into()));
    }
    let layout = Trigger::Desktop(Desktop::capture(&node.hub.local_displays));
    let edit = |node: &mut Node, e| node.command(Command::Automation(e));
    edit(
        &mut node,
        AutomationEdit::Add("Office".into(), layout.clone()),
    );
    let rule = node.hub.vault.options.rules[0].clone();
    assert!(!rule.hardware && rule.enabled);
    edit(&mut node, AutomationEdit::Add("Focus".into(), layout));
    assert_eq!(node.hub.automation.status, AutomationStatus::Invalid);
    assert_eq!(node.hub.vault.options.rules.len(), 1);
    edit(&mut node, AutomationEdit::Hardware(rule.clone(), true));
    edit(&mut node, AutomationEdit::Remove(rule));
    assert_eq!(node.hub.automation.status, AutomationStatus::Invalid);
    let armed = node.hub.vault.options.rules[0].clone();
    edit(&mut node, AutomationEdit::Retarget(armed, "Focus".into()));
    assert!(!node.hub.vault.options.rules[0].hardware);
    edit(&mut node, AutomationEdit::Pause(true));
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("rules.db");
    store::save_to_path(&path, &node.hub.vault)?;
    let mut node = Node::new("Desk", store::load_from_path(&path)?)?;
    assert!(!node.hub.watching());
    edit(&mut node, AutomationEdit::Pause(false));
    let saved = node.hub.vault.options.rules[0].clone();
    assert!(node.hub.watching());
    edit(&mut node, AutomationEdit::Enable(saved, false));
    assert!(!node.hub.watching());
    node.command(Command::DeletePreset("Focus".into()));
    assert!(node.hub.vault.options.rules.is_empty());
    Ok(())
}

#[tokio::test]
async fn automation_restores_windows_and_respects_manual_override() -> Result<()> {
    let mut a = Node::new("Desk", Vault::new()?)?;
    a.hub.windows.simulate();
    let name = String::from("Local");
    a.command(Command::SavePreset(name.clone()));
    a.command(Command::Windows(name.clone(), WindowAction::Remember));
    a.until(|h| h.windows.status == WindowStatus::Saved(1))
        .await?;
    let rule = Rule {
        preset: name.clone(),
        trigger: Trigger::Desktop(Desktop::capture(&a.hub.local_displays)),
        hardware: false,
        enabled: true,
    };
    let now = Instant::now();
    a.hub.apply_rule(rule.clone(), now, &a.local, &mut a.tasks);
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Busy(name.clone())
    );
    a.hub.apply_rule(
        rule.clone(),
        now + Duration::from_secs(12),
        &a.local,
        &mut a.tasks,
    );
    assert_eq!(
        a.hub.automation.status,
        AutomationStatus::Applied(name.clone())
    );
    a.until(|h| {
        h.windows.status
            == WindowStatus::Restored {
                matched: 1,
                total: 1,
            }
    })
    .await?;
    a.hub
        .apply_rule(rule, now + Duration::from_secs(16), &a.local, &mut a.tasks);
    assert_eq!(a.hub.automation.status, AutomationStatus::Busy(name));
    Ok(())
}

#[tokio::test]
async fn automation_polls_desktop_edges_without_app_access_or_replaying_pause() -> Result<()> {
    let mut node = Node::new("Studio", Vault::new()?)?;
    let original = node.hub.local_displays.clone();
    node.command(Command::SavePreset("Studio".into()));
    node.command(Command::Automation(AutomationEdit::Add(
        "Studio".into(),
        Trigger::Desktop(Desktop::capture(&original)),
    )));
    node.hub.poll_rules(&mut node.tasks);
    node.command(Command::Automation(AutomationEdit::Pause(true)));
    node.step().await?;
    assert_eq!(node.hub.automation.status, AutomationStatus::Idle);
    node.command(Command::Automation(AutomationEdit::Pause(false)));
    node.hub.poll_rules(&mut node.tasks);
    node.step().await?;
    let mut moved = original.clone();
    moved[0].x = 400;
    node.command(Command::ReportLocalDisplays(moved));
    node.hub.poll_rules(&mut node.tasks);
    node.step().await?;
    node.command(Command::ReportLocalDisplays(original));
    node.hub.poll_rules(&mut node.tasks);
    node.step().await?;
    assert_eq!(node.hub.automation.status, AutomationStatus::Idle);
    tokio::time::sleep(Duration::from_millis(1510)).await;
    node.hub.poll_rules(&mut node.tasks);
    node.step().await?;
    assert_eq!(
        node.hub.automation.status,
        AutomationStatus::Applied("Studio".into())
    );
    Ok(())
}

async fn file_state(node: &Node, id: &Id, phase: FilePhase) -> Result<Transfer> {
    timeout(Duration::from_secs(5), async {
        loop {
            let view = node.hub.files[id].status.borrow().clone();
            if view.phase == phase {
                return view;
            }
            assert_ne!(view.phase, FilePhase::Failed, "unexpected failure {view:?}");
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .map_err(Into::into)
}

#[tokio::test]
async fn files_over_quic_require_current_approval_resume_and_leave_input_connected() -> Result<()> {
    use FileAction::*;
    use FilePhase::*;
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let downloads = tempfile::tempdir()?;
    b.hub.downloads = Some(downloads.path().into());
    let dir = source.path().join("演示 folder");
    std::fs::create_dir_all(dir.join("empty"))?;
    let bytes = vec![42u8; 2 * 1024 * 1024 + 19];
    std::fs::write(dir.join("data"), &bytes)?;
    std::fs::write(dir.join("blank"), [])?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }

    let send = || {
        Command::File(
            bid.clone(),
            Drop(vec![url::Url::from_file_path(&dir).unwrap().to_string()]),
        )
    };
    a.command(send());
    b.step().await?;
    let first = file_state(&b, &aid, Incoming).await?;
    assert_eq!(first.count, 4);
    assert_eq!(first.total, bytes.len() as u64);
    b.command(Command::File(aid.clone(), Accept(first.number + 1)));
    assert_eq!(b.hub.files[&aid].status.borrow().phase, Incoming);
    assert_eq!(std::fs::read_dir(downloads.path())?.count(), 0);
    b.command(Command::File(aid.clone(), Cancel(first.number)));
    file_state(&a, &bid, Failed).await?;
    a.command(send());
    b.step().await?;
    let next = file_state(&b, &aid, Incoming).await?;
    b.command(Command::File(aid.clone(), Accept(next.number)));
    a.step().await?;
    let outgoing = file_state(&a, &bid, Sending).await?;
    timeout(Duration::from_secs(3), async {
        while b.hub.files[&aid].status.borrow().done < 262144 {
            tokio::time::sleep(Duration::from_millis(3)).await;
        }
    })
    .await?;
    a.command(Command::File(bid.clone(), Cancel(outgoing.number)));
    let interrupted = file_state(&b, &aid, Failed).await?;
    assert!(interrupted.done > 0 && interrupted.done < first.total);
    assert_eq!(std::fs::read_dir(downloads.path())?.count(), 0);
    // Retain the receiving actor, but force a fresh authenticated connection.
    a.hub.live[&bid].conn.close(0u32.into(), b"link lost");
    tokio::try_join!(
        a.until(|h| h.live.is_empty()),
        b.until(|h| h.live.is_empty())
    )?;
    a.tasks.shutdown().await;
    b.tasks.shutdown().await;
    a.open(&mut b, false).await?;
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    let generation = a.hub.shares[&bid].generation;
    a.command(send());
    b.step().await?;
    let retry = file_state(&b, &aid, Incoming).await?;
    // Edits after the offer must never travel under the old manifest.
    std::fs::write(dir.join("data"), b"edited after offer")?;
    b.command(Command::File(aid.clone(), Accept(retry.number)));
    a.step().await?;
    let resumed = file_state(&a, &bid, Sending).await?;
    assert!(resumed.done >= interrupted.done);
    a.command(Command::SetKeyboard(true));
    b.step().await?;
    assert!(b.hub.live[&aid].keyboard);
    let received = file_state(&b, &aid, Done).await?;
    file_state(&a, &bid, Done).await?;
    let root = received.folder.unwrap().join("演示 folder");
    assert_eq!(received.received, vec![root.clone()]);
    assert_eq!(std::fs::read(root.join("data"))?, bytes);
    assert!(root.join("empty").is_dir());
    assert_eq!(root.join("blank").metadata()?.len(), 0);
    assert_eq!(a.hub.shares[&bid].generation, generation);
    Ok(())
}

#[tokio::test]
async fn direct_files_use_new_copies_only_and_do_not_echo_or_override_local_changes() -> Result<()>
{
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let dest = tempfile::tempdir()?;
    b.hub.downloads = Some(dest.path().into());
    let path = source.path().join("测试.txt");
    std::fs::write(&path, b"from clipboard")?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    let left = Arc::new(std::sync::Mutex::new(clipboard::Simulated {
        rev: 1,
        files: vec![path.clone()],
        ..Default::default()
    }));
    let right = Arc::new(std::sync::Mutex::new(clipboard::Simulated::default()));
    a.hub.live.get_mut(&bid).unwrap().clip.board.simulated = Some(left.clone());
    b.hub.live.get_mut(&aid).unwrap().clip.board.simulated = Some(right.clone());
    a.command(Command::SetDirectFiles(bid.clone(), true));
    b.step().await?;
    assert!(!a.hub.live[&bid].direct.enabled && !b.hub.live[&aid].direct.enabled);
    b.command(Command::SetDirectFiles(aid.clone(), true));
    a.step().await?;
    assert!(a.hub.live[&bid].direct.enabled && b.hub.live[&aid].direct.enabled);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(a.tasks.try_join_next().is_none());
    left.lock().unwrap().rev += 1;
    a.step().await?;
    b.step().await?;
    a.step().await?;
    file_state(&b, &aid, FilePhase::Copied).await?;
    file_state(&a, &bid, FilePhase::Done).await?;
    let received = right.lock().unwrap().files[0].clone();
    assert_eq!(std::fs::read(&received)?, b"from clipboard");
    assert_eq!(std::fs::read_dir(dest.path())?.count(), 0);
    tokio::time::sleep(Duration::from_millis(250)).await;
    assert!(b.tasks.try_join_next().is_none());
    // A later local copy takes precedence while a new file is in flight.
    std::fs::write(&path, vec![7u8; 1024 * 1024])?;
    left.lock().unwrap().rev += 1;
    a.step().await?;
    b.step().await?;
    file_state(&b, &aid, FilePhase::Receiving).await?;
    {
        let mut r = right.lock().unwrap();
        r.rev += 1;
        r.files.clear();
        r.imported = false;
    }
    a.step().await?;
    file_state(&b, &aid, FilePhase::Failed).await?;
    file_state(&a, &bid, FilePhase::Failed).await?;
    assert!(right.lock().unwrap().files.is_empty());
    // An edge drop goes to Downloads without replacing the file clipboard.
    let generation = a.hub.live[&bid].generation;
    let uris = vec![url::Url::from_file_path(&path).unwrap().to_string()];
    let stop = a.hub.shares[&bid].stop.clone();
    let edge = if a.hub.vault.trusted[&bid].edge == Edge::Right {
        1919
    } else {
        0
    };
    let position = (edge, 450);
    let drop_command = |n| Command::File(bid.clone(), FileAction::EdgeDrop(n, uris.clone()));
    a.command(drop_command(generation));
    assert!(!a.hub.files[&bid].running());
    stop.drag_point(Some(position));
    assert!(stop.drop_zone().is_some());
    a.command(drop_command(generation + 1));
    assert!(!a.hub.files[&bid].running());
    let hover = |v| Command::File(bid.clone(), FileAction::Hover(generation, v));
    a.command(hover(true));
    b.step().await?;
    assert!(b.hub.snapshot(&b.local).diagnostics[&aid].drop_preview);
    a.command(hover(false));
    b.step().await?;
    assert!(!b.hub.snapshot(&b.local).diagnostics[&aid].drop_preview);
    a.command(hover(true));
    b.step().await?;
    a.command(drop_command(generation));
    b.step().await?;
    b.step().await?;
    a.step().await?;
    let dropped = file_state(&b, &aid, FilePhase::Done).await?;
    file_state(&a, &bid, FilePhase::Done).await?;
    assert_eq!(
        std::fs::read(dropped.folder.unwrap().join("测试.txt"))?,
        std::fs::read(&path)?
    );
    assert!(right.lock().unwrap().files.is_empty());
    let custom = tempfile::tempdir()?;
    b.command(Command::SetDropDestination(
        aid.clone(),
        DropDestination::Folder("relative".into()),
    ));
    assert!(!b.hub.vault.options.drop_destinations.contains_key(&aid));
    for policy in [
        DropDestination::Application,
        DropDestination::Folder(custom.path().into()),
    ] {
        if !cfg!(any(windows, target_os = "macos")) && matches!(policy, DropDestination::Folder(_))
        {
            continue;
        }
        b.command(Command::SetDropDestination(aid.clone(), policy.clone()));
        a.command(hover(true));
        b.step().await?;
        a.command(drop_command(generation));
        b.step().await?;
        b.step().await?;
        a.step().await?;
        let transfer = file_state(&b, &aid, FilePhase::Done).await?;
        file_state(&a, &bid, FilePhase::Done).await?;
        assert_eq!(transfer.native_drop, policy == DropDestination::Application);
        assert_eq!(transfer.received.len(), 1);
        let file = &transfer.received[0];
        if policy == DropDestination::Application {
            assert!(file.starts_with(dest.path()));
        } else {
            assert_eq!(file, &custom.path().join("测试.txt"));
        }
        assert_eq!(std::fs::read(file)?, std::fs::read(&path)?);
        assert!(right.lock().unwrap().files.is_empty());
    }
    // Negotiate before we expose any bytes. Only an actual crossing starts
    // transfer. This test has no real OS input lease, so a late commit must
    // recover to the file card, never deliver into an unrelated window.
    a.command(Command::SetDropDestination(
        bid.clone(),
        DropDestination::Continuous,
    ));
    b.step().await?;
    b.command(Command::SetDropDestination(
        aid.clone(),
        DropDestination::Continuous,
    ));
    a.step().await?;
    let enter = || Command::File(bid.clone(), FileAction::Enter(generation, uris.clone()));
    // Exercise the original, fully staged drag path below the lazy threshold.
    std::fs::write(&path, b"small file")?;
    // Simulate an input lease only for epoch 42, plus a stale epoch.
    b.hub.receiving_epoch = |_, epoch| epoch == 42;
    for (cancel, epoch) in [(true, 42), (false, 41), (false, 42)] {
        stop.drop_target
            .crossing
            .store(0, std::sync::atomic::Ordering::Release);
        a.command(enter());
        b.step().await?;
        assert!(!a.hub.files.get(&bid).is_some_and(files::Job::running));
        stop.drop_target
            .crossing
            .store(epoch, std::sync::atomic::Ordering::Release);
        a.hub.reconcile(&a.local, &mut a.tasks);
        b.step().await?;
        a.step().await?;
        timeout(Duration::from_secs(3), b.hub.drag_ready.notified()).await?;
        let in_flight = b.hub.files[&aid].status.borrow().clone();
        let (ticket, paths) = in_flight.flight.unwrap();
        assert_eq!(std::fs::read(&paths[0])?, std::fs::read(&path)?);
        assert!(in_flight.folder.is_none());
        assert_eq!(ticket.claim(), epoch == 42);
        if cancel {
            a.command(hover(false));
            b.step().await?;
            file_state(&b, &aid, FilePhase::Failed).await?;
            assert!(!paths[0].exists());
            assert_eq!(ticket.state(), DragState::Cancelled);
        } else {
            a.command(drop_command(generation));
            b.step().await?;
            let received = file_state(&b, &aid, FilePhase::Done).await?;
            file_state(&a, &bid, FilePhase::Done).await?;
            assert_eq!(received.native_drop, epoch != 42);
            if epoch == 42 {
                assert_eq!(ticket.state(), DragState::Released);
                ticket.cancel();
                b.hub.drag_ready.notified().await;
                assert!(b.hub.snapshot(&b.local).transfers[&aid].native_drop);
            }
            assert_eq!(received.received, paths);
            assert!(received.flight.is_none());
        }
    }
    // An older peer never advertises lazy files, even for a larger drag.
    a.hub.live.get_mut(&bid).unwrap().direct.lazy_files = false;
    std::fs::write(&path, vec![7u8; 1024 * 1024])?;
    // Release before the receiver is ready must bypass native tracking.
    stop.drop_target
        .crossing
        .store(43, std::sync::atomic::Ordering::Release);
    a.command(enter());
    b.step().await?;
    a.command(drop_command(generation));
    b.step().await?;
    b.step().await?;
    a.step().await?;
    let quick = file_state(&b, &aid, FilePhase::Done).await?;
    file_state(&a, &bid, FilePhase::Done).await?;
    assert!(quick.native_drop && quick.flight.is_none());
    assert!(
        timeout(Duration::from_millis(10), b.hub.drag_ready.notified())
            .await
            .is_err()
    );
    b.command(Command::SetDirectFiles(aid.clone(), false));
    a.step().await?;
    assert!(!a.hub.live[&bid].direct.enabled && !b.hub.live[&aid].direct.enabled);
    assert!(stop.drop_zone().is_none());
    a.command(drop_command(generation));
    assert!(!a.hub.files[&bid].running());
    assert!(a.hub.shares.contains_key(&bid));
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn continuous_large_file_requires_commit_and_native_demand() -> Result<()> {
    use std::sync::atomic::Ordering;
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    b.hub.receiving_epoch = |_, n| n == 42;
    let path = source.path().join("演示.bin");
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    a.hub.live.get_mut(&bid).unwrap().clip.board.simulated = Some(Default::default());
    b.hub.live.get_mut(&aid).unwrap().clip.board.simulated = Some(Default::default());
    a.command(Command::SetDirectFiles(bid.clone(), true));
    b.step().await?;
    b.command(Command::SetDirectFiles(aid.clone(), true));
    a.step().await?;
    a.command(Command::SetDropDestination(
        bid.clone(),
        DropDestination::Continuous,
    ));
    b.step().await?;
    b.command(Command::SetDropDestination(
        aid.clone(),
        DropDestination::Continuous,
    ));
    a.step().await?;
    let gen_id = a.hub.live[&bid].generation;
    let stop = a.hub.shares[&bid].stop.clone();
    let edge = if a.hub.vault.trusted[&bid].edge == Edge::Right {
        1919
    } else {
        0
    };
    let urls = vec![url::Url::from_file_path(&path).unwrap().to_string()];
    let payload = vec![27u8; 1024 * 1024];
    for scenario in ["withdraw", "edit", "consume", "reject", "revoke"] {
        let dest = tempfile::tempdir()?;
        b.hub.downloads = Some(dest.path().into());
        if scenario == "withdraw" {
            std::fs::File::create(&path)?.set_len(128 * 1024 * 1024)?;
        } else {
            std::fs::write(&path, &payload)?;
        }
        stop.drag_point(Some((edge, 450)));
        stop.drop_target.crossing.store(42, Ordering::Release);
        let start = Instant::now();
        a.command(Command::File(
            bid.clone(),
            FileAction::Enter(gen_id, urls.clone()),
        ));
        b.step().await?;
        b.step().await?;
        a.step().await?;
        // The shared wakeup can also come from a previous native rejection.
        // Observe this transfer, even if a prior notification is still pending.
        let mut transfer = b.hub.files[&aid].status.subscribe();
        let status = timeout(
            Duration::from_secs(3),
            transfer.wait_for(|s| s.flight.is_some()),
        )
        .await??
        .clone();
        let (ticket, paths) = status.flight.unwrap();
        let file = ticket.promise().unwrap().clone();
        eprintln!(
            "{} bytes, local promise ready in {:?}, body bytes {}",
            file.size(),
            start.elapsed(),
            status.done
        );
        assert!(paths.is_empty() && ticket.claim());
        assert_eq!(file.name(), "演示.bin");
        assert!(file.materialize().is_none());
        assert_eq!(status.done, 0);
        assert_eq!(std::fs::read_dir(dest.path())?.count(), 0);
        if scenario == "revoke" {
            b.command(Command::SetReceiveInput(aid.clone(), false));
            assert!(!b.hub.files.contains_key(&aid));
            assert!(b.hub.live[&aid].direct.enabled);
            timeout(Duration::from_secs(2), async {
                while ticket.state() != DragState::Cancelled {
                    tokio::task::yield_now().await;
                }
            })
            .await?;
            assert!(file.materialize().is_none());
            assert_eq!(std::fs::read_dir(dest.path())?.count(), 0);
            continue;
        }
        if scenario == "withdraw" {
            a.command(Command::File(bid.clone(), FileAction::Hover(gen_id, false)));
            b.step().await?;
            file_state(&b, &aid, FilePhase::Failed).await?;
            assert_eq!(ticket.state(), DragState::Cancelled);
            continue;
        }
        a.command(Command::File(
            bid.clone(),
            FileAction::EdgeDrop(gen_id, urls.clone()),
        ));
        b.step().await?;
        timeout(Duration::from_secs(2), async {
            while ticket.state() == DragState::Held {
                tokio::task::yield_now().await;
            }
        })
        .await?;
        assert_eq!(ticket.state(), DragState::Released);
        tokio::time::sleep(Duration::from_millis(60)).await;
        assert_eq!(a.hub.files[&bid].status.borrow().done, 0);
        assert_eq!(std::fs::read_dir(dest.path())?.count(), 0);
        if scenario == "reject" {
            ticket.cancel();
            let card = file_state(&b, &aid, FilePhase::Done).await?;
            file_state(&a, &bid, FilePhase::Done).await?;
            assert!(card.native_drop);
            assert_eq!(std::fs::read(&card.received[0])?, payload);
            continue;
        }
        if scenario == "edit" {
            std::fs::write(&path, b"changed")?;
        }
        let consumer = file.clone();
        let fetched = timeout(
            Duration::from_secs(4),
            tokio::task::spawn_blocking(move || consumer.materialize()),
        )
        .await??;
        if scenario == "edit" {
            assert!(fetched.is_none());
            file_state(&a, &bid, FilePhase::Failed).await?;
            file_state(&b, &aid, FilePhase::Failed).await?;
            assert_eq!(std::fs::read_dir(dest.path())?.count(), 0);
        } else {
            file_state(&a, &bid, FilePhase::Done).await?;
            let delivered = file_state(&b, &aid, FilePhase::Done).await?;
            assert_eq!(fetched, Some(delivered.received[0].clone()));
            assert_eq!(file.materialize(), fetched);
            assert!(!delivered.native_drop);
            let target = dest.path().join("副本.bin");
            file.write_to(&target)?;
            assert_eq!(std::fs::read(&target)?, payload);
            assert!(file.write_to(&target).is_err());
        }
    }
    Ok(())
}

#[tokio::test]
async fn failed_forget_still_revokes_this_session() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    a.open(&mut b, true).await?;
    let id = b.local.id.clone();
    a.command(Command::Allow(id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    let stop = a.hub.shares[&id].stop.clone();
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetDirectFiles(id.clone(), true));
    assert!(a.hub.vault.options.direct_files.is_none());
    a.command(Command::Forget(id.clone()));
    assert!(stop.is_stopped());
    assert!(!a.hub.live.contains_key(&id));
    assert!(!a.hub.vault.trusted.contains_key(&id));
    assert!(!a.hub.notice.is_empty());
    Ok(())
}

#[tokio::test]
async fn wiring_conflict_cannot_delay_peer_input_block() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let mut c = Node::new("C", Vault::new()?)?;
    for peer in [&mut b, &mut c] {
        a.open(peer, true).await?;
        a.command(Command::Allow(peer.local.id.clone(), a.confirm().0));
        peer.command(Command::Allow(a.local.id.clone(), peer.confirm().0));
        for _ in 0..2 {
            tokio::try_join!(a.step(), peer.step())?;
        }
    }
    let plan = |remote: &str| PanelPlan {
        version: (1, false),
        links: vec![PanelLink {
            local: "A".into(),
            remote: remote.into(),
            on_peer: false,
            elsewhere: false,
            wiring: Wiring {
                here: Some(1),
                there: Some(2),
            },
        }],
        placement: None,
    };
    a.hub.vault.panels.insert(c.local.id.clone(), plan("C"));
    let id = b.local.id.clone();
    let generation = a.hub.live[&id].generation;
    let mut layout = b.hub.live[&a.local.id].announce.as_ref().unwrap().1.clone();
    layout.plan = plan("B").reverse();
    layout.blocks_input = true;
    assert!(layout.valid());
    let stop = a.hub.shares[&id].stop.clone();
    assert!(stop.can_send());
    a.hub.handle(
        Event::Layout(id.clone(), generation, layout),
        &a.local,
        &mut a.tasks,
    );
    assert!(a.hub.notice.contains("端口冲突"));
    assert!(!a.hub.vault.panels.contains_key(&id));
    assert!(!stop.can_send());
    Ok(())
}
