use super::*;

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
async fn paired_devices_auto_accept_incoming_files_by_default() -> Result<()> {
    use FileAction::*;
    use FilePhase::*;
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let downloads = tempfile::tempdir()?;
    b.hub.downloads = Some(downloads.path().into());
    let file = source.path().join("hello.txt");
    std::fs::write(&file, b"auto accepted payload")?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    assert!(!b.hub.vault.options.confirm_files.contains(&aid));
    a.command(Command::File(
        bid.clone(),
        Drop(vec![url::Url::from_file_path(&file).unwrap().to_string()]),
    ));
    // b receives OFFER and auto-accepts without manual Accept; a receives REPLY.
    b.step().await?;
    a.step().await?;
    let done = file_state(&b, &aid, Done).await?;
    assert_eq!(done.count, 1);
    assert_eq!(done.received.len(), 1);
    assert_eq!(std::fs::read(&done.received[0])?, b"auto accepted payload");
    Ok(())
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
    b.command(Command::SetConfirmFiles(aid.clone(), true));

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
    a.command(Command::SetKeyboard(false));
    b.step().await?;
    assert!(!b.hub.live[&aid].keyboard);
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
    b.command(Command::SetConfirmFiles(aid.clone(), true));
    // Disable clipboard sync so this test exercises the legacy eager direct-files path.
    a.command(Command::SetClipboard(bid.clone(), false));
    b.command(Command::SetClipboard(aid.clone(), false));
    // Drain the Layout + cancelled watch_files events triggered by SetClipboard(false).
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
    let offer = file_state(&b, &aid, FilePhase::Incoming).await?;
    assert!(std::fs::read_dir(dest.path())?.next().is_none());
    b.command(Command::File(aid.clone(), FileAction::Accept(offer.number)));
    a.step().await?;
    let dropped = file_state(&b, &aid, FilePhase::Done).await?;
    file_state(&a, &bid, FilePhase::Done).await?;
    assert_eq!(
        std::fs::read(dropped.folder.unwrap().join("测试.txt"))?,
        std::fs::read(&path)?
    );
    assert!(right.lock().unwrap().files.is_empty());
    // Exercise automatic acceptance for the other edge destinations.
    b.command(Command::SetConfirmFiles(aid.clone(), false));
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
        if policy == DropDestination::Application {
            // Switching away from default Continuous emits a Layout update to `a`.
            a.step().await?;
        }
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
    // Edge drag & drop remains active by default until explicitly disabled.
    assert!(stop.drop_zone().is_some());
    a.command(Command::SetEdgeDragDrop(false));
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
    b.command(Command::SetConfirmFiles(aid.clone(), true));
    a.hub.live.get_mut(&bid).unwrap().clip.board.simulated = Some(Default::default());
    b.hub.live.get_mut(&aid).unwrap().clip.board.simulated = Some(Default::default());
    // Continuous cross-screen drag is enabled by default via `edge_drag_drop`.
    assert!(a.hub.live[&bid].direct.continuous && b.hub.live[&aid].direct.continuous);
    a.command(Command::SetDirectFiles(bid.clone(), true));
    b.step().await?;
    b.command(Command::SetDirectFiles(aid.clone(), true));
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
async fn lazy_clipboard_transfers_zero_bytes_until_paste_demand() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let path = source.path().join("lazy-copy.txt");
    let payload = b"transferred only when user actually pastes";
    std::fs::write(&path, payload)?;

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
    a.hub.live.get_mut(&bid).unwrap().clip.board.simulated = Some(left.clone());
    // Re-sync watcher with the simulated board and drain the superseded watcher event.
    a.hub.live.get_mut(&bid).unwrap().direct.watch = false;
    a.hub.sync_direct(&mut a.tasks);
    tokio::time::sleep(Duration::from_millis(120)).await;
    while a.tasks.try_join_next().is_some() {}

    // Trigger a new copy on A.
    left.lock().unwrap().rev += 1;

    // Drive A and B until B registers the native lazy clipboard promise
    // without creating any File Drop Island / Transfer entry.
    let promise = timeout(Duration::from_secs(4), async {
        loop {
            if let Some(p) = clipboard::lazy::take_test_promise() {
                return p;
            }
            tokio::select! {
                _ = a.step() => {}
                _ = b.step() => {}
                _ = tokio::time::sleep(Duration::from_millis(20)) => {}
            }
        }
    })
    .await?;
    assert_eq!(promise.count(), 1);
    assert!(b.hub.files.is_empty());

    // Now simulate the user clicking Right-click -> Paste (or Ctrl+V / Cmd+V) on B.
    let mut mat = tokio::task::spawn_blocking(move || promise.materialize());
    let paths = timeout(Duration::from_secs(4), async {
        loop {
            tokio::select! {
                res = &mut mat => return Ok::<_, crate::Error>(res?),
                _ = a.step() => {}
                _ = b.step() => {}
            }
        }
    })
    .await??
    .expect("paste demand should materialize copied file");
    assert_eq!(paths.len(), 1);
    assert_eq!(std::fs::read(&paths[0])?, payload);
    Ok(())
}

