use super::*;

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
    assert!(allowed(&a, &b) && allowed(&b, &a));
    a.command(Command::SetKeyboard(false));
    b.step().await?;
    assert!(!allowed(&a, &b) && !allowed(&b, &a));
    a.command(Command::SetKeyboard(true));
    b.step().await?;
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

#[tokio::test]
async fn game_mode_requires_both_permissions_on_each_side() -> Result<()> {
    let mut vault = Vault::new()?;
    vault.keyboard = false;
    let mut a = Node::new("A", vault)?;
    let mut vault = Vault::new()?;
    vault.keyboard = false;
    let mut b = Node::new("B", vault)?;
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
async fn all_pause_disconnects_without_forgetting_or_overriding_local_choices() -> Result<()> {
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
    a.command(Command::SetClipboard(id.clone(), true));
    a.command(Command::SetDirectFiles(id.clone(), true));
    a.command(Command::SetAllPaused(true));
    assert!(stop.is_stopped() && a.hub.live.is_empty() && a.hub.files.is_empty());
    assert!(!a.hub.watching());
    a.command(Command::Pair(id.clone()));
    assert!(a.hub.dialing.is_empty());
    assert!(a.hub.vault.trusted.contains_key(&id));
    let mut restarted = Node::new(
        "A",
        serde_json::from_slice(&serde_json::to_vec(&a.hub.vault)?)?,
    )?;
    assert!(restarted.hub.vault.options.all_paused);
    restarted.command(Command::SetShareEnabled(false));
    restarted.command(Command::SetAllPaused(false));
    let s = restarted.hub.snapshot(&restarted.local);
    assert!(!s.options.all_paused && !s.share_enabled);
    assert!(s.options.clipboard.contains(&id));
    assert_eq!(s.options.direct_files, Some(id));
    Ok(())
}

#[tokio::test]
async fn pending_revocation_survives_restart_until_explicit_review() -> Result<()> {
    use std::io::Write;
    let mut f = tempfile::tempfile()?;
    f.write_all(b"boot:old")?;
    let mut a = Node::new("A", Vault::new()?)?;
    a.hub.protection = safety::Protection::startup(&mut f, &mut a.hub.vault)?;
    a.hub.save = |_| Err("disk full".into());
    let stale = a.hub.vault.clone();
    a.command(Command::SetKeyboard(false));
    assert!(!a.hub.vault.keyboard && safety::pending(&mut f)?);
    drop(a);
    let mut b = Node::new("A", stale)?;
    b.hub.protection = safety::Protection::startup(&mut f, &mut b.hub.vault)?;
    let before = b.hub.snapshot(&b.local);
    assert!(before.review_permissions && before.options.all_paused);
    b.command(Command::SetKeyboard(false));
    assert!(safety::pending(&mut f)?);
    b.command(Command::SetAllPaused(false));
    assert!(!b.hub.protection.review && !safety::pending(&mut f)?);
    assert!(!b.hub.vault.keyboard);
    Ok(())
}
