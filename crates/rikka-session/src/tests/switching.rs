use super::*;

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
    // Once both ports are configured, DDC switching is enabled by default on both peers.
    a.until(|h| h.permissions().values().any(|v| *v)).await?;
    b.until(|h| h.permissions().values().any(|v| *v)).await?;
    // A stale generation grant command is ignored; explicit opt-out on one side blocks switching.
    a.command(Command::Monitor {
        peer: bid.clone(),
        generation: a.hub.live[&bid].generation + 1,
        expected: a.hub.vault.panels[&bid].clone(),
        screen: "Mac".into(),
        grant: Some(false),
    });
    assert!(a.hub.permissions().values().any(|v| *v));
    click(&mut b, &aid, Some(false));
    a.until(|h| h.permissions().values().all(|v| !*v)).await?;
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
    let links = (
        a.hub.live[&bid].conn.stable_id(),
        b.hub.live[&aid].conn.stable_id(),
    );
    // Destination requests the input from the owner.
    click(&mut b, &aid, None);
    complete(&mut a, &mut b).await?;
    assert_eq!(PORT.load(SeqCst), 15);
    assert!(a.hub.vault.panels[&bid].links[0].on_peer);
    // Current owner initiates the return.
    click(&mut b, &aid, None);
    complete(&mut a, &mut b).await?;
    assert_eq!(PORT.load(SeqCst), 18);
    assert_eq!(
        links,
        (
            a.hub.live[&bid].conn.stable_id(),
            b.hub.live[&aid].conn.stable_id()
        )
    );
    // Simulate a lost acknowledgement and a user selecting a third input.
    click(&mut a, &bid, None);
    a.until(|_| PORT.load(SeqCst) == 15).await?;
    PORT.store(27, SeqCst);
    let serial = a.hub.switch_job.as_ref().unwrap().serial;
    a.hub.handle(
        Event::Monitor(serial, crate::switching::Completion::Timeout),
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
    // Explicitly opt out the second display on peer B to verify scenes & automation respect it.
    allow(&mut b, &aid, "2", false);
    pump(&mut a, &mut b, |h, _| {
        h.permissions().get(&(bid.clone(), "A".into())) == Some(&true)
            && h.permissions().get(&(bid.clone(), "A2".into())) == Some(&false)
    })
    .await?;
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
        Event::Monitor(serial, crate::switching::Completion::Read(false)),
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

#[test]
fn ddc_grants_persist_in_vault_and_clear_on_forget() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let db = dir.path().join("state.db");
    let mut vault = Vault::new()?;
    let peer: Id = "peer-win".into();
    vault.trusted.insert(
        peer.clone(),
        TrustedDevice {
            name: "Tsuki".into(),
            os: "windows".into(),
            edge: Edge::Right,
            pos: None,
            hidden: false,
            displays: vec![],
        },
    );
    let wiring = Wiring {
        here: Some(16),
        there: Some(15),
    };
    vault
        .options
        .ddc_grants
        .entry(peer.clone())
        .or_default()
        .insert("mac-tcl".into(), ("win-tcl".into(), wiring));
    crate::store::save_to_path(&db, &vault)?;
    let reloaded = crate::store::load_from_path(&db)?;
    assert_eq!(
        reloaded
            .options
            .ddc_grants
            .get(&peer)
            .and_then(|m| m.get("mac-tcl")),
        Some(&("win-tcl".into(), wiring))
    );
    Ok(())
}
