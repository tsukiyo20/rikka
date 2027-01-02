use super::*;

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
    a.command(Command::ActivatePreset("Studio".into()));
    assert_eq!(a.hub.notice, Some(SessionNotice::CheckInputs));
    assert!(!a.hub.snapshot(&a.local).local_displays[0].hidden);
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
    assert_eq!(a.hub.notice, Some(SessionNotice::SetupChanged));
    assert!(a.hub.vault.panels[&peer].links.is_empty());
    a.command(Command::Forget(peer));
    assert!(a.hub.vault.presets.is_empty());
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
    assert_eq!(node.hub.notice, Some(SessionNotice::ShortcutUnavailable));
    node.command(Command::BindPreset("Split".into(), 10));
    assert_eq!(node.hub.notice, Some(SessionNotice::ShortcutUnavailable));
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
        action: RuleAction::Preset,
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

#[tokio::test]
async fn ordinary_peers_share_positions_edges_and_offline_edits() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Windows", Vault::new()?)?;
    let (aid, bid) = (a.local.id.clone(), b.local.id.clone());
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;
    a.command(Command::SetPeerPosition(
        bid.clone(),
        1920,
        -84,
        Edge::Right,
    ));
    b.until(|h| h.vault.trusted[&aid].pos == Some((-1920, 84)))
        .await?;
    assert!(b.hub.vault.panels[&aid].links.is_empty());
    assert_eq!(b.hub.snapshot(&b.local).positions()[&aid], (-1920, 84));
    b.command(Command::SetPeerEdge(aid.clone(), Edge::Top));
    a.until(|h| h.vault.trusted[&bid].edge == Edge::Bottom)
        .await?;
    assert_eq!(a.hub.vault.trusted[&bid].pos, None);
    let saved = (a.hub.vault.clone(), b.hub.vault.clone());
    drop((a, b));
    let mut a = Node::new("Mac", saved.0)?;
    let mut b = Node::new("Windows", saved.1)?;
    a.command(Command::SetPeerPosition(
        bid.clone(),
        20,
        1080,
        Edge::Bottom,
    ));
    a.open(&mut b, false).await?;
    tokio::try_join!(a.step(), b.step())?;
    b.until(|h| h.vault.trusted[&aid].pos == Some((-20, -1080)))
        .await?;
    b.command(Command::ResetLayout);
    let token = b.hub.snapshot(&b.local).layout_undo.unwrap();
    a.until(|h| h.vault.trusted[&bid].pos.is_none()).await?;
    b.command(Command::UndoLayout(token));
    a.until(|h| h.vault.trusted[&bid].pos == Some((20, 1080)))
        .await?;
    assert!(b.hub.snapshot(&b.local).layout_undo.is_none());
    b.command(Command::SetPeerHidden(aid.clone(), true));
    b.command(Command::UndoLayout(token));
    assert!(b.hub.vault.trusted[&aid].hidden);
    let latest = b.hub.snapshot(&b.local).layout_undo.unwrap();
    b.command(Command::UndoLayout(latest));
    assert!(!b.hub.vault.trusted[&aid].hidden);
    Ok(())
}

