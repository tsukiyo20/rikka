use super::*;

#[tokio::test]
async fn paired_clipboards_skip_existing_data_sync_once_and_revoke() -> Result<()> {
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    a.command(Command::SetAutoClipboard(false));
    b.command(Command::SetAutoClipboard(false));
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
async fn pairing_enables_clipboard_by_default_and_respects_opt_out() -> Result<()> {
    let defaults = Options::default();
    assert!(defaults.corners);
    assert!(defaults.auto_clipboard);

    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    b.command(Command::SetAutoClipboard(false));
    a.open(&mut b, true).await?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    for _ in 0..2 {
        tokio::try_join!(a.step(), b.step())?;
    }
    assert!(a.hub.vault.options.clipboard.contains(&bid));
    assert!(!b.hub.vault.options.clipboard.contains(&aid));
    Ok(())
}

#[tokio::test]
async fn local_first_mode_isolates_remote_clipboard_until_pulled_and_clears_on_revoke() -> Result<()>
{
    let mut a = Node::new("A", Vault::new()?)?;
    let mut b = Node::new("B", Vault::new()?)?;
    a.command(Command::SetAutoClipboard(false));
    b.command(Command::SetAutoClipboard(false));
    b.command(Command::SetClipboardMode(ClipboardMode::LocalFirst));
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
    a.command(Command::SetClipboard(bid.clone(), true));
    b.step().await?;
    b.command(Command::SetClipboard(aid.clone(), true));
    a.step().await?;
    timeout(Duration::from_secs(3), async {
        while !a.hub.live[&bid].clip.ready() || !b.hub.live[&aid].clip.ready() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await?;

    // B already has local text copied.
    {
        let mut r = right.lock().unwrap();
        r.rev = 1;
        r.imported = false;
        r.bytes = vec![0];
        serde_json::to_writer(&mut r.bytes, &serde_json::json!({"text": "local-keep"})).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(200)).await;

    // A copies rich text; B must cache it without overwriting its local OS clipboard.
    {
        let mut l = left.lock().unwrap();
        l.rev += 1;
        l.imported = false;
        l.bytes = vec![0];
        serde_json::to_writer(
            &mut l.bytes,
            &serde_json::json!({"text": "remote-secret", "html": "<b>remote-secret</b>"}),
        )
        .unwrap();
    }
    timeout(Duration::from_secs(3), async {
        while !b.hub.snapshot(&b.local).remote_clips.contains_key(&aid) {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await?;

    let preview = b
        .hub
        .snapshot(&b.local)
        .remote_clips
        .get(&aid)
        .unwrap()
        .clone();
    assert_eq!(preview.kind, RemoteClipKind::RichText);
    assert_eq!(preview.preview, "remote-secret");
    // B's local clipboard remained untouched.
    assert_eq!(right.lock().unwrap().rev, 1);

    // Pull on demand as plain text (stripping HTML).
    b.command(Command::ApplyRemoteClipboard {
        peer: Some(aid.clone()),
        plain_text: true,
        as_file: false,
    });
    timeout(Duration::from_secs(3), async {
        while right.lock().unwrap().rev < 2 {
            tokio::time::sleep(Duration::from_millis(15)).await;
        }
    })
    .await?;
    let pulled = right.lock().unwrap().bytes.clone();
    let parsed: serde_json::Value = serde_json::from_slice(&pulled[1..])?;
    assert_eq!(parsed["text"], "remote-secret");
    assert!(parsed["html"].is_null());

    // Revoking clipboard clears the cached remote preview immediately.
    b.command(Command::SetClipboard(aid.clone(), false));
    assert!(!b.hub.snapshot(&b.local).remote_clips.contains_key(&aid));
    Ok(())
}
