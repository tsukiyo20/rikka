use super::*;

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
        lazy_clip: false,
        edge_drop: None,
        continuous: false,
        drag: false,
        files: true,
        ddc: Default::default(),
        game: false,
        clipboard: 0,
        blocks_input: false,
        handoff: true,
        extended_keys: true,
        extended_mouse: true,
        extended_gestures: true,
        audio_want: false,
        audio_allow: false,
        audio_supported: false,
        audio_opus: false,
        audio_lossless: false,
        audio_mode_rev: 0,
        audio_sink: None,
        audio_sink_rev: 0,
        audio_routes: Default::default(),
        audio_routes_rev: 0,
        key_remap_profiles: Default::default(),
        wallpapers: false,
        relay: false,
        app_version: String::new(),
        neighbors: Default::default(),
        keyboard: false,
        plan: Default::default(),
        introduced: Default::default(),
        lock_epoch: 0,
        remote_lock: None,
        auto_game: false,
        locate_epoch: 0,
        enabled: true,
        displays: vec![d.clone()],
    };
    assert!(layout.valid());
    layout.neighbors.insert("win".into(), (-3840, 0));
    assert!(layout.valid());
    layout.neighbors.insert("far".into(), (i32::MAX, 0));
    assert!(!layout.valid());
    layout.neighbors.clear();
    // An older peer that never sends neighbors stays compatible.
    let mut wire = serde_json::to_value(&layout).unwrap();
    wire.as_object_mut().unwrap().remove("neighbors");
    assert!(
        serde_json::from_value::<Layout>(wire)
            .unwrap()
            .neighbors
            .is_empty()
    );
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
            vendor: Some("TCL".into()),
            mm: Some((390, 700)),
            rotation: Some(0),
            input: InputStatus::Source(17),
            ..Default::default()
        },
    )]));
    let panel = &a.hub.local_displays[1];
    assert_eq!(panel.name, "TCL R32U81");
    let mut copy: DisplayInfo = serde_json::from_slice(&serde_json::to_vec(panel)?)?;
    assert_eq!(copy.name, panel.name);
    assert_eq!(copy.oriented_mm(), Some((700, 390)));
    std::mem::swap(&mut copy.width, &mut copy.height);
    assert_eq!(copy.oriented_mm(), Some((390, 700)));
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
        local_fingerprint: None,
        remote_fingerprint: None,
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
            local_fingerprint: None,
            remote_fingerprint: None,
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
        Event::Layout(id.clone(), generation, Box::new(layout)),
        &a.local,
        &mut a.tasks,
    );
    assert_eq!(a.hub.notice, Some(SessionNotice::PortConflict));
    assert!(!a.hub.vault.panels.contains_key(&id));
    assert!(!stop.can_send());
    Ok(())
}

