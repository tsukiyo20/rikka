//! Continuous drops use one ordered stream per physical gesture. File bytes
//! alone never authorize a drop. The source must commit on that same stream.
use super::*;
use std::sync::atomic::AtomicU8;

const PENDING: u8 = 0;
const TRACKING: u8 = 1;
const RELEASED: u8 = 2;
const CANCELLED: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DragState {
    Held,
    Released,
    Cancelled,
}

#[derive(Clone)]
pub struct DragTicket {
    state: Arc<AtomicU8>,
    pub(super) promise: Option<FilePromise>,
    focused: Arc<dyn Fn() -> bool + Send + Sync>,
    rejected: Arc<AtomicBool>,
    notify: Arc<tokio::sync::Notify>,
    epoch: u64,
}
impl std::fmt::Debug for DragTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("DragTicket").field(&self.epoch).finish()
    }
}
impl PartialEq for DragTicket {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.state, &other.state)
    }
}
impl Eq for DragTicket {}
impl DragTicket {
    pub(super) fn new(
        focused: Arc<dyn Fn() -> bool + Send + Sync>,
        epoch: u64,
        rejected: Arc<AtomicBool>,
        notify: Arc<tokio::sync::Notify>,
    ) -> Self {
        Self {
            promise: None,
            state: Arc::new(AtomicU8::new(PENDING)),
            rejected,
            notify,
            focused,
            epoch,
        }
    }
    pub fn promise(&self) -> Option<&FilePromise> {
        self.promise.as_ref()
    }
    pub fn state(&self) -> DragState {
        if !(self.focused)() {
            return DragState::Cancelled;
        }
        match self.state.load(Ordering::Acquire) {
            PENDING | TRACKING => DragState::Held,
            RELEASED => DragState::Released,
            _ => DragState::Cancelled,
        }
    }
    pub fn claim(&self) -> bool {
        self.state() == DragState::Held
            && self
                .state
                .compare_exchange(PENDING, TRACKING, Ordering::AcqRel, Ordering::Acquire)
                .is_ok()
    }
    pub fn cancel(&self) {
        if self.state.swap(CANCELLED, Ordering::AcqRel) == RELEASED {
            self.rejected.store(true, Ordering::Release);
            self.notify.notify_one();
        }
    }
    pub(super) fn release(&self) -> bool {
        let armed = self
            .state
            .compare_exchange(TRACKING, RELEASED, Ordering::AcqRel, Ordering::Acquire)
            .is_ok();
        if !armed {
            self.cancel();
        }
        armed && self.state() == DragState::Released
    }
}
pub(super) struct Pending(pub DragTicket);
impl Drop for Pending {
    fn drop(&mut self) {
        if self.0.state.load(Ordering::Acquire) != RELEASED {
            self.0.cancel()
        }
    }
}

pub(super) fn permits(stop: &StopHandle, sending: bool) -> bool {
    if sending {
        stop.can_send()
    } else {
        !stop.is_stopped() && !stop.block_receive.load(Ordering::Acquire)
    }
}

impl Hub {
    pub(crate) fn sync_drags(&mut self) {
        let mut start = Vec::new();
        let edge_drag = self.vault.options.edge_drag_drop;
        for (id, a) in &mut self.live {
            let local_continuous = self
                .vault
                .options
                .drop_destinations
                .get(id)
                .map_or(edge_drag, |d| *d == DropDestination::Continuous);
            let authorized = (a.direct.enabled || (edge_drag && a.files))
                && a.direct.continuous
                && local_continuous
                && self.shares.contains_key(id);
            if self.files.get(id).is_some_and(|job| {
                matches!(job.mode, DRAG | LAZY)
                    && job.running()
                    && (!authorized
                        || !self
                            .shares
                            .get(id)
                            .is_some_and(|s| permits(&s.stop, job.sending)))
            }) {
                self.files.remove(id);
            }
            let active = authorized
                && a.direct.hover
                && self
                    .shares
                    .get(id)
                    .is_some_and(|s| s.stop.drop_zone().is_some());
            if !active {
                a.direct.uris = None;
                if self.files.get(id).is_some_and(|j| j.release.is_some()) {
                    self.files.remove(id);
                }
                continue;
            }
            let epoch = self.shares[id]
                .stop
                .drop_target
                .crossing
                .load(Ordering::Acquire);
            if epoch != 0
                && let Some(uris) = a.direct.uris.take()
                && !uris.is_empty()
            {
                tracing::info!(
                    peer = %id,
                    epoch,
                    uris = uris.len(),
                    "starting continuous cross-screen file drag"
                );
                start.push((id.clone(), Start::Drag(epoch, uris)));
            }
        }
        for (id, gesture) in start {
            self.start_file(id, gesture);
        }
    }
    pub(crate) fn finish_drag(&mut self, id: &Id, action: &FileAction) -> bool {
        let FileAction::EdgeDrop(n, urls) = action else {
            return false;
        };
        let Some(job) = self.files.get_mut(id).filter(|j| j.generation == *n) else {
            return false;
        };
        let Some((expected, commit)) = job.release.take() else {
            return false;
        };
        if urls == &expected {
            let _ = commit.send(());
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn ticket() -> DragTicket {
        DragTicket {
            promise: None,
            state: Arc::new(AtomicU8::new(PENDING)),
            rejected: Default::default(),
            notify: Default::default(),
            focused: Arc::new(|| true),
            epoch: 1,
        }
    }

    #[test]
    fn only_a_tracking_session_can_commit() {
        let active = ticket();
        assert!(active.claim());
        assert!(!active.clone().claim());
        assert_eq!(active.state(), DragState::Held);
        assert!(active.release());
        assert_eq!(active.state(), DragState::Released);
        active.cancel();
        assert!(active.rejected.load(Ordering::Acquire));
        let early = ticket();
        assert!(!early.release());
        assert!(!early.claim());
        assert_eq!(early.state(), DragState::Cancelled);
    }
    #[test]
    fn interrupted_stream_cancels_the_native_loop() {
        let active = ticket();
        assert!(active.claim());
        drop(Pending(active.clone()));
        assert_eq!(active.state(), DragState::Cancelled);
        assert!(!active.release());
    }
}
