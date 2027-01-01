use super::*;

async fn connected(runner: ShareRunner) -> Result<(Node, Node)> {
    let mut a = Node::with_runner("Mac", Vault::new()?, runner)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(
        a.until(|h| !h.shares.is_empty()),
        b.until(|h| !h.shares.is_empty())
    )?;
    tokio::task::yield_now().await;
    Ok((a, b))
}
fn link(n: &Node) -> (usize, u64) {
    let active = n.hub.live.values().next().unwrap();
    assert_eq!(active.state, State::Connected);
    assert!(active.conn.close_reason().is_none());
    (active.conn.stable_id(), active.generation)
}
#[tokio::test]
async fn change_bounds_then_lose_and_restore_displays_on_same_link() -> Result<()> {
    let (mut a, mut b) = connected(mock_share).await?;
    let links = (link(&a), link(&b));
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let old_a = a.hub.shares[&bid].generation;
    let old_b = b.hub.shares[&aid].generation;
    let mut screens = a.hub.local_displays.clone();
    screens[0].name = "updated label".into();
    a.command(Command::ReportLocalDisplays(screens.clone()));
    assert_eq!(a.hub.shares[&bid].generation, old_a);
    screens[0].x = -1200;
    screens[0].width = 3120;
    a.command(Command::ReportLocalDisplays(screens.clone()));
    tokio::try_join!(
        a.until(|h| h.shares.get(&bid).is_some_and(|s| s.generation != old_a)),
        b.until(|h| h.shares.get(&aid).is_some_and(|s| s.generation != old_b))
    )?;
    assert_eq!(a.hub.shares[&bid].geometry.0, b.hub.shares[&aid].geometry.1);
    assert_eq!(links, (link(&a), link(&b)));
    a.command(Command::ReportLocalDisplays(vec![]));
    b.until(|h| h.shares.is_empty()).await?;
    assert!(a.hub.shares.is_empty());
    assert_eq!(links, (link(&a), link(&b)));
    a.command(Command::ReportLocalDisplays(screens));
    b.until(|h| !h.shares.is_empty()).await?;
    tokio::task::yield_now().await;
    assert_eq!(links, (link(&a), link(&b)));
    for node in [&a, &b] {
        assert!(matches!(
            node.hub.snapshot(&node.local).share_state,
            ShareState::Active(_)
        ));
    }
    Ok(())
}

#[tokio::test]
async fn input_recovers_without_scanning_or_reconnecting() -> Result<()> {
    let (mut a, mut b) = connected(failing_share).await?;
    let links = (link(&a), link(&b));
    a.step().await?;
    assert!(matches!(
        a.hub.snapshot(&a.local).share_state,
        ShareState::Unavailable(InputFailure::Worker)
    ));
    b.until(|h| h.shares.is_empty()).await?;
    a.hub.run_share = mock_share;
    tokio::try_join!(
        a.until(|h| !h.shares.is_empty()),
        b.until(|h| !h.shares.is_empty())
    )?;
    tokio::task::yield_now().await;
    a.hub.observe_ready();
    assert_eq!(links, (link(&a), link(&b)));
    assert!(matches!(
        a.hub.snapshot(&a.local).share_state,
        ShareState::Active(_)
    ));
    assert_eq!(
        a.hub.incidents.recent.back().unwrap().1,
        SessionIncident::Restored
    );
    Ok(())
}

#[tokio::test]
async fn stale_retry_cannot_override_pause_or_replace_new_input() -> Result<()> {
    let (mut a, b) = connected(failing_share).await?;
    let id = b.local.id.clone();
    let n = a.hub.shares[&id].generation;
    a.step().await?;
    a.hub.run_share = mock_share;
    a.command(Command::SetShareEnabled(false));
    a.hub
        .handle(Event::RetryShare(id.clone(), n), &a.local, &mut a.tasks);
    assert!(a.hub.shares.is_empty());
    a.command(Command::SetShareEnabled(true));
    let current = a.hub.shares[&id].generation;
    a.command(Command::RetryInput);
    a.hub.handle(
        Event::ShareEnded(id.clone(), n, InputFailure::Ended),
        &a.local,
        &mut a.tasks,
    );
    assert_eq!(current, a.hub.shares[&id].generation);
    Ok(())
}