#[tokio::test]
async fn shared_input_evidence_excludes_only_live_duplicates_and_preserves_the_seam() -> Result<()>
{
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let key = Some("e".repeat(64));
    let mut shared = a.hub.local_displays[0].clone();
    shared.id = "shared".into();
    shared.x = -1920;
    shared.primary = false;
    shared.probe.fingerprint = key.clone();
    shared.probe.input = InputStatus::NoReply;
    a.hub.local_displays.push(shared.clone());
    b.hub.local_displays[0].probe.fingerprint = key;
    b.hub.local_displays[0].probe.input = InputStatus::Source(15);
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), a.confirm().0));
    b.command(Command::Allow(aid.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;
    a.command(Command::SetPeerPosition(bid.clone(), 3840, 0, Edge::Right));
    let local = a.local.clone();
    a.until(|h| h.snapshot(&local).inferred_inputs.contains_key("shared"))
        .await?;
    b.until(|h| {
        h.vault.trusted[&aid].displays.iter().any(|d| d.hidden)
            && h.vault.trusted[&aid].pos == Some((-3840, 0))
    })
    .await?;
    let sa = a.hub.snapshot(&a.local);
    let sb = b.hub.snapshot(&b.local);
    assert_eq!(sa.inferred_inputs["shared"], bid);
    assert_eq!(sa.positions()[&bid], (1920, 0));
    assert_eq!(sb.positions()[&aid], (-1920, 0));
    assert_eq!(
        sa.routes(&sa.devices[0], sa.positions()[&bid])
            .unwrap()
            .excluded
            .len(),
        1
    );
    assert!(a.hub.vault.local_hidden_displays.is_empty());
    assert_eq!(a.hub.vault.trusted[&bid].pos, Some((3840, 0)));

    // A stale last-known source, an ambiguous serial or a lone panel is insufficient.
    a.hub.live.get_mut(&bid).unwrap().received_displays = false;
    assert!(!a.hub.snapshot(&a.local).local_displays[1].hidden);
    a.hub.live.get_mut(&bid).unwrap().received_displays = true;
    a.hub.local_displays[0].probe.fingerprint = shared.probe.fingerprint.clone();
    assert!(a.hub.snapshot(&a.local).inferred_inputs.is_empty());
    a.hub.local_displays[0].probe.fingerprint = None;
    let main = a.hub.local_displays.remove(0);
    assert!(!a.hub.snapshot(&a.local).local_displays[0].hidden);
    a.hub.local_displays.insert(0, main);

    shared.probe.input = InputStatus::Source(17);
    a.command(Command::ProbeResults(vec![(
        "shared".into(),
        shared.probe.clone(),
    )]));
    assert!(a.hub.snapshot(&a.local).inferred_inputs.is_empty());
    assert_eq!(a.hub.snapshot(&a.local).positions()[&bid], (3840, 0));
    shared.probe.input = InputStatus::NoReply;
    a.command(Command::ProbeResults(vec![("shared".into(), shared.probe)]));
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "shared".into(),
        target: Some(("Win".into(), false)),
    });
    let explicit = a.hub.snapshot(&a.local);
    assert!(explicit.inferred_inputs.is_empty());
    assert!(!explicit.local_displays[1].hidden);

    a.hub.live.remove(&bid);
    a.hub.vault.panels.get_mut(&bid).unwrap().links[0].wiring = Wiring {
        here: Some(17),
        there: Some(15),
    };
    for (input, hidden) in [
        (InputStatus::Source(15), true),
        (InputStatus::Source(18), true),
        (InputStatus::Source(17), false),
        (InputStatus::NoReply, false),
        (InputStatus::Source(0), false),
    ] {
        a.hub.local_displays[1].probe.input = input;
        let snap = a.hub.snapshot(&a.local);
        assert_eq!(snap.local_displays[1].hidden, hidden);
        assert!(!snap.panels[&bid].links[0].on_peer);
    }
    a.hub.local_displays.remove(0);
    a.hub.local_displays[0].probe.input = InputStatus::Source(15);
    assert!(!a.hub.snapshot(&a.local).local_displays[0].hidden);
    Ok(())
}

#[tokio::test]
async fn configure_panel_replaces_stale_local_display_link_for_same_remote() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let remote_id = b.hub.local_displays[0].id.clone();
    let new_local_id = a.hub.local_displays[0].id.clone();
    // Simulate a stale PanelLink referencing an old local display ID that no longer exists.
    a.hub.vault.panels.insert(
        bid.clone(),
        PanelPlan {
            version: (1, true),
            placement: None,
            links: vec![PanelLink {
                local: "stale-mac-id".into(),
                remote: remote_id.clone(),
                on_peer: false,
                elsewhere: false,
                wiring: Wiring {
                    here: Some(16),
                    there: Some(15),
                },
                local_fingerprint: None,
                remote_fingerprint: None,
            }],
        },
    );

    // Rebinding the new local display to the same remote must succeed atomically.
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: new_local_id.clone(),
        target: Some((remote_id.clone(), false)),
    });
    assert!(a.hub.notice.is_none());
    let links = &a.hub.vault.panels[&bid].links;
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].local, new_local_id);
    assert_eq!(links[0].remote, remote_id);
    Ok(())
}

