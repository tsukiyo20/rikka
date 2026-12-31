use super::*;
use crate::protocol::{DOWN, ENTER, EXIT, GAME, KEY_DOWN, KEY_UP, MOVE, REL_MOVE, REL_REST, UP};
use rikka_core::pointer::{Button, Source};
use std::sync::Mutex;

fn transport() -> Arc<quinn::TransportConfig> {
    let mut cfg = quinn::TransportConfig::default();
    cfg.max_concurrent_bidi_streams(4u32.into())
        .datagram_send_buffer_size(1024)
        .datagram_receive_buffer_size(Some(4096));
    Arc::new(cfg)
}

async fn quic_pair() -> Result<(quinn::Endpoint, Connection, quinn::Endpoint, Connection)> {
    let cert = rcgen::generate_simple_self_signed(vec!["localhost".into()])?;
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());
    let der = cert.cert.der().clone();

    let mut server_cfg = quinn::ServerConfig::with_single_cert(vec![der.clone()], key.into())?;
    server_cfg.transport_config(transport());
    let server = quinn::Endpoint::server(server_cfg, ([127, 0, 0, 1], 0).into())?;
    let addr = server.local_addr()?;

    let mut roots = rustls::RootCertStore::empty();
    roots.add(der)?;
    let mut client_cfg = quinn::ClientConfig::with_root_certificates(Arc::new(roots))?;
    client_cfg.transport_config(transport());
    let mut client = quinn::Endpoint::client(([127, 0, 0, 1], 0).into())?;
    client.set_default_client_config(client_cfg);

    let (a, b) = tokio::try_join!(
        async { Ok::<_, crate::Error>(server.accept().await.ok_or("closed")?.await?) },
        async { Ok::<_, crate::Error>(client.connect(addr, "localhost")?.await?) }
    )?;
    Ok((server, a, client, b))
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn continuous_crossings_keep_one_lease_and_distinct_streams() -> Result<()> {
    use crate::{
        capture::Capture,
        routing::{Endpoint, Motion, Routes},
    };
    let (_sb, ab, _cb, _ba) = quic_pair().await?;
    let (_sc, ac, _cc, _ca) = quic_pair().await?;
    let screen = Screen {
        width: 800,
        height: 600,
    };
    let b = StopHandle::new();
    let mut c = StopHandle::new();
    c.focus = b.focus.clone();
    let first = Routes::single(screen, screen, crate::Edge::Right);
    let mut second = first.clone();
    second.offset = (1600, 100);
    let (tx, mut rb) = mpsc::channel(16);
    let (ty, mut rc) = mpsc::channel(16);
    let register =
        |control: &StopHandle, conn: Connection, out: &mpsc::Sender<Frame>, r: Routes| {
            *control.routes.write().unwrap() = Some(r);
            control.ready.store(true, Ordering::Release);
            control.focus.register(Endpoint {
                control: control.clone(),
                conn,
                out: out.downgrade(),
            })
        };
    let _b = register(&b, ab.clone(), &tx, first.clone());
    let _c = register(&c, ac.clone(), &ty, second);
    let mut hook = Capture::new(ab, tx, b.clone(), Arc::default(), first, 500);
    hook.lease = b.focus.acquire();
    hook.back = (793, 250);
    hook.motion = Motion::start(&hook.routes, hook.back);
    b.block_send.store(true, Ordering::Release);
    assert!(!hook.begin((799, 250))?);
    assert!(hook.lease.is_none() && rb.try_recv().is_err() && !b.is_stopped());
    b.block_send.store(false, Ordering::Release);
    hook.lease = b.focus.acquire();
    assert!(hook.begin((799, 250))?);
    let epoch = rb.try_recv()?.at.motion.epoch;
    hook.held = 1;
    hook.absolute(8, 0)?;
    hook.held = 0;
    b.keyboard.store(true, Ordering::Release);
    hook.captured.forward(29, true, false);
    hook.absolute(8, 0)?;
    hook.captured.forward(29, false, false);
    c.block_send.store(true, Ordering::Release);
    hook.absolute(8, 0)?;
    assert!(rc.try_recv().is_err() && rb.try_recv().is_err());
    c.block_send.store(false, Ordering::Release);
    hook.absolute(8, 0)?;
    assert_eq!(rb.try_recv()?.kind, EXIT);
    let enter = rc.try_recv()?;
    assert_eq!(
        (enter.kind, enter.at.motion.x, enter.at.motion.y),
        (ENTER, 2, 150)
    );
    assert_eq!(hook.conn.stable_id(), ac.stable_id());
    assert!(c.remote_focus() && !b.remote_focus() && b.focus.acquire().is_none());
    hook.absolute(-8, 0)?;
    assert_eq!(rc.try_recv()?.kind, EXIT);
    let again = rb.try_recv()?;
    assert!(again.kind == ENTER && again.at.motion.epoch > epoch);
    hook.absolute(8, 0)?;
    c.stop();
    hook.flush(std::time::Instant::now())?;
    assert!(!hook.remote && hook.home.is_none() && !c.remote_focus());
    assert!(b.focus.acquire().is_some());
    Ok(())
}