#[tokio::test]
async fn transient_hotplug_is_cancelled_and_stable_change_is_published() -> Result<()> {
    let a = Node::new("Mac", Vault::new()?)?;
    let one = a.hub.local_displays.clone();
    let mut pair = one.clone();
    pair.push(DisplayInfo {
        id: "second".into(),
        x: 1920,
        primary: false,
        ..one[0].clone()
    });
    let mut pending = hotplug::Hotplug::default();
    let report = Command::ReportLocalDisplays;
    assert!(pending.filter(report(pair.clone())).is_some());
    assert!(pending.filter(report(one.clone())).is_none());
    assert!(pending.filter(report(pair)).is_none());
    assert!(
        timeout(Duration::from_millis(1550), pending.settled())
            .await
            .is_err()
    );
    assert!(pending.filter(report(one.clone())).is_none());
    assert!(
        matches!(timeout(Duration::from_secs(2),pending.settled()).await?,Command::ReportLocalDisplays(v) if v==one)
    );
    Ok(())
}

#[tokio::test]
async fn temporary_layout_save_failure_recovers_without_replaying_control() -> Result<()> {
    let (mut a, mut b) = connected(mock_share).await?;
    let links = (link(&a), link(&b));
    let aid = a.local.id.clone();
    b.hub.save = |_| Err("disk full".into());
    let mut screens = a.hub.local_displays.clone();
    screens[0].width = 2000;
    a.command(Command::ReportLocalDisplays(screens));
    b.until(|h| h.live[&aid].pending_layout.is_some()).await?;
    assert!(b.hub.shares.is_empty());
    b.hub.save = |_| Ok(());
    b.hub.retry_layouts(&b.local, &mut b.tasks);
    assert!(b.hub.live[&aid].pending_layout.is_none());
    assert_eq!(b.hub.vault.trusted[&aid].displays[0].width, 2000);
    assert!(b.hub.shares.contains_key(&aid));
    assert_eq!(links, (link(&a), link(&b)));
    Ok(())
}

#[tokio::test]
async fn topology_burst_keeps_link_and_delivers_latest_bounds() -> Result<()> {
    let (mut a, mut b) = connected(mock_share).await?;
    let links = (link(&a), link(&b));
    let mut screens = a.hub.local_displays.clone();
    for i in 1..=40 {
        screens[0].width = 1920 + i;
        a.command(Command::ReportLocalDisplays(screens.clone()));
    }
    assert!(a.hub.live[&b.local.id].announce_pending);
    let aid = &a.local.id;
    b.until(|h| h.vault.trusted[aid].displays[0].width >= 1936)
        .await?;
    a.hub.retry_layouts(&a.local, &mut a.tasks);
    b.until(|h| h.vault.trusted[aid].displays[0].width == 1960)
        .await?;
    assert_eq!(links, (link(&a), link(&b)));
    Ok(())
}

#[tokio::test]
async fn worker_failure_is_isolated_from_other_peers() -> Result<()> {
    fn crash(_: quinn::Connection, _: bool, _: ShareConfig, _: StopHandle) -> ShareFuture {
        Box::pin(async { panic!("simulated input worker panic") })
    }
    let (mut a, b) = connected(mock_share).await?;
    let healthy = &b.local.id;
    let original = a.hub.shares[healthy].generation;
    let mut c = Node::new("Third", Vault::new()?)?;
    let peer = c.local.id.clone();
    a.hub.run_share = crash;
    a.open(&mut c, true).await?;
    a.command(Command::Allow(peer.clone(), a.confirm().0));
    c.command(Command::Allow(a.local.id.clone(), c.confirm().0));
    tokio::try_join!(
        a.until(|h| h.shares.contains_key(&peer)),
        c.until(|h| !h.shares.is_empty())
    )?;
    let result = timeout(Duration::from_secs(2), a.tasks.join_next())
        .await?
        .unwrap();
    let Err(err) = result else {
        panic!("expected worker failure")
    };
    let event = a.hub.failed_worker(err.id()).unwrap();
    a.hub.handle(event, &a.local, &mut a.tasks);
    assert!(a.hub.failed_worker(err.id()).is_none());
    assert_eq!(
        a.hub.live[&peer].recovery.failure,
        Some(InputFailure::Worker)
    );
    assert_eq!(a.hub.shares[healthy].generation, original);
    a.hub.run_share = mock_share;
    a.until(|h| h.shares.contains_key(&peer)).await?;
    assert_eq!(a.hub.shares[healthy].generation, original);
    Ok(())
}

