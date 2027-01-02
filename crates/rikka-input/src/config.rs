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

/// Marker tag attached to synthetic events injected by Rikka so local capture
/// hooks ignore them and never echo injected motion back over the network.
pub const INJECTED_TAG: u64 = 0x5249_4B4B_4101;

pub const MIN_HZ: u32 = 125;
pub const MAX_HZ: u32 = 8000;
pub const DEFAULT_HZ: u32 = 500;

/// Optional modifier key that must be held to cross a screen edge.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EdgeModifier {
    #[default]
    None,
    Ctrl,
    Alt,
    Shift,
    Meta,
}

impl EdgeModifier {
    pub const fn to_u8(self) -> u8 {
        match self {
            Self::None => 0,
            Self::Ctrl => 1,
            Self::Alt => 2,
            Self::Shift => 3,
            Self::Meta => 4,
        }
    }

    pub const fn from_u8(v: u8) -> Self {
        match v {
            1 => Self::Ctrl,
            2 => Self::Alt,
            3 => Self::Shift,
            4 => Self::Meta,
            _ => Self::None,
        }
    }
}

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

pub type AudioDatagramSink = Arc<dyn Fn(&[u8]) + Send + Sync>;

/// Cooperative cancellation handle shared between sync capture threads and
/// async transport tasks so stopping input sharing never drops the QUIC link.
pub type PeerSwitchChord = (Option<String>, crate::SwitchChord);

#[derive(Clone, Default)]
pub struct StopHandle {
    pub drop_target: Arc<DropTarget>,
    pub drop_changed: Arc<Notify>,
    stopped: Arc<AtomicBool>,
    notify: Arc<Notify>,
    pub focus: Focus,
    pub block_send: Arc<AtomicBool>,
    pub block_receive: Arc<AtomicBool>,
    pub(crate) replies: Arc<std::sync::OnceLock<tokio::sync::mpsc::WeakSender<crate::Frame>>>,
    pub routes: Arc<std::sync::RwLock<Option<Routes>>>,
    pub rate: Arc<std::sync::atomic::AtomicU32>,
    /// True when transport telemetry detects packet loss (`>= 0.5%`) or Wi-Fi
    /// jitter (`>= 6 ms`), enabling adaptive 2 ms redundant resend of the latest
    /// absolute `MOVE` datagram (idempotently deduplicated by `Gate` seq).
    pub motion_redundancy: Arc<AtomicBool>,
    pub(crate) fullscreen: Arc<AtomicBool>,
    pub(crate) fullscreen_changed: Arc<Notify>,
    /// One atomic snapshot of the dwell duration or DOUBLE_BUMP.
    pub edge_delay_ms: Arc<std::sync::atomic::AtomicU16>,
    /// Encoded [`EdgeModifier`] that must be held to cross (`0` = none).
    pub edge_modifier: Arc<std::sync::atomic::AtomicU8>,
    #[cfg(target_os = "macos")]
    pub(crate) exit_trace: Arc<std::sync::Mutex<Option<crate::mac::cursor::Exit>>>,
    #[cfg(target_os = "macos")]
    pub(crate) exit_target: Arc<std::sync::Mutex<Option<(f64, f64)>>>,
    pub(crate) wake: Arc<crate::wake::Wake>,
    pub(crate) locked: Arc<AtomicBool>,
    pub inject_us: Arc<std::sync::atomic::AtomicU32>,
    pub ready: Arc<AtomicBool>,
    pub input_ready: Arc<Notify>,
    pub mac_shortcuts: Arc<AtomicBool>,
    pub invert_scroll: Arc<AtomicBool>,
    pub key_remaps: Arc<std::sync::RwLock<Vec<crate::KeyRemap>>>,
    pub switch_chord: Arc<std::sync::RwLock<Option<crate::SwitchChord>>>,
    /// Per-peer direct switch chords: `None` exits back to local, `Some(peer_id)` switches to that peer.
    pub peer_chords: Arc<std::sync::RwLock<Vec<PeerSwitchChord>>>,
    pub peer_switch_trigger: Option<Arc<dyn Fn(String) + Send + Sync>>,
    pub kvm_chord: Arc<std::sync::RwLock<Option<crate::SwitchChord>>>,
    pub kvm_trigger: Option<Arc<dyn Fn() + Send + Sync>>,
    /// Non-blocking sink for audio datagrams (`0xA1` magic) sharing the QUIC connection.
    pub on_audio_datagram: Option<AudioDatagramSink>,
    pub keyboard: Arc<AtomicBool>,
    pub game: Arc<AtomicBool>,
    pub auto_game: Arc<AtomicBool>,
    pub in_game: Arc<AtomicBool>,
    pub handoff: bool,
    pub extended_keys: bool,
    pub extended_mouse: bool,
    pub extended_gestures: bool,
    pub forward_gestures: Arc<AtomicBool>,
    pub peer_mac: bool,
    pub(crate) incoming: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) reclaim: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) returning: Arc<std::sync::atomic::AtomicU64>,
    pub(crate) preempt: Arc<AtomicBool>,
    pub(crate) force_enter: Arc<AtomicBool>,
    pub peer_drag: Arc<AtomicBool>,
    pub engaged: Arc<AtomicBool>,
}

