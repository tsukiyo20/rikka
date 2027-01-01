//! Full-duplex bidirectional input sharing over an existing QUIC connection.
use crate::InputFailure;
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

const MAGIC: &[u8; 4] = b"RIK2";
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
    let deadline = tokio::time::Instant::now() + HANDSHAKE_TIMEOUT;
    let mut hello = [0u8; 12];
    hello[..4].copy_from_slice(MAGIC);
    hello[4..].copy_from_slice(&local.bytes());

    loop {
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("input handshake timed out")?;
        let (mut tx, mut rx) = timeout(remaining, async {
            if initiator {
                conn.open_bi().await
            } else {
                conn.accept_bi().await
            }
        })
        .await??;

        let mut peer_hello = [0u8; 12];
        let write = async {
            tx.write_all(&hello).await?;
            Ok::<_, crate::Error>(())
        };
        let read = async {
            rx.read_exact(&mut peer_hello).await?;
            Ok::<_, crate::Error>(())
        };
        let remaining = deadline
            .checked_duration_since(tokio::time::Instant::now())
            .ok_or("input handshake timed out")?;
        match timeout(remaining, async { tokio::try_join!(write, read) }).await {
            Ok(Ok(_)) => {
                if &peer_hello[..4] != MAGIC {
                    return Err(InputFailure::IncompatibleProtocol.wrap()(
                        "pointer protocol mismatch".into(),
                    ));
                }
                let remote = Screen::decode(peer_hello[4..].try_into()?)?;
                // Keyboard, clicks, and final pointer settle frames always hold
                // the highest QUIC stream priority ahead of layout, audio, and files.
                let _ = tx.set_priority(10);
                return Ok((tx, rx, remote));
            }
            Ok(Err(err)) if !initiator && conn.close_reason().is_none() => {
                // The initiator may have opened and abandoned earlier handshake
                // streams while this side was asleep or recovering; drain stale
                // streams instead of aborting into a 30s backoff loop.
                tracing::debug!(error = %err, "draining stale abandoned input handshake stream");
                continue;
            }
            Ok(Err(err)) => return Err(err),
            Err(elapsed) => return Err(elapsed.into()),
        }
    }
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
    preflight().map_err(InputFailure::Permission.wrap())?;
    let local = local_screen().map_err(InputFailure::Display.wrap())?;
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
            if !monitor.fullscreen.load(Ordering::Acquire) {
                monitor.locked.store(false, Ordering::Relaxed);
                monitor.fullscreen_changed.notified().await;
                continue;
            }
            if !monitor.engaged.load(Ordering::Relaxed) {
                let active = tokio::task::spawn_blocking(crate::fullscreen::active)
                    .await
                    .unwrap_or(false);
                monitor.locked.store(active, Ordering::Relaxed);
            } else {
                monitor.locked.store(false, Ordering::Relaxed);
            }
            tokio::select! {
                _=tokio::time::sleep(Duration::from_millis(350))=>{},
                _=monitor.fullscreen_changed.notified()=>{},
            }
        }
    };
    tokio::select! {r=result=>r,_=poll=>unreachable!()}
}

// A runtime shutdown or abort drops the session future without executing the
// normal cleanup branch. The native capture thread must still restore the cursor.
struct CaptureGuard(StopHandle);
impl Drop for CaptureGuard {
    fn drop(&mut self) {
        self.0.stop();
    }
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
        res = handshake(&conn, initiator, local) => match res {
            Ok(v) => v,
            Err(err) => {
                tracing::warn!(initiator, error = %err, "input session handshake failed");
                return Err(InputFailure::Handshake.wrap()(err));
            }
        },
    };

    let receiving = Arc::new(AtomicBool::new(false));
    let (out_tx, mut out_rx) = mpsc::channel::<Frame>(512);

    let _endpoint = stop.focus.register(crate::routing::Endpoint {
        control: stop.clone(),
        conn: conn.clone(),
        out: out_tx.downgrade(),
    });
    let _ = stop.replies.set(out_tx.downgrade());
    let capture_guard = CaptureGuard(stop.clone());

    let capture_conn = conn.clone();
    let capture_receiving = receiving.clone();
    let capture_stop = stop.clone();
    let (capture_done_tx, capture_done_rx) = tokio::sync::oneshot::channel();
    std::thread::Builder::new()
        .spawn(move || {
            let res = capture_fn(
                capture_conn,
                out_tx,
                remote,
                config,
                capture_receiving,
                capture_stop,
            );
            let _ = capture_done_tx.send(res);
        })
        .map_err(|err| InputFailure::Capture.wrap()(err.into()))?;

    #[cfg(any(windows, target_os = "macos"))]
    let writer_conn = conn.clone();
    let writer_stop = stop.clone();
    let writer = async move {
        let mut res: Result<()> = Ok(());
        loop {
            tokio::select! {
                biased;
                _ = writer_stop.cancelled() => break,
                frame = out_rx.recv() => {
                    let Some(frame) = frame else { break };
                    #[cfg(any(windows, target_os = "macos"))]
                    let exit = (frame.kind == crate::EXIT && crate::verbose_diagnostics())
                        .then(std::time::Instant::now);
                    if let Err(err) = tx.write_all(&frame.bytes()).await {
                        res = Err(err.into());
                        break;
                    }
                    #[cfg(any(windows, target_os = "macos"))]
                    if let Some(start) = exit {
                        crate::handoff::record(crate::handoff::Event::Written(
                            frame.at.motion.epoch,
                            start,
                            std::time::Instant::now(),
                            writer_conn.rtt().as_micros() as u64,
                        ));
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
        r = injector => {
            if let Err(ref err) = r {
                tracing::warn!(error = %err, "input injector exited with error");
            }
            r.map_err(InputFailure::Injection.wrap())
        }
        r = writer => {
            if let Err(ref err) = r {
                tracing::warn!(error = %err, "input writer exited with error");
            }
            r.map_err(InputFailure::Transport.wrap())
        }
        r = &mut capture_done_rx => {
            finished = true;
            let res = r.unwrap_or_else(|_| Err("capture thread stopped unexpectedly".into()));
            if let Err(ref err) = res {
                tracing::warn!(error = %err, "input capture exited with error");
            }
            res.map_err(InputFailure::Capture.wrap())
        }
        _ = conn.closed() => {
            tracing::debug!("input session ended because QUIC connection closed");
            Ok(())
        }
        _ = stop.cancelled() => Ok(()),
    };
    drop(capture_guard);
    if !finished {
        let capture = match timeout(Duration::from_secs(2), capture_done_rx).await {
            Ok(Ok(result)) => result,
            Ok(Err(_)) => Err("capture thread stopped unexpectedly".into()),
            Err(_) => {
                tracing::warn!("input capture thread cleanup timed out after 2s");
                Err("capture cleanup timed out".into())
            }
        };
        outcome = outcome.and(capture.map_err(InputFailure::Capture.wrap()));
    }
    receiving.store(false, Ordering::SeqCst);
    outcome
}

#[cfg(test)]
mod tests;
