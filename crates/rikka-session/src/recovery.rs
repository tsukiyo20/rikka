//! Input retries are scoped to a single live peer. The QUIC connection owns
//! unrelated streams (including files and display control) throughout.
use super::*;
use rikka_core::topology::Rect;

pub(super) type Geometry = (Option<Rect>, Option<Rect>);
pub(super) fn extent(displays: &[DisplayInfo]) -> Option<Rect> {
    // Native capture and injection include screens hidden from routing.
    displays.iter().map(DisplayInfo::rect).reduce(Rect::union)
}

#[derive(Default)]
pub(super) struct Recovery {
    pub waiting: Option<u64>,
    pub failure: Option<InputFailure>,
    attempts: u8,
}
impl Recovery {
    fn schedule(&mut self, generation: u64, stage: InputFailure) -> u64 {
        self.waiting = Some(generation);
        self.failure = Some(stage);
        self.attempts = self.attempts.saturating_add(1);
        (1u64 << (self.attempts - 1).min(5)).min(30)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionIncident {
    InputFailed {
        stage: InputFailure,
        attempt: u8,
        seconds: u64,
    },
    Retrying,
    Restored,
    GeometryChanged,
    LayoutSaveFailed,
    Disconnected(Disconnect),
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Disconnect {
    Timeout,
    Peer,
    ControlChannel,
    Transport,
}
impl Disconnect {
    pub(super) fn reason(conn: &quinn::Connection) -> Self {
        use quinn::ConnectionError::*;
        match conn.close_reason() {
            Some(TimedOut) => Self::Timeout,
            Some(ApplicationClosed(_) | ConnectionClosed(_)) => Self::Peer,
            Some(LocallyClosed) | None => Self::ControlChannel,
            _ => Self::Transport,
        }
    }
}

#[derive(Default)]
pub(super) struct Incidents {
    seq: u64,
    pub recent: std::collections::VecDeque<(u64, SessionIncident)>,
}
impl Incidents {
    pub fn push(&mut self, event: SessionIncident) {
        self.seq += 1;
        if self.recent.len() == 16 {
            self.recent.pop_front();
        }
        self.recent.push_back((self.seq, event));
    }
}

impl Hub {
    // A panicking worker cannot return its usual ShareEnded event. Only
    // recover the task that still owns this peer's current input generation.
    pub(super) fn failed_worker(&self, task: tokio::task::Id) -> Option<Event> {
        self.shares
            .iter()
            .find(|(_, s)| s.task == task)
            .map(|(id, s)| Event::ShareEnded(id.clone(), s.generation, InputFailure::Worker))
    }

    pub(super) fn retry_inputs(&mut self) {
        for a in self.live.values_mut() {
            if a.recovery.waiting.take().is_some() {
                self.incidents.push(SessionIncident::Retrying);
            }
            a.recovery.attempts = 0;
        }
    }

    /// Reuse the maintenance tick. Allow the 10s stream handshake and
    /// native hook startup to finish. Never spawn overlapping hooks:
    /// ShareEnded still owns cleanup, generation checks and backoff.
    pub(super) fn cancel_stalled_inputs(&self, now: Instant) {
        for share in self.shares.values() {
            if !share.restarting
                && !share.stop.is_stopped()
                && now.saturating_duration_since(share.started) >= Duration::from_secs(16)
                && !share.stop.ready.load(std::sync::atomic::Ordering::Acquire)
            {
                tracing::warn!(
                    generation = share.generation,
                    "input startup timed out; cancelling stalled input stream"
                );
                share.stop.stop();
            }
        }
    }

    pub(super) fn observe_ready(&mut self) {
        for (id, share) in &self.shares {
            if !share.stop.ready.load(std::sync::atomic::Ordering::Acquire) || share.restarting {
                continue;
            }
            if let Some(a) = self.live.get_mut(id) {
                if a.recovery.failure.take().is_some() {
                    self.incidents.push(SessionIncident::Restored);
                }
                if share.started.elapsed() >= Duration::from_secs(30) {
                    a.recovery.attempts = 0;
                }
            }
        }
    }

    pub(super) fn share_ended(
        &mut self,
        id: Id,
        n: u64,
        stage: InputFailure,
        tasks: &mut JoinSet<Event>,
    ) {
        let Some(share) = self.shares.remove(&id) else {
            return;
        };
        if share.restarting {
            return;
        }
        let Some(a) = self.live.get_mut(&id) else {
            return;
        };
        if a.conn.close_reason().is_some() {
            return;
        }
        if stage == InputFailure::IncompatibleProtocol {
            a.recovery.waiting = Some(n);
            a.recovery.failure = Some(stage);
            self.incidents.push(SessionIncident::InputFailed {
                stage,
                attempt: 1,
                seconds: 0,
            });
            return;
        }
        let seconds = a.recovery.schedule(n, stage);
        self.incidents.push(SessionIncident::InputFailed {
            stage,
            attempt: a.recovery.attempts,
            seconds,
        });
        tasks.spawn(async move {
            tokio::time::sleep(Duration::from_secs(seconds)).await;
            Event::RetryShare(id, n)
        });
    }
}

#[test]
fn retry_backoff_saturates() {
    let mut r = Recovery::default();
    for (i, seconds) in [1, 2, 4, 8, 16, 30, 30].into_iter().enumerate() {
        assert_eq!(r.schedule(i as u64, InputFailure::Ended), seconds);
    }
    for n in 7..300 {
        assert_eq!(r.schedule(n, InputFailure::Capture), 30);
    }
}

#[tokio::test]
async fn incompatible_protocol_peer_is_visible_and_never_dialed() -> Result<()> {
    let vault = Vault::new()?;
    let local = Arc::new(Local::with_app_version(
        "Mac".into(),
        "1.0.2".into(),
        vault.key()?,
    )?);
    let mut hub = Hub::new(vault, |_| Ok(()));
    let mut tasks = JoinSet::new();
    let peer_id = "ab".repeat(32);
    hub.found.insert(
        peer_id.clone(),
        Peer {
            id: peer_id.clone(),
            name: "NewerPC".into(),
            os: "windows".into(),
            protocol_version: wire::PROTOCOL_VERSION + 1,
            app_version: Some("2.0.0".into()),
            service: "rikka-newer._rikka._udp.local.".into(),
            addrs: vec![],
            cert: vec![],
        },
    );
    hub.dial(&local, peer_id.clone(), false, &mut tasks);
    assert!(hub.dialing.is_empty());
    assert!(tasks.is_empty());
    let snap = hub.snapshot(&local);
    let dev = snap.devices.iter().find(|d| d.id == peer_id).unwrap();
    assert_eq!(
        dev.state,
        State::IncompatibleProtocol {
            local: wire::PROTOCOL_VERSION,
            peer: wire::PROTOCOL_VERSION + 1,
        }
    );
    assert_eq!(dev.app_version.as_deref(), Some("2.0.0"));
    Ok(())
}
