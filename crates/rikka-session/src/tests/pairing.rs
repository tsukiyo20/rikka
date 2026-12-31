use super::*;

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
#[ignore = "multicast on a private LAN"]
async fn mdns_pair_and_reconnect() -> Result<()> {
    let av = Vault::new()?;
    let bv = Vault::new()?;
    let a = Arc::new(Local::new("RikkaTestA".into(), av.key()?)?);
    let b = Arc::new(Local::new("RikkaTestB".into(), bv.key()?)?);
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
                .wait_for(|s| code(s, &b.id).is_some() || s.notice.is_some())
                .await?;
            code(&update, &b.id)
                .ok_or_else(|| format!("pairing failed before confirmation: {:?}", update.notice))?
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
        eprintln!("refreshing both browsers during an authenticated session");
        at.send(Command::Scan).await?;
        bt.send(Command::Scan).await?;
        tokio::time::sleep(Duration::from_secs(2)).await;
        assert_eq!(state(&ay.borrow(), &b.id), Some(State::Connected));
        assert_eq!(state(&by.borrow(), &a.id), Some(State::Connected));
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
                actor::Inbox::after_update(ar),
                Default::default(),
                &ax,
                |_| Ok(()),
                |_, _, _| false
            ),
            actor::run_actor(
                b.clone(),
                bv,
                br.into(),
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
    assert_eq!(wire::normalize_addr(client.conn.remote_address()), good);
    assert_eq!(
        client.source,
        Some(std::net::IpAddr::V4(std::net::Ipv4Addr::LOCALHOST))
    );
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
    let mut marker = tempfile::tempfile()?;
    marker.set_len(1)?;
    a.hub.protection.marker = Some(marker.try_clone()?);
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetDirectFiles(id.clone(), true));
    assert!(a.hub.vault.options.direct_files.is_none());
    a.command(Command::Forget(id.clone()));
    assert!(stop.is_stopped());
    assert!(!a.hub.live.contains_key(&id));
    assert!(!a.hub.vault.trusted.contains_key(&id));
    assert_eq!(a.hub.notice, Some(SessionNotice::UnpairNotSaved));
    assert!(safety::pending(&mut marker)?);
    a.command(Command::Scan);
    assert!(a.hub.snapshot(&a.local).permissions_unsaved);
    a.command(Command::RetryPermissions);
    assert!(a.hub.protection.dirty);
    a.hub.save = |v| {
        assert!(v.trusted.is_empty());
        Ok(())
    };
    a.command(Command::RetryPermissions);
    assert!(!a.hub.snapshot(&a.local).permissions_unsaved);
    assert!(!safety::pending(&mut marker)?);
    Ok(())
}

#[tokio::test]
async fn cached_endpoint_reconnects_without_mdns_and_clears_on_forget() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let (aid, bid) = (a.local.id.clone(), b.local.id.clone());

    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;

    // Both sides should have persisted each other's reachable endpoint and cert.
    assert!(a.hub.vault.options.last_endpoints.contains_key(&bid));
    assert!(b.hub.vault.options.last_endpoints.contains_key(&aid));

    // Disconnect and wipe mDNS discovery state on `b` (simulating `a` asleep / mDNS silent).
    a.command(Command::Disconnect);
    b.command(Command::Disconnect);
    b.hub.found.clear();
    b.hub.retry.clear();
    assert!(b.hub.cached_peer(&aid).is_some());

    // `b` dials `a` directly using only its cached endpoint, with zero mDNS entry.
    b.hub.dial(&b.local, aid.clone(), false, &mut b.tasks);
    let node = a.local.clone();
    a.tasks.spawn(async move {
        let incoming = node.ep.accept().await.unwrap().await.unwrap();
        Event::Inbound(Some(node.identify(incoming, None).await.unwrap()))
    });
    tokio::try_join!(
        b.until(|h| h
            .live
            .get(&aid)
            .is_some_and(|l| l.state == State::Connected)),
        a.until(|h| h
            .live
            .get(&bid)
            .is_some_and(|l| l.state == State::Connected)),
    )?;

    // Forgetting the peer removes the cached endpoint as well.
    b.command(Command::Forget(aid.clone()));
    assert!(!b.hub.vault.options.last_endpoints.contains_key(&aid));
    Ok(())
}