impl StopHandle {
    pub fn new() -> Self {
        Self::default()
    }

    pub const DOUBLE_BUMP: u16 = u16::MAX;

    pub fn can_send(&self) -> bool {
        !self.is_stopped() && !self.block_send.load(Ordering::Acquire)
    }
    /// Programmatically hand off focus to this peer (e.g. via a global switch hotkey).
    pub fn trigger_enter(&self) {
        if self.can_send() && self.ready.load(Ordering::Acquire) {
            self.force_enter.store(true, Ordering::Release);
            self.wake.signal();
        }
    }
    /// Invoke the registered KVM switch callback when the KVM hotkey is
    /// intercepted during remote keyboard capture.
    pub(crate) fn trigger_kvm(&self) {
        if let Some(cb) = &self.kvm_trigger {
            cb();
        }
    }
    /// Invoke the registered direct peer switch callback when a peer-specific
    /// hotkey is intercepted during remote keyboard capture.
    pub(crate) fn trigger_peer_switch(&self, peer_id: String) {
        if let Some(cb) = &self.peer_switch_trigger {
            cb(peer_id);
        }
    }
    pub(crate) fn reply(&self) -> Result<tokio::sync::mpsc::Sender<crate::Frame>> {
        if !self.handoff {
            return Err("peer cannot relinquish focus".into());
        }
        self.replies
            .get()
            .and_then(|tx| tx.upgrade())
            .ok_or_else(|| "input stream unavailable".into())
    }
    // The gate still consumes a rejected epoch through EXIT. Its events never
    // reach the OS, and the next ENTER can reuse the authenticated stream.
    pub(crate) async fn admit(&self, epoch: u64) -> Result<Option<crate::routing::Lease>> {
        if !self.block_receive.load(Ordering::Acquire) {
            if let Some(lease) = self.focus.acquire_for(self) {
                self.incoming.store(epoch, Ordering::Release);
                self.engaged.store(true, Ordering::Release);
                return Ok(Some(lease));
            }
            if self.focus.preempt(self) {
                let deadline = tokio::time::Instant::now() + std::time::Duration::from_millis(150);
                loop {
                    let notified = self.focus.released().notified();
                    if self.block_receive.load(Ordering::Acquire) || self.is_stopped() {
                        break;
                    }
                    if let Some(lease) = self.focus.acquire_for(self) {
                        self.incoming.store(epoch, Ordering::Release);
                        self.engaged.store(true, Ordering::Release);
                        return Ok(Some(lease));
                    }
                    tokio::select! {
                        biased;
                        _ = self.cancelled() => return Ok(None),
                        _ = notified => {}
                        _ = tokio::time::sleep_until(deadline) => break,
                    }
                }
            }
        }
        self.reply()?.try_send(crate::Frame::reclaim(epoch))?;
        Ok(None)
    }
    pub(crate) fn revoke_if_blocked(&self) -> Result<()> {
        if self.block_receive.load(Ordering::Acquire) && self.incoming.load(Ordering::Acquire) != 0
        {
            self.take_back(&self.reply()?)?;
        }
        Ok(())
    }