fn stalled_share(_: quinn::Connection, _: bool, _: ShareConfig, stop: StopHandle) -> ShareFuture {
    Box::pin(async move {
        stop.cancelled().await;
        Ok(())
    })
}

#[tokio::test]
async fn stalled_start_retries_only_after_cleanup_on_the_same_connection() -> Result<()> {
    let (mut a, mut b) = connected(stalled_share).await?;
    let id = &b.local.id.clone();
    let links = (link(&a), link(&b));
    let old = &a.hub.shares[id];
    let generation = old.generation;
    let deadline = old.started + Duration::from_secs(16);
    a.hub
        .cancel_stalled_inputs(deadline - Duration::from_millis(1));
    assert!(!old.stop.is_stopped());
    a.hub.cancel_stalled_inputs(deadline);
    assert!(old.stop.is_stopped());
    assert_eq!(a.hub.shares[id].generation, generation);
    a.hub.run_share = mock_share;
    a.until(|h| !h.shares.contains_key(id)).await?;
    b.until(|h| h.shares.is_empty()).await?;
    tokio::try_join!(
        a.until(|h| h.shares.contains_key(id)),
        b.until(|h| !h.shares.is_empty())
    )?;
    tokio::task::yield_now().await;
    assert_ne!(a.hub.shares[id].generation, generation);
    a.hub
        .cancel_stalled_inputs(deadline + Duration::from_secs(600));
    assert!(!a.hub.shares[id].stop.is_stopped());
    assert_eq!(links, (link(&a), link(&b)));
    Ok(())
}

#[tokio::test]
async fn edge_preference_updates_without_restarting_hooks() -> Result<()> {
    use std::sync::atomic::Ordering;
    let (mut a, b) = connected(mock_share).await?;
    let id = &b.local.id;
    let old = &a.hub.shares[id];
    let generation = old.generation;
    let mode = old.stop.edge_delay_ms.clone();
    assert_eq!(mode.load(Ordering::Acquire), 0);
    a.command(Command::SetEdgeDoubleBump);
    assert_eq!(mode.load(Ordering::Acquire), StopHandle::DOUBLE_BUMP);
    let mut prefs = serde_json::to_value(&a.hub.vault.options)?;
    assert!(serde_json::from_value::<Options>(prefs.clone())?.edge_double_bump);
    prefs.as_object_mut().unwrap().remove("edge_double_bump");
    assert!(!serde_json::from_value::<Options>(prefs)?.edge_double_bump);
    a.command(Command::SetEdgeDelayMs(200));
    assert_eq!(mode.load(Ordering::Acquire), 200);
    assert_eq!(a.hub.shares[id].generation, generation);
    Ok(())
}

#[tokio::test]
async fn rescan_is_bounded_and_only_for_unresolved_trusted_losses() -> Result<()> {
    let (mut a, b) = connected(mock_share).await?;
    let id = &b.local.id;
    let mut d = discovery::Discovery::default();
    let t = Instant::now();
    let due = t + Duration::from_secs(6);
    d.link_lost(id, Disconnect::Timeout, t);
    assert!(!d.needs_rescan(&a.hub, due)); // reconnected
    a.hub.live.remove(id);
    d.link_lost(id, Disconnect::Peer, t);
    assert!(!d.needs_rescan(&a.hub, due));
    d.link_lost(id, Disconnect::Transport, t);
    assert!(!d.needs_rescan(&a.hub, t));
    assert!(d.needs_rescan(&a.hub, due));
    d.link_lost(id, Disconnect::Timeout, due);
    assert!(!d.needs_rescan(&a.hub, due + Duration::from_secs(10)));
    a.hub.vault.options.all_paused = true;
    assert!(!d.needs_rescan(&a.hub, due + Duration::from_secs(61)));
    a.hub.vault.options.all_paused = false;
    assert!(!d.needs_rescan(&a.hub, due + Duration::from_secs(62)));
    d.link_lost(id, Disconnect::Transport, t);
    a.hub.vault.trusted.remove(id);
    assert!(!d.needs_rescan(&a.hub, due + Duration::from_secs(70)));
    Ok(())
}