#[tokio::test]
async fn edid_fingerprint_auto_migrates_panel_link_and_ddc_grant_when_display_id_changes()
-> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let fp = "a".repeat(64);
    let old_id = a.hub.local_displays[0].id.clone();
    let remote_id = b.hub.local_displays[0].id.clone();
    a.command(Command::ProbeResults(vec![(
        old_id.clone(),
        Probe {
            fingerprint: Some(fp.clone()),
            input: InputStatus::Source(16),
            ..Default::default()
        },
    )]));
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: old_id.clone(),
        target: Some((remote_id.clone(), false)),
    });
    let wiring = Wiring {
        here: Some(16),
        there: Some(15),
    };
    let expected = a.hub.vault.panels[&bid].clone();
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected,
        edit: PanelEdit::Wiring(old_id.clone(), wiring),
    });
    a.hub
        .vault
        .options
        .ddc_grants
        .entry(bid.clone())
        .or_default()
        .insert(old_id.clone(), (remote_id.clone(), wiring));

    // Simulate the OS reassigning the display ID after an input switch.
    let mut moved = a.hub.local_displays[0].clone();
    moved.id = "DisplayId(99)".into();
    moved.probe = Probe::default();
    a.hub.local_displays = vec![moved];
    a.command(Command::ProbeResults(vec![(
        "DisplayId(99)".into(),
        Probe {
            fingerprint: Some(fp),
            input: InputStatus::Source(16),
            ..Default::default()
        },
    )]));

    let links = &a.hub.vault.panels[&bid].links;
    assert_eq!(links.len(), 1);
    assert_eq!(links[0].local, "DisplayId(99)");
    assert_eq!(links[0].wiring, wiring);
    assert!(
        a.hub
            .vault
            .options
            .ddc_grants
            .get(&bid)
            .is_some_and(|m| m.contains_key("DisplayId(99)") && !m.contains_key(&old_id))
    );
    Ok(())
}

#[tokio::test]
async fn live_ddc_reading_reconciles_on_peer_owner_when_monitor_switched_to_local() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let local_id = a.hub.local_displays[0].id.clone();
    let remote_id = b.hub.local_displays[0].id.clone();
    // Link with stale `on_peer = true` (thinking Windows owns the TCL display).
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: local_id.clone(),
        target: Some((remote_id, true)),
    });
    let expected = a.hub.vault.panels[&bid].clone();
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected,
        edit: PanelEdit::Wiring(
            local_id.clone(),
            Wiring {
                here: Some(16),
                there: Some(15),
            },
        ),
    });
    assert!(a.hub.vault.panels[&bid].links[0].on_peer);

    // Live DDC probe on Mac reports Source(16) == wiring.here -> must reconcile to local!
    a.command(Command::ProbeResults(vec![(
        local_id,
        Probe {
            input: InputStatus::Source(16),
            ..Default::default()
        },
    )]));
    assert!(!a.hub.vault.panels[&bid].links[0].on_peer);
    Ok(())
}

#[tokio::test]
async fn remote_live_ddc_reading_reconciles_on_peer_owner_when_local_is_no_reply() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    // Mac has two displays (MSI + shared TCL); Windows only has shared TCL.
    let mut tcl = a.hub.local_displays[0].clone();
    tcl.id = "MacTCL".into();
    tcl.name = "TCL R32U81".into();
    tcl.x = -1920;
    tcl.primary = false;
    a.command(Command::ReportLocalDisplays(vec![
        a.hub.local_displays[0].clone(),
        tcl,
    ]));

    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let remote_id = b.hub.local_displays[0].id.clone();
    // Stale `on_peer = false` (Mac mistakenly thinks it owns TCL, hiding Windows's only screen).
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "MacTCL".into(),
        target: Some((remote_id.clone(), false)),
    });
    let expected = a.hub.vault.panels[&bid].clone();
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected,
        edit: PanelEdit::Wiring(
            "MacTCL".into(),
            Wiring {
                here: Some(16),
                there: Some(15),
            },
        ),
    });
    assert!(!a.hub.vault.panels[&bid].links[0].on_peer);

    // Mac's local DDC probe on TCL returns NoReply while TCL is actually showing Windows (DP 1 = 15).
    a.command(Command::ProbeResults(vec![(
        "MacTCL".into(),
        Probe {
            input: InputStatus::NoReply,
            ..Default::default()
        },
    )]));
    b.command(Command::ProbeResults(vec![(
        remote_id,
        Probe {
            input: InputStatus::Source(15),
            ..Default::default()
        },
    )]));

    // Mac receives Windows's live DDC reading and automatically reconciles `on_peer = true`.
    a.until(|h| h.vault.panels[&bid].links[0].on_peer).await?;
    let snap = a.hub.snapshot(&a.local);
    let win = snap.devices.iter().find(|d| d.id == bid).unwrap();
    assert!(!win.displays[0].hidden);
    Ok(())
}

