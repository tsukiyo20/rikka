use crate::{
    Result,
    routing::{Focus, Routes},
};
use serde::{Deserialize, Serialize};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::Notify;

/// Marker tag attached to synthetic events injected by Orvyn so local capture
/// hooks ignore them and never echo injected motion back over the network.
pub const INJECTED_TAG: u64 = 0x4F52_5659_4E01;

pub const MIN_HZ: u32 = 125;
pub const MAX_HZ: u32 = 8000;
pub const DEFAULT_HZ: u32 = 500;

/// Which local screen edge leads to the remote computer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Edge {
    Left,
    Right,
    Top,
    Bottom,
}

impl Edge {
    pub fn default_for_host() -> Self {
        Self::Right
    }

    pub fn is_left(self) -> bool {
        matches!(self, Self::Left)
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Left => "左侧",
            Self::Right => "右侧",
            Self::Top => "上方",
            Self::Bottom => "下方",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ShareConfig {
    pub edge: Edge,
    pub hz: u32,
}

impl Default for ShareConfig {
    fn default() -> Self {
        Self {
            edge: Edge::default_for_host(),
            hz: DEFAULT_HZ,
        }
    }
}

impl ShareConfig {
    pub fn new(edge: Edge, hz: u32) -> Result<Self> {
        if !(MIN_HZ..=MAX_HZ).contains(&hz) {
            return Err(format!("expected {MIN_HZ}..{MAX_HZ} Hz").into());
        }
        Ok(Self { edge, hz })
    }
}

/// Cooperative cancellation handle shared between sync capture threads and
/// async transport tasks so stopping input sharing never drops the QUIC link.
#[derive(Clone, Default)]
pub struct StopHandle {
    stopped: Arc<AtomicBool>,
    notify: Arc<Notify>,
    pub focus: Focus,
    pub routes: Arc<std::sync::RwLock<Option<Routes>>>,
    pub rate: Arc<std::sync::atomic::AtomicU32>,
    pub fullscreen: Arc<AtomicBool>,
    pub(crate) locked: Arc<AtomicBool>,
    pub inject_us: Arc<std::sync::atomic::AtomicU32>,
    pub ready: Arc<AtomicBool>,
    pub mac_shortcuts: Arc<AtomicBool>,
    pub keyboard: Arc<AtomicBool>,
    pub game: Arc<AtomicBool>,
    pub in_game: Arc<AtomicBool>,
    pub handoff: bool,
    pub extended_keys: bool,
    pub peer_mac: bool,
    pub(crate) incoming: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) reclaim: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) returning: Arc<std::sync::atomic::AtomicU64>,
    pub engaged: Arc<AtomicBool>,
}

impl StopHandle {
    pub fn new() -> Self {
        Self::default()
    }

    /// True while this computer is sending or receiving remote input.
    pub fn remote_focus(&self) -> bool {
        self.engaged.load(Ordering::Acquire) || self.incoming.load(Ordering::Acquire) != 0
    }

    /// Reclaim only an incoming focus. No local event content is transmitted.
    pub(crate) fn take_back(&self, out: &tokio::sync::mpsc::Sender<crate::Frame>) -> Result<()> {
        if !self.handoff {
            return Ok(());
        }
        let epoch = self.incoming.load(Ordering::Acquire);
        if epoch != 0 && self.reclaim.swap(epoch, Ordering::AcqRel) != epoch {
            if self.incoming.load(Ordering::Acquire) != epoch {
                let _ =
                    self.reclaim
                        .compare_exchange(epoch, 0, Ordering::AcqRel, Ordering::Relaxed);
                return Ok(());
            }
            out.try_send(crate::Frame::reclaim(epoch))?;
        }
        Ok(())
    }
    pub(crate) fn validate_target(&self, frame: &crate::Frame) -> Result<()> {
        let m = frame.at.motion;
        if self
            .routes
            .read()
            .map_err(|_| "routing unavailable")?
            .as_ref()
            .is_some_and(|r| !r.accepts(m.x, m.y))
        {
            return Err("display no longer shared".into());
        }
        Ok(())
    }
    pub(crate) fn period(&self, default: u32) -> std::time::Duration {
        let rate = self.rate.load(Ordering::Relaxed);
        std::time::Duration::from_secs_f64(1. / if rate == 0 { default } else { rate } as f64)
    }
    pub fn stop(&self) {
        if !self.stopped.swap(true, Ordering::SeqCst) {
            self.notify.notify_waiters();
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    pub async fn cancelled(&self) {
        if self.is_stopped() {
            return;
        }
        let notified = self.notify.notified();
        if self.is_stopped() {
            return;
        }
        notified.await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_hz_bounds() {
        assert!(ShareConfig::new(Edge::Right, 500).is_ok());
        assert!(ShareConfig::new(Edge::Left, 8000).is_ok());
        assert!(ShareConfig::new(Edge::Left, 124).is_err());
        assert!(ShareConfig::new(Edge::Right, 8001).is_err());
    }

    #[test]
    fn stop_handle_transitions_once() {
        let stop = StopHandle::new();
        assert!(!stop.is_stopped());
        stop.stop();
        assert!(stop.is_stopped());
    }
}

#[cfg(test)]
#[test]
fn one_reclaim_per_incoming_epoch_on_reliable_stream() {
    let mut stop = StopHandle::new();
    let (out, mut rx) = tokio::sync::mpsc::channel(2);
    assert!(!stop.remote_focus());
    stop.incoming.store(9, Ordering::Release);
    assert!(stop.remote_focus());
    stop.take_back(&out).unwrap();
    assert!(rx.try_recv().is_err());
    stop.handoff = true;
    stop.take_back(&out).unwrap();
    stop.take_back(&out).unwrap();
    let f = rx.try_recv().unwrap();
    assert_eq!(f, crate::Frame::reclaim(9));
    assert!(rx.try_recv().is_err());
    let screen = crate::Screen {
        width: 1080,
        height: 1920,
    };
    assert!(crate::Frame::parse(&f.bytes(), screen, true).is_err());
    assert_eq!(crate::Frame::parse(&f.bytes(), screen, false).unwrap(), f);
}