#[tokio::test]
async fn review_remote_clipboard_off_no_offer() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    b.command(Command::SetClipboard(aid.clone(), false));
    timeout(Duration::from_secs(2), async {
        while a.hub.live[&bid].clip.remote != 0 {
            a.step().await?;
        }
        Ok::<_, crate::Error>(())
    })
    .await??;
    assert!(a.hub.live[&bid].direct.lazy_clip);
    assert!(a.hub.vault.options.clipboard.contains(&bid));
    a.hub.sync_direct(&mut a.tasks);
    assert!(
        !a.hub.live[&bid].direct.watch,
        "watching files after peer disabled clipboard"
    );
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn edge_folder_is_independent_of_legacy_copy_and_honors_confirmation() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let downloads = tempfile::tempdir()?;
    b.hub.downloads = Some(downloads.path().into());
    let path = source.path().join("test.txt");
    std::fs::write(&path, b"edge")?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    assert!(!a.hub.live[&bid].direct.enabled);
    b.command(Command::SetConfirmFiles(aid.clone(), true));
    b.command(Command::SetDropDestination(
        aid.clone(),
        DropDestination::Folder(folder.path().into()),
    ));
    a.step().await?;
    let n = a.hub.live[&bid].generation;
    let stop = a.hub.shares[&bid].stop.clone();
    let edge = if a.hub.vault.trusted[&bid].edge == Edge::Right {
        1919
    } else {
        0
    };
    stop.drag_point(Some((edge, 450)));
    let drop_file = || {
        Command::File(
            bid.clone(),
            FileAction::EdgeDrop(
                n,
                vec![url::Url::from_file_path(&path).unwrap().to_string()],
            ),
        )
    };
    a.command(drop_file());
    b.step().await?;
    let offer = file_state(&b, &aid, FilePhase::Incoming).await?;
    assert!(!folder.path().join("test.txt").exists());
    b.command(Command::File(aid.clone(), FileAction::Accept(offer.number)));
    a.step().await?;
    file_state(&b, &aid, FilePhase::Done).await?;
    file_state(&a, &bid, FilePhase::Done).await?;
    assert_eq!(std::fs::read(folder.path().join("test.txt"))?, b"edge");
    assert_eq!(std::fs::read_dir(downloads.path())?.count(), 0);
    b.command(Command::SetEdgeDragDrop(false));
    a.step().await?;
    a.command(drop_file());
    assert!(!a.hub.files[&bid].running());
    Ok(())
}

#[tokio::test]
async fn failed_manual_offer_retries_only_the_current_job_once() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let source = tempfile::tempdir()?;
    let downloads = tempfile::tempdir()?;
    b.hub.downloads = Some(downloads.path().into());
    let file = source.path().join("retry.txt");
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    a.command(Command::File(
        bid.clone(),
        FileAction::Send(vec![file.clone()]),
    ));
    let n = file_state(&a, &bid, FilePhase::Failed).await?.number;
    assert!(a.hub.snapshot(&a.local).transfers[&bid].retryable);
    std::fs::write(file, b"retry")?;
    let retry = |n| Command::File(bid.clone(), FileAction::Retry(n));
    a.command(retry(n + 1));
    a.hub.vault.options.all_paused = true;
    a.command(retry(n));
    assert_eq!(a.hub.files[&bid].status.borrow().number, n);
    a.hub.vault.options.all_paused = false;
    a.command(retry(n));
    a.command(retry(n));
    b.step().await?;
    a.step().await?;
    let done = file_state(&b, &aid, FilePhase::Done).await?;
    assert_eq!(std::fs::read(&done.received[0])?, b"retry");
    let sent = file_state(&a, &bid, FilePhase::Done).await?;
    assert!(a.hub.snapshot(&a.local).transfers[&bid].retryable);
    assert!(!b.hub.snapshot(&b.local).transfers[&aid].retryable);
    a.command(retry(sent.number));
    b.step().await?;
    a.step().await?;
    let again = file_state(&b, &aid, FilePhase::Done).await?;
    assert_ne!(again.number, done.number);
    assert_eq!(std::fs::read(&again.received[0])?, b"retry");
    Ok(())
}
