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

#[tokio::test]
async fn single_monitor_kvm_two_host_cycle_and_auto_relay() -> Result<()> {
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
    a.command(Command::SetKvmAutoRelay(true));
    a.command(Command::SetKvmShortcut("ctrl+alt+shift+k".into()));
    b.until(|h| {
        h.vault
            .panels
            .get(&aid)
            .is_some_and(|p| p.links[0].wiring.here == Some(15))
    })
    .await?;
    a.until(|h| h.permissions().values().any(|v| *v)).await?;
    b.until(|h| h.permissions().values().any(|v| *v)).await?;

    let snap = a.hub.snapshot(&a.local);
    let kvm = snap.kvm.as_ref().expect("kvm state should be detected");
    assert!(kvm.single_display);
    assert!(kvm.ready);
    assert!(kvm.auto_relay);
    assert_eq!(kvm.owner, None);
    assert_eq!(kvm.hosts.len(), 2);

    // Cycle from A -> B: monitor switches 18 -> 15 and A auto-relays to B.
    a.command(Command::CycleKvm(None));
    timeout(Duration::from_secs(4), async {
        while !(a.hub.switch_status == SwitchStatus::Verified
            && b.hub.switch_status == SwitchStatus::Verified
            && a.hub.permissions().values().any(|v| *v)
            && b.hub.permissions().values().any(|v| *v)
            && a.hub.vault.relay.as_ref() == Some(&bid))
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| {
        format!(
            "step1 timeout: port={} a_status={:?} b_status={:?} relay={:?}",
            PORT.load(SeqCst),
            a.hub.switch_status,
            b.hub.switch_status,
            a.hub.vault.relay
        )
    })??;
    assert_eq!(PORT.load(SeqCst), 15);
    assert_eq!(
        a.hub.snapshot(&a.local).kvm.unwrap().owner,
        Some(bid.clone())
    );

    // Cycle again from A (while monitor is on B) -> returns to A and clears relay.
    a.command(Command::CycleKvm(None));
    timeout(Duration::from_secs(4), async {
        while !(a.hub.switch_status == SwitchStatus::Verified
            && b.hub.switch_status == SwitchStatus::Verified
            && a.hub.vault.relay.is_none()
            && !a.hub.vault.panels[&bid].links[0].on_peer)
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| {
        format!(
            "step2 timeout: port={} a_status={:?} b_status={:?} relay={:?} on_peer={}",
            PORT.load(SeqCst),
            a.hub.switch_status,
            b.hub.switch_status,
            a.hub.vault.relay,
            a.hub.vault.panels[&bid].links[0].on_peer
        )
    })??;
    assert_eq!(PORT.load(SeqCst), 18);
    assert_eq!(a.hub.snapshot(&a.local).kvm.unwrap().owner, None);
    Ok(())
}

#[tokio::test]
async fn single_monitor_kvm_three_host_cycle_with_delegation() -> Result<()> {
    use std::sync::atomic::{AtomicU16, Ordering::SeqCst};
    static PORT: AtomicU16 = AtomicU16::new(15);
    fn monitor(_: &str, expected: u16, target: u16) -> bool {
        PORT.compare_exchange(expected, target, SeqCst, SeqCst)
            .is_ok()
    }
    let mut a = Node::new("HostA", Vault::new()?)?;
    let mut b = Node::new("HostB", Vault::new()?)?;
    let mut c = Node::new("HostC", Vault::new()?)?;
    a.hub.monitor_io = monitor;
    b.hub.monitor_io = monitor;
    c.hub.monitor_io = monitor;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let cid = c.local.id.clone();

    // A third peer can deliver unrelated events during pairing. Wait for
    // each peer's actual handshake state rather than counting task completions.
    async fn pair(left: &mut Node, right: &mut Node) -> Result<()> {
        async fn accept(node: &mut Node, id: Id) -> Result<()> {
            node.until(|h| {
                h.live
                    .get(&id)
                    .is_some_and(|p| matches!(p.state, State::Confirm(..)))
            })
            .await?;
            let State::Confirm(n, _) = node.hub.live[&id].state else {
                unreachable!()
            };
            node.command(Command::Allow(id.clone(), n));
            node.until(|h| {
                h.live
                    .get(&id)
                    .is_some_and(|p| p.state == State::Connected && p.received_displays)
            })
            .await
        }
        left.open(right, true).await?;
        let (a, b) = (left.local.id.clone(), right.local.id.clone());
        tokio::try_join!(accept(left, b), accept(right, a))?;
        Ok(())
    }
    pair(&mut a, &mut b).await?;
    pair(&mut a, &mut c).await?;
    pair(&mut b, &mut c).await?;

    // Wire the shared monitor across all three hosts: A=15, B=17, C=27.
    // Configure B <-> C first, then A <-> B and A <-> C so A is the initial owner (PORT = 15).
    b.command(Command::ConfigurePanel {
        peer: cid.clone(),
        screen: "HostB".into(),
        target: Some(("HostC".into(), false)),
    });
    b.command(Command::EditPanel {
        peer: cid.clone(),
        expected: b.hub.vault.panels[&cid].clone(),
        edit: PanelEdit::Wiring(
            "HostB".into(),
            Wiring {
                here: Some(17),
                there: Some(27),
            },
        ),
    });
    // Finish the first wiring edit on both hosts before introducing a
    // competing owner. Command submission alone does not order QUIC streams.
    timeout(Duration::from_secs(3), async {
        while !(b.hub.permissions().get(&(cid.clone(), "HostB".into())) == Some(&true)
            && c.hub.permissions().get(&(bid.clone(), "HostC".into())) == Some(&true))
        {
            tokio::select! {
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| "B-C wiring did not settle")??;
    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "HostA".into(),
        target: Some(("HostB".into(), false)),
    });
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected: a.hub.vault.panels[&bid].clone(),
        edit: PanelEdit::Wiring(
            "HostA".into(),
            Wiring {
                here: Some(15),
                there: Some(17),
            },
        ),
    });
    a.command(Command::ConfigurePanel {
        peer: cid.clone(),
        screen: "HostA".into(),
        target: Some(("HostC".into(), false)),
    });
    a.command(Command::EditPanel {
        peer: cid.clone(),
        expected: a.hub.vault.panels[&cid].clone(),
        edit: PanelEdit::Wiring(
            "HostA".into(),
            Wiring {
                here: Some(15),
                there: Some(27),
            },
        ),
    });
    a.command(Command::SetKvmAutoRelay(true));

    // Wait for A's bilateral DDC channels (A <-> B and A <-> C) and B <-> C
    // wiring to settle. Note B <-> C is `elsewhere` while A owns the monitor,
    // so its DDC grant becomes ready once ownership moves to B.
    timeout(Duration::from_secs(4), async {
        while !(a.hub.permissions().get(&(bid.clone(), "HostA".into())) == Some(&true)
            && a.hub.permissions().get(&(cid.clone(), "HostA".into())) == Some(&true)
            && c.hub
                .vault
                .panels
                .get(&bid)
                .is_some_and(|p| p.links.first().is_some_and(|l| l.wiring.here == Some(27))))
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| {
        format!(
            "3host setup timeout: a_perms={:?} b_perms={:?} b_neighbors={:?}",
            a.hub.permissions(),
            b.hub.permissions(),
            a.hub.live.get(&bid).map(|l| &l.neighbors)
        )
    })??;

    let kvm = a.hub.snapshot(&a.local).kvm.expect("kvm state");
    assert_eq!(kvm.hosts.len(), 3);
    assert_eq!(kvm.owner, None);

    // Step 1: A switches directly to B (15 -> 17).
    a.command(Command::CycleKvm(Some(bid.clone())));
    timeout(Duration::from_secs(4), async {
        while !(PORT.load(SeqCst) == 17
            && a.hub.vault.relay.as_ref() == Some(&bid)
            && a.hub.vault.panels[&bid].links[0].on_peer
            && a.hub.permissions().get(&(bid.clone(), "HostA".into())) == Some(&true)
            && b.hub.permissions().get(&(aid.clone(), "HostB".into())) == Some(&true)
            && b.hub.permissions().get(&(cid.clone(), "HostB".into())) == Some(&true)
            && !b.hub.vault.panels[&cid].links[0].on_peer
            && !b.hub.vault.panels[&cid].links[0].elsewhere)
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| {
        format!(
            "3host step1 timeout: port={} a_status={:?} b_status={:?} relay={:?}",
            PORT.load(SeqCst),
            a.hub.switch_status,
            b.hub.switch_status,
            a.hub.vault.relay
        )
    })??;

    // Step 2: While monitor is on B, A requests switching directly to third host C.
    // A delegates to B, B writes DDC 17 -> 27, C verifies, and A's relay moves to C.
    a.command(Command::CycleKvm(Some(cid.clone())));
    timeout(Duration::from_secs(4), async {
        while !(PORT.load(SeqCst) == 27
            && a.hub.vault.panels[&cid].links[0].on_peer
            && a.hub.vault.relay.as_ref() == Some(&cid))
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await
    .map_err(|_| format!("3host step2 timeout: port={} a_status={:?} b_status={:?} c_status={:?} a_c_link={:?} relay={:?}", PORT.load(SeqCst), a.hub.switch_status, b.hub.switch_status, c.hub.switch_status, a.hub.vault.panels.get(&cid), a.hub.vault.relay))??;
    assert_eq!(a.hub.snapshot(&a.local).kvm.unwrap().owner, Some(cid));
    Ok(())
}

#[tokio::test]
async fn single_monitor_kvm_captures_and_restores_windows_on_return() -> Result<()> {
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
    a.hub.windows.simulate();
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
    a.command(Command::SetKvmAutoRelay(true));
    b.until(|h| {
        h.vault
            .panels
            .get(&aid)
            .is_some_and(|p| p.links[0].wiring.here == Some(15))
    })
    .await?;
    a.until(|h| h.permissions().values().any(|v| *v)).await?;
    b.until(|h| h.permissions().values().any(|v| *v)).await?;

    // Switch A -> B: captures ephemeral window layout automatically before HPD.
    a.command(Command::CycleKvm(None));
    timeout(Duration::from_secs(4), async {
        while !(a.hub.switch_status == SwitchStatus::Verified
            && b.hub.switch_status == SwitchStatus::Verified
            && a.hub.permissions().values().any(|v| *v)
            && b.hub.permissions().values().any(|v| *v)
            && a.hub.vault.relay.as_ref() == Some(&bid))
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // Switch back B -> A: verifies monitor return and automatically restores windows.
    a.command(Command::CycleKvm(None));
    timeout(Duration::from_secs(4), async {
        while a.hub.windows.status
            != (WindowStatus::Restored {
                matched: 1,
                total: 1,
            })
        {
            tokio::select! { r = a.step() => r?, r = b.step() => r? }
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert_eq!(PORT.load(SeqCst), 18);
    Ok(())
}

#[tokio::test]
async fn single_monitor_kvm_star_topology_delegation_falls_back_to_local() -> Result<()> {
    use std::sync::atomic::{AtomicU16, Ordering::SeqCst};
    static PORT: AtomicU16 = AtomicU16::new(15);
    fn monitor(_: &str, expected: u16, target: u16) -> bool {
        PORT.compare_exchange(expected, target, SeqCst, SeqCst)
            .is_ok()
    }
    let mut a = Node::new("HostA", Vault::new()?)?;
    let mut b = Node::new("HostB", Vault::new()?)?;
    let mut c = Node::new("HostC", Vault::new()?)?;
    a.hub.monitor_io = monitor;
    b.hub.monitor_io = monitor;
    c.hub.monitor_io = monitor;
    let aid = a.local.id.clone();
    let bid = b.local.id.clone();
    let cid = c.local.id.clone();

    let confirm_for = |node: &Node, peer_id: &Id| -> u64 {
        let snap = node.hub.snapshot(&node.local);
        match &snap
            .devices
            .iter()
            .find(|d| &d.id == peer_id)
            .expect("peer present")
            .state
        {
            State::Confirm(n, _) => *n,
            other => panic!("expected Confirm for {peer_id}, got {other:?}"),
        }
    };

    // Star topology: A is paired with both B and C, but B and C are NOT paired.
    a.open(&mut b, true).await?;
    a.command(Command::Allow(bid.clone(), confirm_for(&a, &bid)));
    b.command(Command::Allow(aid.clone(), confirm_for(&b, &aid)));
    tokio::try_join!(a.step(), b.step())?;
    tokio::try_join!(a.step(), b.step())?;

    a.open(&mut c, true).await?;
    a.command(Command::Allow(cid.clone(), confirm_for(&a, &cid)));
    c.command(Command::Allow(aid.clone(), confirm_for(&c, &aid)));
    tokio::try_join!(a.step(), c.step())?;
    tokio::try_join!(a.step(), c.step())?;

    a.command(Command::ConfigurePanel {
        peer: bid.clone(),
        screen: "HostA".into(),
        target: Some(("HostB".into(), false)),
    });
    a.command(Command::EditPanel {
        peer: bid.clone(),
        expected: a.hub.vault.panels[&bid].clone(),
        edit: PanelEdit::Wiring(
            "HostA".into(),
            Wiring {
                here: Some(15),
                there: Some(17),
            },
        ),
    });
    a.command(Command::ConfigurePanel {
        peer: cid.clone(),
        screen: "HostA".into(),
        target: Some(("HostC".into(), false)),
    });
    a.command(Command::EditPanel {
        peer: cid.clone(),
        expected: a.hub.vault.panels[&cid].clone(),
        edit: PanelEdit::Wiring(
            "HostA".into(),
            Wiring {
                here: Some(15),
                there: Some(27),
            },
        ),
    });
    a.command(Command::SetKvmAutoRelay(true));

    timeout(Duration::from_secs(4), async {
        while !(a.hub.permissions().get(&(bid.clone(), "HostA".into())) == Some(&true)
            && a.hub.permissions().get(&(cid.clone(), "HostA".into())) == Some(&true))
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // Move monitor to B first.
    a.command(Command::CycleKvm(Some(bid.clone())));
    timeout(Duration::from_secs(4), async {
        while !(PORT.load(SeqCst) == 17
            && a.hub.vault.panels[&bid].links[0].on_peer
            && a.hub.permissions().get(&(bid.clone(), "HostA".into())) == Some(&true)
            && b.hub.permissions().get(&(aid.clone(), "HostB".into())) == Some(&true))
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await??;

    // Cycling from A while monitor is on B: whether ring picks C (delegated and
    // rejected by B since B is not paired with C) or directly picks A, A must
    // reliably regain the monitor without getting stuck.
    a.command(Command::CycleKvm(None));
    timeout(Duration::from_secs(4), async {
        while !(PORT.load(SeqCst) == 15
            && !a.hub.vault.panels[&bid].links[0].on_peer
            && a.hub.vault.relay.is_none())
        {
            tokio::select! {
                r = a.step() => r?,
                r = b.step() => r?,
                r = c.step() => r?,
            }
        }
        Ok::<_, Error>(())
    })
    .await??;
    assert_eq!(a.hub.snapshot(&a.local).kvm.unwrap().owner, None);
    Ok(())
}