    /// Snapshot-only direction hint. Never used to authorize input.
    pub fn receiving_input(&self) -> bool {
        self.incoming.load(Ordering::Acquire) != 0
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
    pub fn set_fullscreen(&self, enabled: bool) {
        if self.fullscreen.swap(enabled, Ordering::AcqRel) != enabled {
            self.fullscreen_changed.notify_one();
        }
    }
    pub(crate) fn mark_ready(&self) {
        self.ready.store(true, Ordering::Release);
        if self.is_stopped() {
            self.ready.store(false, Ordering::Release);
        } else {
            self.input_ready.notify_one();
        }
    }
    pub fn stop(&self) {
        if !self.stopped.swap(true, Ordering::SeqCst) {
            self.ready.store(false, Ordering::Release);
            self.notify.notify_waiters();
            self.wake.signal();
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
    assert!(stop.receiving_epoch(9));
    assert!(!stop.receiving_epoch(8));
    stop.take_back(&out).unwrap();
    assert!(rx.try_recv().is_err());
    stop.handoff = true;
    stop.take_back(&out).unwrap();
    stop.take_back(&out).unwrap();
    assert!(!stop.receiving_epoch(9));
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

#[tokio::test]
async fn contention_and_permission_revoke_return_only_the_matching_epoch() {
    let mut a = StopHandle::new();
    let mut b = StopHandle::new();
    b.focus = a.focus.clone();
    // `a` does not support handoff so preemption cannot reclaim it.
    a.handoff = false;
    b.handoff = true;
    let (tx, mut rx) = tokio::sync::mpsc::channel(4);
    assert!(b.replies.set(tx.downgrade()).is_ok());
    let first = a.admit(1).await.unwrap().unwrap();
    assert!(b.admit(2).await.unwrap().is_none());
    assert_eq!(rx.try_recv().unwrap(), crate::Frame::reclaim(2));
    assert!(!b.remote_focus() && a.remote_focus());
    drop(first);
    b.block_receive.store(true, Ordering::Release);
    assert!(b.admit(3).await.unwrap().is_none());
    assert_eq!(rx.try_recv().unwrap(), crate::Frame::reclaim(3));
    b.block_receive.store(false, Ordering::Release);
    let _second = b.admit(4).await.unwrap().unwrap();
    b.block_receive.store(true, Ordering::Release);
    b.revoke_if_blocked().unwrap();
    b.revoke_if_blocked().unwrap();
    assert_eq!(rx.try_recv().unwrap(), crate::Frame::reclaim(4));
    assert!(rx.try_recv().is_err());
}

#[tokio::test]
async fn incoming_peer_preempts_existing_incoming_focus_holder() {
    let mut holder = StopHandle::new();
    let mut newcomer = StopHandle::new();
    newcomer.focus = holder.focus.clone();
    holder.handoff = true;
    newcomer.handoff = true;
    let (holder_tx, mut holder_rx) = tokio::sync::mpsc::channel(4);
    let (newcomer_tx, mut newcomer_rx) = tokio::sync::mpsc::channel(4);
    assert!(holder.replies.set(holder_tx.downgrade()).is_ok());
    assert!(newcomer.replies.set(newcomer_tx.downgrade()).is_ok());

    assert!(!holder.receiving_input());
    let holder_lease = holder.admit(10).await.unwrap().unwrap();
    assert!(holder.receiving_input());
    let release_task = tokio::spawn(async move {
        let frame = holder_rx.recv().await.unwrap();
        assert_eq!(frame, crate::Frame::reclaim(10));
        holder.incoming.store(0, Ordering::Release);
        assert!(!holder.receiving_input());
        holder.engaged.store(false, Ordering::Release);
        drop(holder_lease);
    });

    let newcomer_lease = newcomer.admit(20).await.unwrap();
    release_task.await.unwrap();
    assert!(newcomer_lease.is_some());
    assert!(newcomer.remote_focus());
    assert!(newcomer_rx.try_recv().is_err());
}

#[tokio::test]
async fn incoming_peer_preempts_outgoing_capture_holder() {
    let outgoing = StopHandle::new();
    let mut newcomer = StopHandle::new();
    newcomer.focus = outgoing.focus.clone();
    newcomer.handoff = true;
    let (newcomer_tx, mut newcomer_rx) = tokio::sync::mpsc::channel(4);
    assert!(newcomer.replies.set(newcomer_tx.downgrade()).is_ok());

    let outgoing_lease = outgoing.focus.acquire_for(&outgoing).unwrap();
    outgoing.engaged.store(true, Ordering::Release);

    let outgoing_clone = outgoing.clone();
    let release_task = tokio::spawn(async move {
        while !outgoing_clone.preempt.load(Ordering::Acquire) {
            tokio::task::yield_now().await;
        }
        outgoing_clone.engaged.store(false, Ordering::Release);
        drop(outgoing_lease);
    });

    let newcomer_lease = newcomer.admit(30).await.unwrap();
    release_task.await.unwrap();
    assert!(newcomer_lease.is_some());
    assert!(newcomer_rx.try_recv().is_err());
}

/// Shared with the UI. No OS clipboard calls or file I/O in input hooks.
#[derive(Default)]
pub struct DropTarget {
    pub crossing: std::sync::atomic::AtomicU64,
    pub enabled: AtomicBool,
    pub hovered: AtomicBool,
    zone: std::sync::Mutex<Option<rikka_core::topology::Rect>>,
}
impl StopHandle {
    pub fn receiving_epoch(&self, epoch: u64) -> bool {
        epoch != 0
            && !self.is_stopped()
            && !self.block_receive.load(Ordering::Acquire)
            && self.incoming.load(Ordering::Acquire) == epoch
            && self.reclaim.load(Ordering::Acquire) != epoch
    }
    pub fn drop_zone(&self) -> Option<rikka_core::topology::Rect> {
        if !self.can_send() || !self.drop_target.enabled.load(Ordering::Acquire) {
            return None;
        }
        *self.drop_target.zone.lock().ok()?
    }
    pub fn enable_file_drop(&self, enabled: bool) {
        if self.drop_target.enabled.swap(enabled, Ordering::AcqRel) && !enabled {
            self.drop_target.hovered.store(false, Ordering::Release);
            self.drag_point(None);
        }
    }
    /// Report a physical drag from the native input backend. None withdraws the target.
    pub fn drag_point(&self, point: Option<(i32, i32)>) {
        let next = point
            .filter(|_| {
                self.can_send()
                    && self.drop_target.enabled.load(Ordering::Acquire)
                    && !(self.fullscreen.load(Ordering::Relaxed)
                        && self.locked.load(Ordering::Relaxed))
            })
            .and_then(|p| self.routes.try_read().ok()?.as_ref()?.drop_zone(p));
        if let Ok(mut zone) = self.drop_target.zone.try_lock() {
            // Keep the active edge drop target stationary once armed while the
            // user approaches or moves along the same shared seam; recreating or
            // resetting `crossing`/`hovered` on every pixel breaks OLE DragEnter.
            if zone.is_some() && next.is_some() {
                return;
            }
            if *zone != next {
                *zone = next;
                self.drop_target.crossing.store(0, Ordering::Release);
                self.drop_target.hovered.store(false, Ordering::Release);
                self.drop_changed.notify_one();
            }
        }
    }
}
