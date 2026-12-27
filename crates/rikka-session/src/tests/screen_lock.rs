use super::*;
use LockResult::*;
use screen::Message;

fn device(name: &str) -> Result<Node> {
    let mut node = Node::new(name, Vault::new()?)?;
    node.hub.lock_fn = || true;
    Ok(node)
}
async fn pair(a: &mut Node, b: &mut Node) -> Result<()> {
    a.open(b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    let (aid, bid) = (a.local.id.clone(), b.local.id.clone());
    tokio::try_join!(
        a.until(|h| h
            .live
            .get(&bid)
            .is_some_and(|p| p.state == State::Connected)),
        b.until(|h| h
            .live
            .get(&aid)
            .is_some_and(|p| p.state == State::Connected))
    )?;
    Ok(())
}
#[tokio::test]
async fn manual_before_first_layout_needs_os_confirmation() -> Result<()> {
    let (mut a, mut b) = (device("Mac")?, device("Win")?);
    pair(&mut a, &mut b).await?;
    assert!(!a.hub.vault.options.sync_lock && !b.hub.vault.options.sync_lock);
    let id = b.local.id.clone();
    assert_eq!(a.hub.live[&id].screen.allowed, None);
    a.command(Command::LockAllPeers);
    a.command(Command::LocalScreenLocked);
    assert_eq!(a.hub.locks.results[""], Confirmed);
    timeout(Duration::from_secs(3), async {
        while b.hub.locks.pending.is_none() {
            tokio::select! {r=a.step()=>r?,r=b.step()=>r?}
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert_eq!(a.hub.locks.results[&id], Pending);
    b.command(Command::LocalScreenLocked);
    a.until(|h| h.locks.results[&id] == Confirmed).await?;
    assert!(b.hub.locks.results.is_empty());
    Ok(())
}
#[tokio::test]
async fn automatic_does_not_echo_or_suppress_a_fast_relock() -> Result<()> {
    let (mut a, mut b) = (device("Mac")?, device("Win")?);
    pair(&mut a, &mut b).await?;
    a.command(Command::LocalScreenLocked);
    assert!(a.hub.locks.results.is_empty());
    a.command(Command::LocalScreenUnlocked);
    a.command(Command::SetSyncLock(true));
    b.command(Command::SetSyncLock(true));
    for _ in 0..2 {
        a.command(Command::LocalScreenLocked);
        timeout(Duration::from_secs(3), async {
            while b.hub.locks.pending.is_none() {
                tokio::select! {r=a.step()=>r?,r=b.step()=>r?}
            }
            Ok::<_, Error>(())
        })
        .await??;
        b.command(Command::LocalScreenLocked);
        b.command(Command::LocalScreenLocked);
        assert!(b.hub.locks.results.is_empty());
        a.until(|h| h.locks.results[&b.local.id] == Confirmed)
            .await?;
        b.command(Command::LocalScreenUnlocked);
        a.command(Command::LocalScreenUnlocked);
    }
    Ok(())
}
#[tokio::test]
async fn multi_device_denial_and_os_failure_are_independent() -> Result<()> {
    let (mut a, mut b, mut c) = (device("Mac")?, device("Win")?, device("Laptop")?);
    pair(&mut a, &mut b).await?;
    tokio::try_join!(
        a.until(|h| !h.shares.is_empty()),
        b.until(|h| !h.shares.is_empty())
    )?;
    pair(&mut a, &mut c).await?;
    b.command(Command::SetRemoteLock(a.local.id.clone(), false));
    c.hub.lock_fn = || false;
    a.command(Command::LockAllPeers);
    a.command(Command::LocalScreenLocked);
    timeout(Duration::from_secs(3), async {
        while a.hub.locks.results.values().any(|v| *v == Pending) {
            tokio::select! {r=a.step()=>r?,r=b.step()=>r?,r=c.step()=>r?}
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert_eq!(a.hub.locks.results[&b.local.id], Denied);
    assert_eq!(a.hub.locks.results[&c.local.id], Failed);
    assert!(b.hub.locks.pending.is_none());
    Ok(())
}
#[tokio::test]
async fn revocation_expiry_duplicates_and_previous_generation_are_rejected() -> Result<()> {
    let (mut a, mut b) = (device("Mac")?, device("Win")?);
    pair(&mut a, &mut b).await?;
    let id = a.local.id.clone();
    let msg = |b: &mut Node, m| b.hub.screen_message(id.clone(), m, &mut b.tasks);
    msg(&mut b, Message::Prepare(1));
    b.command(Command::SetRemoteLock(id.clone(), false));
    msg(&mut b, Message::Commit(1));
    assert!(b.hub.locks.pending.is_none());
    b.command(Command::SetRemoteLock(id.clone(), true));
    msg(&mut b, Message::Prepare(2));
    b.hub
        .live
        .get_mut(&id)
        .unwrap()
        .screen
        .prepared
        .as_mut()
        .unwrap()
        .1 -= Duration::from_secs(10);
    msg(&mut b, Message::Commit(2));
    assert!(b.hub.locks.pending.is_none());
    msg(&mut b, Message::Prepare(3));
    let old = b.hub.live[&id].generation;
    b.hub.handle(
        Event::Screen(id.clone(), old + 1, Message::Commit(3)),
        &b.local,
        &mut b.tasks,
    );
    assert!(b.hub.locks.pending.is_none());
    msg(&mut b, Message::Commit(3));
    assert!(b.hub.locks.pending.is_some());
    b.command(Command::LocalScreenLocked);
    b.command(Command::LocalScreenUnlocked);
    msg(&mut b, Message::Prepare(3));
    msg(&mut b, Message::Commit(3));
    assert!(b.hub.locks.pending.is_none());
    Ok(())
}
#[tokio::test]
async fn timeout_after_disconnect_and_legacy_are_never_success() -> Result<()> {
    let (mut a, mut b) = (device("Mac")?, device("Win")?);
    pair(&mut a, &mut b).await?;
    let id = b.local.id.clone();
    a.hub.lock_capability(&id, None, 42, &mut a.tasks);
    assert!(a.hub.locks.pending.is_none());
    a.command(Command::LockAllPeers);
    assert_eq!(a.hub.locks.results[&id], Legacy);
    assert_eq!(a.hub.live[&id].screen.legacy_out, 1);
    a.command(Command::LocalScreenLocked);
    a.command(Command::LocalScreenUnlocked);
    a.hub.lock_capability(&id, Some(true), 42, &mut a.tasks);
    a.command(Command::LockAllPeers);
    a.hub.live.remove(&id);
    a.hub.lock_timeout(a.hub.locks.batch, &mut a.tasks);
    assert_eq!(a.hub.locks.results[&id], Unconfirmed);
    assert_eq!(a.hub.locks.results[""], Unconfirmed);
    Ok(())
}

#[tokio::test]
async fn late_notification_does_not_rebroadcast_or_overwrite_timeout() -> Result<()> {
    let mut a = device("Mac")?;
    a.command(Command::SetSyncLock(true));
    a.command(Command::LockAllPeers);
    let batch = a.hub.locks.batch;
    a.hub
        .lock_timeout(a.hub.locks.pending.unwrap(), &mut a.tasks);
    a.command(Command::LocalScreenLocked);
    assert_eq!(a.hub.locks.batch, batch);
    assert_eq!(a.hub.locks.results[""], Unconfirmed);
    a.command(Command::LocalScreenUnlocked);
    a.command(Command::DismissLockResults);
    assert!(a.hub.locks.results.is_empty());
    a.command(Command::LocalScreenLocked);
    assert_ne!(a.hub.locks.batch, batch);
    Ok(())
}

#[tokio::test]
async fn reconnect_discards_pending_requests_and_old_confirmations() -> Result<()> {
    let (mut a, mut b) = (device("Mac")?, device("Win")?);
    pair(&mut a, &mut b).await?;
    let id = b.local.id.clone();
    a.command(Command::LockAllPeers);
    let batch = a.hub.locks.batch;
    a.command(Command::Disconnect);
    b.command(Command::Disconnect);
    // Reopen the saved pairing with new sockets and no in-flight control tasks.
    let mut new_a = Node::new("Mac", a.hub.vault.clone())?;
    let mut new_b = Node::new("Win", b.hub.vault.clone())?;
    new_a.hub.lock_fn = || true;
    new_b.hub.lock_fn = || true;
    new_a.hub.locks = std::mem::take(&mut a.hub.locks);
    new_a.open(&mut new_b, false).await?;
    tokio::try_join!(
        new_a.until(|h| !h.shares.is_empty()),
        new_b.until(|h| !h.shares.is_empty())
    )?;
    new_a.hub.screen_message(
        id.clone(),
        Message::Result(batch, Confirmed),
        &mut new_a.tasks,
    );
    assert_eq!(new_a.hub.locks.results[&id], Pending);
    assert!(new_b.hub.locks.pending.is_none());
    assert_eq!(new_a.hub.live[&id].screen.legacy_out, 0);
    Ok(())
}
