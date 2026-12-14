use super::*;

struct Node {
    local: Arc<Local>,
    hub: Hub,
    tasks: JoinSet<Event>,
}
impl Node {
    fn new(name: &str, vault: Vault) -> Result<Self> {
        Ok(Self {
            local: Arc::new(Local::new(name.into(), vault.key()?)?),
            hub: Hub::new(vault, |_| Ok(())),
            tasks: JoinSet::new(),
        })
    }
    fn peer(&self) -> Result<Peer> {
        Ok(Peer {
            id: self.local.id.clone(),
            name: self.local.name.clone(),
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
        self.hub.handle(event, &mut self.tasks);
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
