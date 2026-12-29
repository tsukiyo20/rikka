//! Shared input receive path. Platform sinks implement only OS event delivery
//! and release held input on Drop. Static dispatch keeps the hot path allocation free.
use crate::{Result, StopHandle, protocol::*};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};

pub(crate) trait KeySink {
    fn apply(&mut self, f: Frame) -> Result<()>;
    fn release(&mut self) -> Result<()>;
}
pub(crate) trait MouseSink {
    fn inject(&mut self, f: Frame) -> Result<()>;
    #[cfg(target_os = "macos")]
    fn dragging(&self) -> bool {
        false
    }
    #[cfg(target_os = "macos")]
    fn finish_exit(&mut self, _frame: Frame, _received: Option<Instant>) {}
    fn release_buttons(&mut self);
}

// A transport error or a cancelled future can bypass the ordered EXIT frame.
struct Reset<'a>(&'a AtomicBool, &'a StopHandle);
impl Drop for Reset<'_> {
    fn drop(&mut self) {
        self.1.focus.forget(self.1);
        if self.0.swap(false, Ordering::SeqCst) {
            self.1.wake.signal();
        }
        if self.1.incoming.swap(0, Ordering::AcqRel) != 0 {
            self.1.reclaim.store(0, Ordering::Release);
            self.1.in_game.store(false, Ordering::Release);
            self.1.engaged.store(false, Ordering::Release);
        }
    }
}

pub(crate) async fn run(
    conn: &quinn::Connection,
    mut rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
    mouse: impl MouseSink,
    keys: impl KeySink,
) -> Result<()> {
    let mut lease = None;
    let _reset = Reset(&receiving, &stop);
    // Drop both native sinks before releasing the focus lease on cancellation.
    let (mut mouse, mut keys) = (mouse, keys);
    let mut gate = Gate::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = tick.tick(), if lease.is_some() => {
                stop.revoke_if_blocked()?;
                if stop.reclaim.load(Ordering::Acquire) != 0 {
                    mouse.release_buttons();
                    keys.release()?;
                } else if !stop.keyboard.load(Ordering::Acquire) {
                    keys.release()?;
                }
                continue;
            }
            // read is cancellation safe; keep a partial frame across datagrams.
            n = rx.read(&mut bytes[used..]) => {
                let Some(n) = n? else { return Ok(()) };
                used += n;
                if used < LEN { continue }
                used = 0;
                Frame::parse(&bytes, screen, false)?
            }
            packet = conn.read_datagram() => {
                let bytes = packet?;
                if bytes.first() == Some(&0xA1) {
                    if let Some(cb) = &stop.on_audio_datagram {
                        cb(&bytes);
                    }
                    continue;
                }
                Frame::parse(&bytes, screen, true)?
            }
        };
        #[cfg(any(windows, target_os = "macos"))]
        let exit = (f.kind == EXIT && crate::verbose_diagnostics()).then(Instant::now);
        if f.kind == RECLAIM {
            if stop.handoff {
                stop.returning
                    .fetch_max(f.at.motion.epoch, Ordering::AcqRel);
            }
            continue;
        }
        stop.revoke_if_blocked()?;
        if stop.reclaim.load(Ordering::Acquire) != 0 {
            mouse.release_buttons();
            keys.release()?;
        }
        if f.kind == ENTER {
            if gate.is_active() {
                return Err("unexpected entry".into());
            }
            lease = stop.admit(f.at.motion.epoch).await?;
        }
        gate.apply(f, |event| {
            if lease.is_none()
                || stop.block_receive.load(Ordering::Acquire)
                || stop.reclaim.load(Ordering::Acquire) != 0
            {
                return Ok(());
            }
            if event.kind != REL_MOVE {
                stop.validate_target(&event)?;
            }
            if event.kind == GAME && event.value == 1 && !stop.game.load(Ordering::Acquire) {
                return Err("relative input not enabled".into());
            }
            if event.kind == REL_MOVE && !stop.game.load(Ordering::Acquire) {
                return Ok(());
            }
            if matches!(event.kind, KEY_DOWN | KEY_UP) {
                if stop.keyboard.load(Ordering::Acquire) {
                    keys.apply(event)?;
                }
                return Ok(());
            }
            if event.kind == GAME {
                stop.in_game.store(event.value == 1, Ordering::Release);
            }
            let start = Instant::now();
            let result = mouse.inject(event);
            stop.inject_us.fetch_max(
                start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                Ordering::Relaxed,
            );
            result
        })?;
        #[cfg(target_os = "macos")]
        let settle = f.kind == EXIT && !mouse.dragging();
        if f.kind == EXIT {
            mouse.release_buttons();
        }
        if !gate.is_active() && lease.is_some() {
            keys.release()?;
            let park = stop.handoff
                && stop.reclaim.load(Ordering::Acquire) == 0
                && !stop.block_receive.load(Ordering::Acquire)
                && !stop.is_stopped();
            if park {
                #[cfg(target_os = "macos")]
                if let Ok(mut slot) = stop.exit_trace.try_lock() {
                    *slot = exit.map(|received| crate::mac::cursor::Exit {
                        epoch: f.at.motion.epoch,
                        received,
                        published: Instant::now(),
                    });
                }
                stop.focus.park(&stop);
            }
            stop.in_game.store(false, Ordering::Release);
            stop.incoming.store(0, Ordering::Release);
            stop.reclaim.store(0, Ordering::Release);
            stop.engaged.store(false, Ordering::Release);
            // Keep the lease through the correction so a different peer
            // cannot enter while CoreGraphics is moving the cursor.
            #[cfg(target_os = "macos")]
            if park && settle && stop.focus.parked_by(&stop) {
                receiving.store(false, Ordering::SeqCst);
                stop.wake.signal();
                mouse.finish_exit(f, exit);
            }
            lease = None;
        }
        if receiving.load(Ordering::Relaxed) != lease.is_some() {
            receiving.store(lease.is_some(), Ordering::SeqCst);
            stop.wake.signal();
        }
        #[cfg(any(windows, target_os = "macos"))]
        if let Some(t) = exit {
            crate::handoff::record(crate::handoff::Event::Received(
                f.at.motion.epoch,
                t,
                Instant::now(),
                stop.focus.parked_by(&stop),
            ));
        }
    }
}