#[tokio::test]
async fn selected_workspace_persists_pins_and_local_edits() -> Result<()> {
    let mut a = Node::new("Desk", Vault::new()?)?;
    let mut side = a.hub.local_displays[0].clone();
    side.id = "Side".into();
    side.primary = false;
    side.x = 1920;
    let screens = vec![a.hub.local_displays[0].clone(), side];
    a.command(Command::ReportLocalDisplays(screens.clone()));
    for name in ["One", "Two", "Three", "Four"] {
        a.command(Command::SavePreset(name.into()));
    }
    assert_eq!(a.hub.snapshot(&a.local).pinned.len(), 3);
    a.command(Command::PinPreset("Four".into(), true));
    assert_eq!(a.hub.notice, Some(SessionNotice::PinLimit));
    a.command(Command::PinPreset("One".into(), false));
    a.command(Command::PinPreset("Four".into(), true));
    a.command(Command::RenamePreset("Four".into(), "Office".into()));
    a.command(Command::SetDisplayHidden {
        peer_id: None,
        display_id: "Desk".into(),
        hidden: true,
    });
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("workspace.db");
    store::save_to_path(&path, &a.hub.vault)?;
    let mut b = Node::new("Desk", store::load_from_path(&path)?)?;
    b.command(Command::ReportLocalDisplays(screens));
    let state = b.hub.snapshot(&b.local);
    assert_eq!(state.current_preset.as_deref(), Some("Office"));
    assert!(state.pinned.iter().any(|n| n == "Office"));
    b.command(Command::ActivatePreset("One".into()));
    assert!(!b.hub.snapshot(&b.local).local_displays[0].hidden);
    b.command(Command::ActivatePreset("Office".into()));
    assert!(b.hub.snapshot(&b.local).local_displays[0].hidden);
    b.command(Command::DeletePreset("Office".into()));
    assert!(b.hub.snapshot(&b.local).current_preset.is_none());
    Ok(())
}

#[test]
fn third_computer_is_placed_from_a_siblings_explicit_arrangement() {
    let display = |id: &str, w, h| DisplayInfo {
        probe: Default::default(),
        id: id.into(),
        name: id.into(),
        x: 0,
        y: 0,
        width: w,
        height: h,
        scale: 1.,
        primary: true,
        hidden: false,
    };
    let device = |id: &str, pos: Option<(i32, i32)>, d: DisplayInfo| Device {
        rtt_ms: None,
        jitter_ms: 0,
        effective_hz: 0,
        sharing: false,
        controlling: false,
        id: id.into(),
        name: id.into(),
        os: "macos".into(),
        app_version: None,
        edge: Edge::Right,
        pos,
        hidden: false,
        displays: vec![d],
        trusted: true,
        state: State::Connected,
    };
    let mut s = Snapshot {
        local_displays: vec![display("studio", 1920, 1080)],
        devices: vec![
            device("mbp", Some((-1512, 0)), display("mbp", 1512, 982)),
            device("win", None, display("win", 3840, 2160)),
        ],
        ..Snapshot::default()
    };
    // Without a hint the third computer is auto placed.
    let auto = s.positions()["win"];
    // The MacBook says: Windows sits 3840 px to my left.
    s.neighbors
        .insert("mbp".into(), BTreeMap::from([("win".into(), (-3840, 0))]));
    let hinted = s.positions();
    assert_eq!(hinted["mbp"], (-1512, 0));
    assert_eq!(hinted["win"], (-1512 - 3840, 0));
    assert_ne!(hinted["win"], auto);
    // An explicit local placement always wins over a sibling's hint.
    s.devices[1].pos = Some((1920, 0));
    assert_eq!(s.positions()["win"], (1920, 0));
}

#[tokio::test]
async fn hidden_display_guard_stays_enabled_with_multiple_connected_peers() -> Result<()> {
    let mut a = Node::new("Studio", Vault::new()?)?;
    let mut b = Node::new("Windows", Vault::new()?)?;
    let mut c = Node::new("MacBook", Vault::new()?)?;
    let id_a = a.local.id.clone();
    let id_b = b.local.id.clone();
    let id_c = c.local.id.clone();

    a.open(&mut b, true).await?;
    a.command(Command::Allow(id_b.clone(), a.confirm().0));
    b.command(Command::Allow(id_a.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;

    a.open(&mut c, true).await?;
    a.command(Command::Allow(id_c.clone(), a.confirm().0));
    c.command(Command::Allow(id_a.clone(), c.confirm().0));
    tokio::try_join!(a.step(), c.step())?;
    tokio::try_join!(a.step(), c.step())?;

    a.until(|h| h.shares.contains_key(&id_b) && h.shares.contains_key(&id_c))
        .await?;
    for id in [&id_b, &id_c] {
        let routes = a.hub.shares[id]
            .stop
            .routes
            .read()
            .unwrap()
            .clone()
            .unwrap();
        assert!(routes.guard, "guard must remain active with 2+ peers");
    }
    Ok(())
}