#[tokio::test]
async fn report_displays_with_attached_probe_migrates_stale_display_id_immediately() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let fp = "a".repeat(64);
    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let old_id = a.hub.local_displays[0].id.clone();
    let remote_id = b.hub.local_displays[0].id.clone();
    a.command(Command::ProbeResults(vec![(
        old_id.clone(),
        Probe {
            fingerprint: Some(fp.clone()),
            input: InputStatus::Source(16),
            ..Default::default()
        },
    )]));
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: old_id,
        target: Some((remote_id, false)),
    });

    // Simulate Hotplug::settled() delivering a reassigned display ID with its
    // hardware probe already attached (without waiting for another ProbeResults).
    let mut moved = a.hub.local_displays[0].clone();
    moved.id = "DisplayId(new-after-switch)".into();
    moved.probe = Probe {
        fingerprint: Some(fp),
        input: InputStatus::Source(16),
        ..Default::default()
    };
    a.command(Command::ReportLocalDisplays(vec![moved]));

    assert_eq!(
        a.hub.vault.panels[&bid].links[0].local,
        "DisplayId(new-after-switch)"
    );
    Ok(())
}

#[tokio::test]
async fn stale_local_ddc_probe_does_not_ping_pong_against_peers_newer_plan() -> Result<()> {
    let mut a = Node::new("Mac", Vault::new()?)?;
    let mut b = Node::new("Win", Vault::new()?)?;
    let primary = a.hub.local_displays[0].clone();
    let mut shared_mac = primary.clone();
    shared_mac.id = "MacTCL".into();
    shared_mac.name = "TCL R32U81".into();
    shared_mac.primary = false;
    shared_mac.x = -1920;
    a.command(Command::ReportLocalDisplays(vec![primary, shared_mac]));

    a.open(&mut b, true).await?;
    a.command(Command::Allow(b.local.id.clone(), a.confirm().0));
    b.command(Command::Allow(a.local.id.clone(), b.confirm().0));
    tokio::try_join!(a.step(), b.step())?;

    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    a.until(|h| !h.vault.trusted[&bid].displays.is_empty())
        .await?;
    let remote_id = b.hub.local_displays[0].id.clone();

    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "MacTCL".into(),
        target: Some((remote_id.clone(), false)),
    });
    let expected = a.hub.vault.panels[&bid].clone();
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected,
        edit: PanelEdit::Wiring(
            "MacTCL".into(),
            Wiring {
                here: Some(16),
                there: Some(15),
            },
        ),
    });

    // Mac initially owns the shared monitor and caches live DDC Source(16).
    a.command(Command::ProbeResults(vec![(
        "MacTCL".into(),
        Probe {
            input: InputStatus::Source(16),
            ..Default::default()
        },
    )]));
    b.until(|h| {
        h.vault.panels.get(&aid).is_some_and(|p| {
            p.links
                .first()
                .is_some_and(|l| l.on_peer && l.wiring.here == Some(15))
        })
    })
    .await?;

    // Monitor is switched manually to Windows (DP 1 = 15). Windows probes live
    // DDC Source(15) while Mac still holds its stale cached Source(16).
    b.command(Command::ProbeResults(vec![(
        remote_id,
        Probe {
            input: InputStatus::Source(15),
            ..Default::default()
        },
    )]));

    // Mac must accept Windows's newer plan without fighting back with stale Source(16).
    a.until(|h| h.vault.panels[&bid].links[0].on_peer).await?;
    let settled_version = a.hub.vault.panels[&bid].version;
    tokio::time::sleep(Duration::from_millis(120)).await;
    let _ = tokio::time::timeout(Duration::from_millis(80), a.step()).await;
    let _ = tokio::time::timeout(Duration::from_millis(80), b.step()).await;

    assert!(a.hub.vault.panels[&bid].links[0].on_peer);
    assert!(!b.hub.vault.panels[&aid].links[0].on_peer);
    assert_eq!(a.hub.vault.panels[&bid].version, settled_version);
    assert_eq!(
        a.hub
            .local_displays
            .iter()
            .find(|d| d.id == "MacTCL")
            .unwrap()
            .probe
            .input,
        InputStatus::Unknown
    );
    Ok(())
}