struct Log(Arc<Mutex<Vec<(u8, i64)>>>);
impl crate::inject::MouseSink for Log {
    fn inject(&mut self, f: Frame) -> Result<()> {
        self.0.lock().unwrap().push((f.kind, f.at.motion.x));
        Ok(())
    }
    fn release_buttons(&mut self) {}
}
impl crate::inject::KeySink for Log {
    fn apply(&mut self, f: Frame) -> Result<()> {
        crate::inject::MouseSink::inject(self, f)
    }
    fn release(&mut self) -> Result<()> {
        Ok(())
    }
}

async fn mock_inject(
    conn: Connection,
    rx: RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
    log: Arc<Mutex<Vec<(u8, i64)>>>,
) -> Result<()> {
    stop.game.store(true, Ordering::Release);
    stop.keyboard.store(true, Ordering::Release);
    crate::inject::run(
        &conn,
        rx,
        screen,
        receiving,
        stop,
        Log(log.clone()),
        Log(log),
    )
    .await
}

#[tokio::test]
async fn motion_during_partial_enter_and_cursor_after_exit() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let mut src = Source::new(21);
    let enter = Frame {
        kind: ENTER,
        at: src.sample(2, 8).unwrap(),
        value: 0,
    }
    .bytes();
    // Force the reliable stream to stall midway through a focus change.
    tx.write_all(&enter[..5]).await?;
    let rx = b.accept_uni().await?;
    let mut stop = StopHandle::new();
    stop.handoff = true;
    let receiving = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(vec![]));
    let (wake, mut observed) = tokio::sync::mpsc::unbounded_channel();
    let focus = stop.focus.clone();
    let receiver = receiving.clone();
    let control = stop.clone();
    let _registration = stop.wake.register(move || {
        let _ = wake.send((receiver.load(Ordering::Acquire), focus.parked_by(&control)));
    });
    let task = tokio::spawn(mock_inject(
        b,
        rx,
        Screen {
            width: 100,
            height: 100,
        },
        receiving.clone(),
        stop.clone(),
        log.clone(),
    ));
    let motion = Frame {
        kind: MOVE,
        at: src.sample(37, 0).unwrap(),
        value: 0,
    };
    a.send_datagram(motion.bytes().to_vec().into())?;
    tokio::time::sleep(Duration::from_millis(25)).await;
    assert!(log.lock().unwrap().is_empty());
    tx.write_all(&enter[5..]).await?;
    timeout(Duration::from_secs(2), async {
        while log.lock().unwrap().len() < 2 {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert_eq!(*log.lock().unwrap(), [(ENTER, 2), (MOVE, 39)]);
    let exit = Frame {
        kind: EXIT,
        ..motion
    };
    assert_eq!(observed.try_recv()?, (true, false));
    // A fragmented EXIT must not park early. Only a validated frame may
    // publish the transition, and publication must precede the wake.
    tx.write_all(&exit.bytes()[..5]).await?;
    tokio::task::yield_now().await;
    assert!(observed.try_recv().is_err());
    tx.write_all(&exit.bytes()[5..]).await?;
    assert_eq!(
        timeout(Duration::from_secs(2), observed.recv()).await?,
        Some((false, true))
    );
    assert!(observed.try_recv().is_err());
    assert!(!receiving.load(Ordering::Acquire));
    tx.finish()?;
    timeout(Duration::from_secs(2), task).await???;
    assert!(!stop.focus.parked_by(&stop));
    Ok(())
}

#[tokio::test]
async fn interrupted_input_without_exit_releases_focus() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let mut source = Source::new(7);
    let enter = Frame {
        kind: ENTER,
        at: source.sample(5, 6).unwrap(),
        value: 0,
    };
    tx.write_all(&enter.bytes()).await?;
    let rx = b.accept_uni().await?;
    let stop = StopHandle::new();
    let (wake, observed) = std::sync::mpsc::channel();
    let _registration = stop.wake.register(move || wake.send(()).unwrap());
    let receiving = Arc::new(AtomicBool::new(false));
    let log = Arc::new(Mutex::new(vec![]));
    let task = tokio::spawn(mock_inject(
        b,
        rx,
        Screen {
            width: 100,
            height: 100,
        },
        receiving.clone(),
        stop.clone(),
        log,
    ));
    timeout(Duration::from_secs(2), async {
        while !receiving.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(stop.receiving_epoch(7));
    assert_eq!(observed.try_iter().count(), 1);
    assert!(stop.focus.acquire().is_none());
    tx.finish()?;
    timeout(Duration::from_secs(2), task).await???;
    assert!(!receiving.load(Ordering::Acquire));
    assert!(!stop.remote_focus());
    assert!(!stop.receiving_epoch(7));
    assert_eq!(observed.try_iter().count(), 1);
    assert!(stop.focus.acquire().is_some());
    Ok(())
}

#[tokio::test]
async fn early_capture_error_is_reported_once() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let screen = Screen {
        width: 1920,
        height: 1080,
    };
    let task = run_with_backends(
        a,
        true,
        screen,
        ShareConfig::default(),
        StopHandle::new(),
        |_, _, _, _, _, token| {
            assert!(!token.ready.load(Ordering::Acquire));
            Err("capture unavailable".into())
        },
        |_, _, _, _, _| std::future::pending(),
    );
    let (out, peer) = tokio::join!(task, handshake(&b, false, screen));
    let _ = peer?;
    let err = out.unwrap_err();
    assert_eq!(InputFailure::classify(&err), InputFailure::Capture);
    assert_eq!(err.to_string(), "capture unavailable");
    Ok(())
}

#[tokio::test]
async fn bidirectional_crossing_and_stop_preserves_quic_connection() -> Result<()> {
    const KEYS: [i32; 6] = [1, crate::keys::CAPS, crate::keys::FN, 0x122, 0x130, 0x6b];
    let (_s, conn_a, _c, conn_b) = quic_pair().await?;
    let screen_a = Screen {
        width: 1440,
        height: 900,
    };
    let screen_b = Screen {
        width: 1920,
        height: 1080,
    };

    let stop_a = StopHandle::new();
    let stop_b = StopHandle::new();
    let log_a = Arc::new(Mutex::new(Vec::new()));
    let log_b = Arc::new(Mutex::new(Vec::new()));
    let (a_done_tx, a_done_rx) = std::sync::mpsc::channel();
    let (b_done_tx, b_done_rx) = tokio::sync::oneshot::channel();

    let log_a_ref = log_a.clone();
    let log_b_ref = log_b.clone();
    let conn_a_run = conn_a.clone();
    let conn_b_run = conn_b.clone();
    let stop_a_run = stop_a.clone();
    let stop_b_run = stop_b.clone();

    let task_a = tokio::spawn(async move {
        run_with_backends(
            conn_a_run,
            true,
            screen_a,
            ShareConfig::default(),
            stop_a_run,
            move |conn, out, remote, _cfg, _receiving, stop| {
                assert_eq!(remote, screen_b);
                let mut src = Source::new(1);
                let enter = Frame {
                    kind: ENTER,
                    at: src.sample(10, 20).unwrap(),
                    value: 0,
                };
                out.blocking_send(enter)?;
                let mv = Frame {
                    kind: MOVE,
                    at: src.sample(50, 5).unwrap(),
                    value: 0,
                };
                conn.send_datagram(mv.bytes().to_vec().into())?;
                let down = Frame {
                    kind: DOWN,
                    at: src
                        .button(Button {
                            usage: 0,
                            down: true,
                        })
                        .unwrap()
                        .at,
                    value: 0,
                };
                out.blocking_send(down)?;
                let up = Frame {
                    kind: UP,
                    at: src
                        .button(Button {
                            usage: 0,
                            down: false,
                        })
                        .unwrap()
                        .at,
                    value: 0,
                };
                out.blocking_send(up)?;
                for value in KEYS {
                    for kind in [KEY_DOWN, KEY_UP] {
                        let key = Frame {
                            kind,
                            value,
                            at: src
                                .button(Button {
                                    usage: value as u16,
                                    down: kind == KEY_DOWN,
                                })
                                .unwrap()
                                .at,
                        };
                        assert!(Frame::parse(&key.bytes(), remote, true).is_err());
                        assert!(
                            Frame::parse(&Frame { value: 0, ..key }.bytes(), remote, false)
                                .is_err()
                        );
                        out.blocking_send(key)?;
                    }
                }
                let mode = |src: &mut Source, value| Frame {
                    kind: GAME,
                    value,
                    at: src
                        .button(Button {
                            usage: 0,
                            down: value == 1,
                        })
                        .unwrap()
                        .at,
                };
                out.blocking_send(mode(&mut src, 1))?;
                let mut relative = Source::new(1);
                let mut rel = Frame {
                    kind: REL_MOVE,
                    value: 0,
                    at: src.snapshot(),
                };
                rel.at.motion = relative.sample(-2400, 1700).unwrap().motion;
                conn.send_datagram(rel.bytes().to_vec().into())?;
                rel.kind = REL_REST;
                out.blocking_send(rel)?;
                out.blocking_send(mode(&mut src, 0))?;
                let exit = Frame {
                    kind: EXIT,
                    at: src.snapshot(),
                    value: 0,
                };
                out.blocking_send(exit)?;
                let _ = a_done_tx.send(());
                while !stop.is_stopped() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            },
            move |conn, rx, local, receiving, stop| {
                mock_inject(conn, rx, local, receiving, stop, log_a_ref)
            },
        )
        .await
    });

    let task_b = tokio::spawn(async move {
        run_with_backends(
            conn_b_run,
            false,
            screen_b,
            ShareConfig::default(),
            stop_b_run,
            move |conn, out, remote, _cfg, _receiving, stop| {
                assert_eq!(remote, screen_a);
                let _ = a_done_rx.recv_timeout(Duration::from_secs(3));
                // Reverse direction: B controls A.
                let mut src = Source::new(1);
                let enter = Frame {
                    kind: ENTER,
                    at: src.sample(300, 100).unwrap(),
                    value: 0,
                };
                out.blocking_send(enter)?;
                let mv = Frame {
                    kind: MOVE,
                    at: src.sample(-20, 10).unwrap(),
                    value: 0,
                };
                conn.send_datagram(mv.bytes().to_vec().into())?;
                let exit = Frame {
                    kind: EXIT,
                    at: src.snapshot(),
                    value: 0,
                };
                out.blocking_send(exit)?;
                let _ = b_done_tx.send(());
                while !stop.is_stopped() {
                    std::thread::sleep(Duration::from_millis(5));
                }
                Ok(())
            },
            move |conn, rx, local, receiving, stop| {
                mock_inject(conn, rx, local, receiving, stop, log_b_ref)
            },
        )
        .await
    });

    timeout(Duration::from_secs(3), b_done_rx).await??;
    // Wait briefly for frames to drain through mock injectors.
    for _ in 0..40 {
        if log_a.lock().unwrap().len() >= 2
            && log_b.lock().unwrap().iter().filter(|v| v.0 == GAME).count() == 2
        {
            break;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }

    stop_a.stop();
    stop_b.stop();
    task_a.await??;
    task_b.await??;

    let seen_b = log_b.lock().unwrap().clone();
    assert!(seen_b.contains(&(ENTER, 10)));
    assert!(seen_b.contains(&(DOWN, 60)));
    let mut expected = vec![(UP, 60)];
    for _ in KEYS {
        expected.extend([(KEY_DOWN, 60), (KEY_UP, 60)]);
    }
    expected.extend([(GAME, 60), (REL_MOVE, -2400), (GAME, 60)]);
    assert!(seen_b.ends_with(&expected));

    let seen_a = log_a.lock().unwrap().clone();
    assert!(seen_a.contains(&(ENTER, 300)));

    // Stopping input sharing must keep the underlying QUIC connection alive.
    assert!(conn_a.close_reason().is_none());
    assert!(conn_b.close_reason().is_none());
    let wider = Screen {
        width: 3360,
        height: 1080,
    };
    let (left, right) = tokio::try_join!(
        handshake(&conn_a, true, wider),
        handshake(&conn_b, false, screen_b)
    )?;
    assert_eq!(left.2, screen_b);
    assert_eq!(right.2, wider);
    Ok(())
}

#[tokio::test]
async fn aborting_session_stops_detached_capture() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let screen = Screen {
        width: 1920,
        height: 1080,
    };
    let stop = StopHandle::new();
    let (tx, rx) = tokio::sync::oneshot::channel();
    let task = tokio::spawn(run_with_backends(
        a,
        true,
        screen,
        ShareConfig::default(),
        stop.clone(),
        move |_, _sender, _, _, _, token| {
            token.mark_ready();
            let deadline = std::time::Instant::now() + Duration::from_secs(3);
            while !token.is_stopped() && std::time::Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(2));
            }
            let _ = tx.send(token.is_stopped());
            Ok(())
        },
        |_, _, _, _, _| std::future::pending(),
    ));
    let _peer = handshake(&b, false, screen).await?;
    timeout(Duration::from_secs(2), async {
        while !stop.ready.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    assert!(timeout(Duration::from_secs(1), rx).await??);
    assert!(!stop.ready.load(Ordering::Acquire));
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
#[tokio::test]
async fn idle_keyboard_handoff_uses_slow_watchdog_until_focus_changes() -> Result<()> {
    let (_s, conn, _c, _peer) = quic_pair().await?;
    let (out, _rx) = mpsc::channel(1);
    let mut stop = StopHandle::new();
    stop.handoff = true;
    stop.keyboard.store(true, Ordering::Release);
    let mut state = crate::capture::Capture::new(
        conn,
        out,
        stop.clone(),
        Default::default(),
        Default::default(),
        500,
    );
    assert_eq!(state.poll_ms(true), 500);
    assert_eq!(state.poll_ms(false), 10);
    stop.engaged.store(true, Ordering::Release);
    assert_eq!(state.poll_ms(true), 10);
    stop.engaged.store(false, Ordering::Release);
    state.dirty = true;
    assert_eq!(state.poll_ms(true), 10);
    Ok(())
}

#[tokio::test]
async fn hidden_display_guard_yields_to_sibling_peer_seam_only() -> Result<()> {
    use crate::routing::{Endpoint, Routes};
    let (_s1, ab, _c1, _ba) = quic_pair().await?;
    let (_s2, ac, _c2, _ca) = quic_pair().await?;
    let win = StopHandle::new();
    let mut mbp = StopHandle::new();
    mbp.focus = win.focus.clone();
    let (tx, _rb) = mpsc::channel(4);
    let (ty, _rc) = mpsc::channel(4);

    // Local visible portrait MSI (0, 0, 1080x1920) with hidden TCL (-1920, 0, 1920x1080) on its left.
    let local = vec![rikka_core::topology::Rect::new(0, 0, 1080, 1920)];
    let excluded = vec![rikka_core::topology::Rect::new(-1920, 0, 1920, 1080)];
    let win_routes = Routes {
        guard: true,
        local: local.clone(),
        excluded: excluded.clone(),
        remote: vec![rikka_core::topology::Rect::new(0, 0, 3840, 2160)],
        offset: (1080, 0),
        ..Default::default()
    };
    let mbp_routes = Routes {
        guard: true,
        local,
        excluded,
        remote: vec![rikka_core::topology::Rect::new(0, 0, 1512, 982)],
        offset: (-1512, 469),
        ..Default::default()
    };
    *win.routes.write().unwrap() = Some(win_routes.clone());
    *mbp.routes.write().unwrap() = Some(mbp_routes);
    win.ready.store(true, Ordering::Release);
    mbp.ready.store(true, Ordering::Release);
    let _w = win.focus.register(Endpoint {
        control: win.clone(),
        conn: ab,
        out: tx.downgrade(),
    });
    let _m = mbp.focus.register(Endpoint {
        control: mbp.clone(),
        conn: ac,
        out: ty.downgrade(),
    });

    // Moving left into the excluded TCL region along MBP's seam (y = 700):
    // Windows's hook must NOT swallow/clamp it because MBP's route enters there.
    assert!(win_routes.blocked((-5, 700)));
    assert!(win.focus.any_peer_enters(&win, (-5, 700), (-5, 0)));

    // Moving left into the excluded TCL region ABOVE MBP's seam (y = 100):
    // No peer enters there, so guard clamps the cursor back to MSI's visible edge.
    assert!(win_routes.blocked((-5, 100)));
    assert!(!win.focus.any_peer_enters(&win, (-5, 100), (-5, 0)));
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
#[ignore = "times the macOS capture watchdog without installing input hooks"]
async fn measure_idle_watchdog() -> Result<()> {
    use core_foundation::runloop::*;
    use std::time::Instant;
    let (_s, conn, _c, _peer) = quic_pair().await?;
    let (out, _rx) = mpsc::channel(1);
    let mut stop = StopHandle::new();
    stop.handoff = true;
    stop.keyboard.store(true, Ordering::Release);
    let state = crate::capture::Capture::new(
        conn,
        out,
        stop.clone(),
        Default::default(),
        Default::default(),
        500,
    );
    let source = crate::wake::mac::Source::new(&CFRunLoop::get_current()).unwrap();
    let _registration = stop.wake.register(move || source.signal());
    // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    for wakeable in [false, true] {
        let interval = Duration::from_millis(state.poll_ms(wakeable).into());
        let start = Instant::now();
        let mut timeouts = 0;
        while start.elapsed() < Duration::from_secs(3) {
            if CFRunLoop::run_in_mode(mode, interval, true) == CFRunLoopRunResult::TimedOut {
                timeouts += 1;
            }
        }
        let elapsed = start.elapsed().as_secs_f64();
        eprintln!(
            "wakeable={wakeable} interval={interval:?} timeouts={timeouts} elapsed={elapsed:.3}s timeouts/s={:.1}",
            timeouts as f64 / elapsed
        );
    }
    Ok(())
}

#[tokio::test]
async fn handshake_responder_drains_stale_abandoned_streams() -> Result<()> {
    let (_s, server_conn, _c, client_conn) = quic_pair().await?;
    let screen_a = Screen {
        width: 1920,
        height: 1080,
    };
    let screen_b = Screen {
        width: 2560,
        height: 1440,
    };

    // Simulate two timed-out initiator attempts that wrote hello and then dropped
    // their streams (STOP_SENDING(0)) while the responder was asleep.
    for _ in 0..2 {
        let (mut tx, rx) = client_conn.open_bi().await?;
        let mut hello = [0u8; 12];
        hello[..4].copy_from_slice(MAGIC);
        hello[4..].copy_from_slice(&screen_a.bytes());
        tx.write_all(&hello).await?;
        drop(rx);
        drop(tx);
    }

    // Now the responder wakes up and runs handshake() concurrently with a fresh
    // initiator attempt; it must drain the two abandoned streams and succeed.
    let (init_res, resp_res) = tokio::join!(
        handshake(&client_conn, true, screen_a),
        handshake(&server_conn, false, screen_b),
    );
    let (_, _, seen_b) = init_res?;
    let (_, _, seen_a) = resp_res?;
    assert_eq!(seen_b, screen_b);
    assert_eq!(seen_a, screen_a);
    Ok(())
}

#[tokio::test]
async fn back_to_back_exits_publish_each_handoff_without_waiting_for_a_peer_ack() -> Result<()> {
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let mut stop = StopHandle::new();
    stop.handoff = true;
    let receiving = Arc::new(AtomicBool::new(false));
    let (send, mut wakes) = tokio::sync::mpsc::unbounded_channel();
    let control = stop.clone();
    let active = receiving.clone();
    let _registration = stop.wake.register(move || {
        let _ = send.send((
            active.load(Ordering::Acquire),
            control.focus.parked_by(&control),
        ));
    });
    let mut bytes = Vec::new();
    for epoch in 1..=256 {
        let at = Source::new(epoch).sample(5, 6).unwrap();
        for kind in [ENTER, EXIT] {
            bytes.extend_from_slice(&Frame { kind, at, value: 0 }.bytes());
        }
    }
    tx.write_all(&bytes).await?;
    let rx = b.accept_uni().await?;
    let log = Arc::new(Mutex::new(vec![]));
    let task = tokio::spawn(mock_inject(
        b,
        rx,
        Screen {
            width: 100,
            height: 100,
        },
        receiving,
        stop.clone(),
        log.clone(),
    ));
    timeout(Duration::from_secs(3), async {
        for _ in 0..256 {
            assert_eq!(wakes.recv().await, Some((true, false)));
            assert_eq!(wakes.recv().await, Some((false, true)));
        }
    })
    .await?;
    assert_eq!(log.lock().unwrap().len(), 256);
    assert!(stop.focus.parked_by(&stop));
    tx.finish()?;
    timeout(Duration::from_secs(2), task).await???;
    assert!(!stop.focus.parked_by(&stop));
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn overshoot_carries_last_remote_pixel_without_extra_stream_frame() -> Result<()> {
    use crate::{
        capture::Capture,
        routing::{Motion, Routes},
    };
    let (_server, conn, _client, _peer) = quic_pair().await?;
    let screen = Screen {
        width: 1080,
        height: 1920,
    };
    for (edge, start, delta, end) in [
        (crate::Edge::Left, (1052, 600), (42, 3), (1079, 603)),
        (crate::Edge::Right, (22, 600), (-30, 0), (0, 600)),
        (crate::Edge::Top, (400, 1905), (0, 22), (400, 1919)),
        (crate::Edge::Bottom, (400, 15), (0, -20), (400, 0)),
    ] {
        let (tx, mut rx) = mpsc::channel(1);
        let stop = StopHandle::new();
        let routes = Routes::single(screen, screen, edge);
        let mut hook = Capture::new(
            conn.clone(),
            tx,
            stop.clone(),
            Arc::default(),
            routes.clone(),
            500,
        );
        hook.lease = stop.focus.acquire();
        hook.motion = Motion::start(&routes, (10, 10));
        assert!(hook.begin(start)?);
        let enter = rx.try_recv()?;
        hook.dirty = true;
        hook.absolute(delta.0, delta.1)?;
        let exit = Frame::parse(&rx.try_recv()?.bytes(), screen, false)?;
        assert_eq!(exit.kind, EXIT);
        assert_eq!((exit.at.motion.x, exit.at.motion.y), end);
        // The reliable edge sample advances seq even if the datagram is lost.
        assert_eq!(exit.at.motion.seq, enter.at.motion.seq + 1);
        let mut gate = crate::Gate::default();
        gate.apply(enter, |_| Ok(()))?;
        gate.apply(exit, |_| {
            panic!("EXIT must not be injected as a regular move")
        })?;
        assert!(!gate.is_active() && !hook.remote && rx.try_recv().is_err());
    }
    Ok(())
}

#[cfg(any(windows, target_os = "macos"))]
#[tokio::test]
async fn final_move_is_optional_and_cannot_reactivate_an_exited_epoch() -> Result<()> {
    use crate::{capture::Capture, routing::Routes};
    let (_server, conn, _client, peer) = quic_pair().await?;
    let screen = Screen {
        width: 1080,
        height: 1920,
    };
    let (tx, mut rx) = mpsc::channel(1);
    let stop = StopHandle::new();
    let mut hook = Capture::new(
        conn,
        tx,
        stop.clone(),
        Arc::default(),
        Routes::single(screen, screen, crate::Edge::Left),
        500,
    );
    assert!(hook.begin((1038, 878))?);
    let enter = rx.try_recv()?;
    hook.source.sample(41, 2).unwrap();
    hook.dirty = true;
    hook.next = std::time::Instant::now() + Duration::from_secs(5);
    hook.dragging = true;
    hook.send_edge_move();
    assert!(hook.dirty);
    hook.dragging = false;
    hook.held = 1;
    hook.send_edge_move();
    assert!(hook.dirty);
    hook.held = 0;
    stop.peer_drag.store(true, Ordering::Release);
    hook.send_edge_move();
    assert!(hook.dirty);
    stop.peer_drag.store(false, Ordering::Release);
    stop.block_send.store(true, Ordering::Release);
    hook.send_edge_move();
    assert!(hook.dirty);
    stop.block_send.store(false, Ordering::Release);
    hook.send_edge_move();
    assert!(!hook.dirty);
    hook.ordered(EXIT, 0)?;
    let exit = rx.try_recv()?;
    let packet = timeout(Duration::from_secs(2), peer.read_datagram()).await??;
    let mv = Frame::parse(&packet, screen, true)?;
    assert_eq!(mv.kind, MOVE);
    assert_eq!(mv.at.motion, exit.at.motion);
    for early in [false, true] {
        let mut gate = crate::Gate::default();
        gate.apply(enter, |_| Ok(()))?;
        let mut moves = 0;
        if early {
            gate.apply(mv, |_| {
                moves += 1;
                Ok(())
            })?;
        }
        gate.apply(exit, |_| panic!("EXIT must not inject a second MOVE"))?;
        gate.apply(mv, |_| panic!("late MOVE after EXIT"))?;
        assert_eq!(moves, usize::from(early));
        assert!(!gate.is_active());
    }
    Ok(())
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn hide_wake_precedes_edge_correction_while_focus_is_reserved() -> Result<()> {
    struct EdgeSink {
        stop: StopHandle,
        notified: Arc<AtomicBool>,
        checked: Arc<AtomicBool>,
    }
    impl crate::inject::MouseSink for EdgeSink {
        fn inject(&mut self, _: Frame) -> Result<()> {
            Ok(())
        }
        fn release_buttons(&mut self) {}
        fn finish_exit(&mut self, _: Frame, _: Option<std::time::Instant>) {
            assert!(self.notified.load(Ordering::Acquire));
            assert!(self.stop.focus.parked_by(&self.stop));
            assert!(self.stop.focus.acquire().is_none());
            // A physical takeover during correction must not get parked again.
            self.stop.focus.unpark();
            self.checked.store(true, Ordering::Release);
        }
    }
    let (_server, a, _client, b) = quic_pair().await?;
    let mut tx = a.open_uni().await?;
    let at = Source::new(70).sample(99, 10).unwrap();
    for kind in [ENTER, EXIT] {
        tx.write_all(&Frame { kind, at, value: 0 }.bytes()).await?;
    }
    let rx = b.accept_uni().await?;
    let mut stop = StopHandle::new();
    stop.handoff = true;
    let receiving = Arc::new(AtomicBool::new(false));
    let active = receiving.clone();
    let notified = Arc::new(AtomicBool::new(false));
    let flag = notified.clone();
    let _registration = stop.wake.register(move || {
        if !active.load(Ordering::Acquire) {
            flag.store(true, Ordering::Release);
        }
    });
    let checked = Arc::new(AtomicBool::new(false));
    let sink = EdgeSink {
        stop: stop.clone(),
        notified,
        checked: checked.clone(),
    };
    let control = stop.clone();
    let task = tokio::spawn(async move {
        crate::inject::run(
            &b,
            rx,
            Screen {
                width: 100,
                height: 100,
            },
            receiving,
            control,
            sink,
            Log(Arc::default()),
        )
        .await
    });
    timeout(Duration::from_secs(2), async {
        while !checked.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
    })
    .await?;
    assert!(!stop.focus.parked_by(&stop));
    tx.finish()?;
    timeout(Duration::from_secs(2), task).await???;
    Ok(())
}

#[cfg(any(target_os = "macos", windows))]
mod pacing;
