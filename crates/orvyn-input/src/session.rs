//! Full-duplex bidirectional input sharing over an existing QUIC connection.
use crate::{
    Result,
    config::{ShareConfig, StopHandle},
    protocol::{Frame, Screen},
};
use quinn::{Connection, RecvStream, SendStream};
use std::{
    future::Future,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::{sync::mpsc, time::timeout};

const MAGIC: &[u8; 4] = b"ORV2";
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ShareEvent {
    Ready { remote_screen: Screen },
    Stopped,
    Failed(String),
}

pub fn preflight() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        crate::mac::preflight()
    }
    #[cfg(windows)]
    {
        crate::windows::preflight()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err("鼠标共享仅支持 macOS 和 Windows。".into())
    }
}

pub fn local_screen() -> Result<Screen> {
    #[cfg(target_os = "macos")]
    {
        crate::mac::screen()
    }
    #[cfg(windows)]
    {
        crate::windows::screen()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        Err("鼠标共享仅支持 macOS 和 Windows。".into())
    }
}

async fn handshake(
    conn: &Connection,
    initiator: bool,
    local: Screen,
) -> Result<(SendStream, RecvStream, Screen)> {
    let (mut tx, mut rx) = timeout(HANDSHAKE_TIMEOUT, async {
        if initiator {
            conn.open_bi().await
        } else {
            conn.accept_bi().await
        }
    })
    .await??;

    let mut hello = [0u8; 12];
    hello[..4].copy_from_slice(MAGIC);
    hello[4..].copy_from_slice(&local.bytes());

    let mut peer_hello = [0u8; 12];
    let write = async {
        tx.write_all(&hello).await?;
        Ok::<_, crate::Error>(())
    };
    let read = async {
        rx.read_exact(&mut peer_hello).await?;
        Ok::<_, crate::Error>(())
    };
    timeout(HANDSHAKE_TIMEOUT, async { tokio::try_join!(write, read) }).await??;

    if &peer_hello[..4] != MAGIC {
        return Err("pointer protocol mismatch".into());
    }
    let remote = Screen::decode(peer_hello[4..].try_into()?)?;
    Ok((tx, rx, remote))
}

/// Runs a full-duplex bidirectional mouse sharing session on an already-trusted
/// QUIC connection using platform capture and injection backends.
///
/// Stopping via `stop` closes only the input stream and leaves `conn` alive.
pub async fn run_bidirectional(
    conn: Connection,
    initiator: bool,
    config: ShareConfig,
    stop: StopHandle,
) -> Result<()> {
    preflight()?;
    let local = local_screen()?;
    let monitor = stop.clone();
    let result = async {
        run_with_backends(
            conn,
            initiator,
            local,
            config,
            stop,
            |conn, out, remote, config, receiving, stop| {
                #[cfg(target_os = "macos")]
                {
                    crate::mac::run_capture(conn, out, remote, config, receiving, stop)
                }
                #[cfg(windows)]
                {
                    crate::windows::run_capture(conn, out, remote, config, receiving, stop)
                }
                #[cfg(not(any(target_os = "macos", windows)))]
                {
                    let _ = (conn, out, remote, config, receiving, stop);
                    Err("鼠标共享仅支持 macOS 和 Windows。".into())
                }
            },
            |conn, rx, local, receiving, stop| async move {
                #[cfg(target_os = "macos")]
                {
                    crate::mac::run_inject(&conn, rx, local, receiving, stop).await
                }
                #[cfg(windows)]
                {
                    crate::windows::run_inject(&conn, rx, local, receiving, stop).await
                }
                #[cfg(not(any(target_os = "macos", windows)))]
                {
                    let _ = (conn, rx, local, receiving, stop);
                    Err("鼠标共享仅支持 macOS 和 Windows。".into())
                }
            },
        )
        .await
    };
    // Probe outside the hooks and the network actor, only when opted in.
    let poll = async {
        loop {
            if monitor.fullscreen.load(Ordering::Relaxed)
                && !monitor.engaged.load(Ordering::Relaxed)
            {
                let active = tokio::task::spawn_blocking(crate::fullscreen::active)
                    .await
                    .unwrap_or(false);
                monitor.locked.store(active, Ordering::Relaxed);
            } else {
                monitor.locked.store(false, Ordering::Relaxed);
            }
            tokio::time::sleep(Duration::from_millis(350)).await;
        }
    };
    tokio::select! {r=result=>r,_=poll=>unreachable!()}
}

