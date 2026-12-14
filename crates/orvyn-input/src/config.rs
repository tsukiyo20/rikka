use crate::Result;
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
        if cfg!(windows) {
            Self::Left
        } else {
            Self::Right
        }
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
}

impl StopHandle {
    pub fn new() -> Self {
        Self::default()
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