#[tokio::test]
async fn introduced_computers_pair_without_codes_and_forgetting_revokes_the_introduction()
-> Result<()> {
    let mut a = Node::new("Studio", Vault::new()?)?;
    let mut b = Node::new("Laptop", Vault::new()?)?;
    let mut c = Node::new("Windows", Vault::new()?)?;
    for peer in [&mut b, &mut c] {
        a.open(peer, true).await?;
        a.command(Command::Allow(peer.local.id.clone(), a.confirm().0));
        peer.command(Command::Allow(a.local.id.clone(), peer.confirm().0));
        tokio::try_join!(a.step(), peer.step())?;
        tokio::try_join!(a.step(), peer.step())?;
    }
    let (aid, bid, cid) = (a.local.id.clone(), b.local.id.clone(), c.local.id.clone());
    a.until(|h| h.live.values().all(|l| l.state == State::Connected))
        .await?;
    // Nothing is vouched until the user of the introducer says so.
    assert!(!b.hub.vouched(&cid) && !c.hub.vouched(&bid));
    a.command(Command::Introduce(bid.clone(), cid.clone()));
    assert!(a.hub.vault.options.introductions[&bid].contains(&cid));
    assert!(a.hub.vault.options.introductions[&cid].contains(&bid));
    // Both computers learn about it over their authenticated links to the introducer.
    tokio::try_join!(b.until(|h| h.vouched(&cid)), c.until(|h| h.vouched(&bid)),)?;
    // The lower ID is the only side that dials.
    assert_eq!(
        b.hub.introduced_dials(&bid, Instant::now()),
        Vec::<Id>::new()
    );
    let (lo, hi) = if bid < cid {
        (&mut b, &mut c)
    } else {
        (&mut c, &mut b)
    };
    let (lo_id, hi_id) = (lo.local.id.clone(), hi.local.id.clone());
    lo.hub.found.insert(hi_id.clone(), hi.peer()?);
    hi.hub.found.insert(lo_id.clone(), lo.peer()?);
    assert_eq!(
        lo.hub.introduced_dials(&lo_id, Instant::now()),
        vec![hi_id.clone()]
    );
    assert!(hi.hub.introduced_dials(&hi_id, Instant::now()).is_empty());
    lo.hub.dial(&lo.local, hi_id.clone(), true, &mut lo.tasks);
    let node = hi.local.clone();
    hi.tasks.spawn(async move {
        let incoming = node.ep.accept().await.unwrap().await.unwrap();
        Event::Inbound(Some(node.identify(incoming, None).await.unwrap()))
    });
    // No Allow command anywhere: the introduction replaces the confirmation code.
    tokio::try_join!(
        lo.until(|h| h
            .live
            .get(&hi_id)
            .is_some_and(|l| l.state == State::Connected)),
        hi.until(|h| h
            .live
            .get(&lo_id)
            .is_some_and(|l| l.state == State::Connected)),
    )?;
    assert!(lo.hub.vault.trusted.contains_key(&hi_id));
    assert!(hi.hub.vault.trusted.contains_key(&lo_id));
    // Forgetting the introducer's peer removes the symmetrical entries.
    a.command(Command::Forget(bid.clone()));
    assert!(!a.hub.vault.options.introductions.contains_key(&bid));
    assert!(!a.hub.vault.options.introductions.contains_key(&cid));
    let _ = aid;
    Ok(())
}

#[tokio::test]
async fn invalid_address_produces_a_localizable_notice() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    a.command(Command::ConnectAddress("bad host".into()));
    for lang in [
        LanguagePref::En,
        LanguagePref::Ja,
        LanguagePref::Ko,
        LanguagePref::ZhHant,
        LanguagePref::ZhHans,
    ] {
        a.command(Command::SetLanguage(lang));
        let state = a.hub.snapshot(&a.local);
        assert_eq!(state.language, lang);
        assert_eq!(state.notice, Some(SessionNotice::InvalidAddress));
    }
    a.command(Command::Scan);
    assert_eq!(a.hub.snapshot(&a.local).notice, None);
    Ok(())
}

#[tokio::test]
async fn retrying_language_change_clears_the_save_error() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetLanguage(LanguagePref::Ko));
    assert_eq!(
        a.hub.snapshot(&a.local).notice,
        Some(SessionNotice::LanguageNotSaved)
    );
    a.hub.save = |_| Ok(());
    a.command(Command::SetLanguage(LanguagePref::Ko));
    let state = a.hub.snapshot(&a.local);
    assert_eq!(state.language, LanguagePref::Ko);
    assert_eq!(state.notice, None);
    Ok(())
}

#[tokio::test]
async fn verbose_input_changes_only_after_successful_save() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetVerboseInput(true));
    let state = a.hub.snapshot(&a.local);
    assert_eq!(state.notice, Some(SessionNotice::DiagnosticsNotSaved));
    assert!(!state.verbose_input);
    assert!(!rikka_input::verbose_diagnostics());
    a.hub.save = |_| Ok(());
    for enabled in [true, false] {
        a.command(Command::SetVerboseInput(enabled));
        let state = a.hub.snapshot(&a.local);
        assert_eq!(state.notice, None);
        assert_eq!(state.verbose_input, enabled);
        assert_eq!(rikka_input::verbose_diagnostics(), enabled);
    }
    Ok(())
}

#[tokio::test]
async fn cli_requires_successful_opt_in_but_revokes_even_if_saving_fails() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    assert!(Command::SetCliEnabled(false).restricts());
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetCliEnabled(true));
    let state = a.hub.snapshot(&a.local);
    assert!(!state.cli_enabled);
    assert_eq!(state.notice, Some(SessionNotice::CliNotSaved));
    a.hub.save = |_| Ok(());
    a.command(Command::SetCliEnabled(true));
    assert!(a.hub.snapshot(&a.local).cli_enabled);
    let mut old = a.hub.vault.clone();
    let mut marker = tempfile::tempfile()?;
    a.hub.protection = safety::Protection::startup(&mut marker, &mut old)?;
    a.hub.save = |_| Err("disk full".into());
    a.command(Command::SetCliEnabled(false));
    let state = a.hub.snapshot(&a.local);
    assert!(!state.cli_enabled);
    assert_eq!(state.notice, Some(SessionNotice::CliNotSaved));
    assert!(state.permissions_unsaved);
    safety::Protection::startup(&mut marker, &mut old)?;
    assert!(!old.cli_enabled);
    Ok(())
}