pub(crate) async fn run_with_backends<C, I, IFut>(
    conn: Connection,
    initiator: bool,
    local: Screen,
    config: ShareConfig,
    stop: StopHandle,
    capture_fn: C,
    inject_fn: I,
) -> Result<()>
where
    C: FnOnce(
            Connection,
            mpsc::Sender<Frame>,
            Screen,
            ShareConfig,
            Arc<AtomicBool>,
            StopHandle,
        ) -> Result<()>
        + Send
        + 'static,
    I: FnOnce(Connection, RecvStream, Screen, Arc<AtomicBool>, StopHandle) -> IFut,
    IFut: Future<Output = Result<()>>,
{
    let (mut tx, rx, remote) = tokio::select! {
        _ = stop.cancelled() => return Ok(()),
        res = handshake(&conn, initiator, local) => res?,
    };

    let receiving = Arc::new(AtomicBool::new(false));
    let (out_tx, mut out_rx) = mpsc::channel::<Frame>(64);

    let _endpoint = stop.focus.register(crate::routing::Endpoint {
        control: stop.clone(),
        conn: conn.clone(),
        out: out_tx.downgrade(),
    });
    let _ = stop.replies.set(out_tx.downgrade());
    stop.ready.store(true, Ordering::Release);
    let capture_conn = conn.clone();
    let capture_receiving = receiving.clone();
    let capture_stop = stop.clone();
    let (capture_done_tx, capture_done_rx) = tokio::sync::oneshot::channel();
    std::thread::spawn(move || {
        let res = capture_fn(
            capture_conn,
            out_tx,
            remote,
            config,
            capture_receiving,
            capture_stop,
        );
        let _ = capture_done_tx.send(res);
    });

    let writer_stop = stop.clone();
    let writer = async move {
        let mut res: Result<()> = Ok(());
        loop {
            tokio::select! {
                biased;
                _ = writer_stop.cancelled() => break,
                frame = out_rx.recv() => {
                    let Some(frame) = frame else { break };
                    if let Err(err) = tx.write_all(&frame.bytes()).await {
                        res = Err(err.into());
                        break;
                    }
                }
            }
        }
        // Drain any final EXIT frame queued right before stop.
        while let Ok(frame) = out_rx.try_recv() {
            let _ = tx.write_all(&frame.bytes()).await;
        }
        let _ = tx.finish();
        res
    };

    let inject_stop = stop.clone();
    let injector = inject_fn(conn.clone(), rx, local, receiving.clone(), inject_stop);

    // The writer can finish first when capture drops its last sender. Always
    // collect the capture result exactly once, including that error path.
    tokio::pin!(capture_done_rx);
    let mut finished = false;
    let mut outcome = tokio::select! {
        r=injector=>r,
        r=writer=>r,
        r=&mut capture_done_rx=>{
            finished=true;
            r.unwrap_or_else(|_|Err("capture thread stopped unexpectedly".into()))
        }
        _=conn.closed()=>Ok(()),
        _=stop.cancelled()=>Ok(()),
    };
    stop.stop();
    stop.ready.store(false, Ordering::Release);
    if !finished {
        let capture = match timeout(Duration::from_secs(2), capture_done_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("capture thread stopped unexpectedly".into()),
            Err(_) => Err("capture cleanup timed out".into()),
        };
        outcome = outcome.and(capture);
    }
    receiving.store(false, Ordering::SeqCst);
    outcome
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        DOWN, ENTER, EXIT, GAME, KEY_DOWN, KEY_UP, MOVE, REL_MOVE, REL_REST, UP,
    };
    use orvyn_core::pointer::{Button, Source};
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
        assert!(stop.focus.acquire().is_none());
        tx.finish()?;
        timeout(Duration::from_secs(2), task).await???;
        assert!(!receiving.load(Ordering::Acquire));
        assert!(!stop.remote_focus());
        assert!(!stop.receiving_epoch(7));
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
            |_, _, _, _, _, _| Err("capture unavailable".into()),
            |_, _, _, _, _| std::future::pending(),
        );
        let (out, peer) = tokio::join!(task, handshake(&b, false, screen));
        let _ = peer?;
        assert_eq!(out.unwrap_err().to_string(), "capture unavailable");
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
        Ok(())
    }
}
