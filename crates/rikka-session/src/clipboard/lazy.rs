//! Native OS delayed-rendering clipboard for on-demand cross-screen file copy-paste.
//!
//! When a peer copies files, only a lightweight count/metadata announcement is
//! sent. The receiver registers a delayed file-list provider with the OS
//! clipboard so native right-click "Paste" and Ctrl+V / Cmd+V light up
//! immediately with zero bytes transferred. File bytes are streamed over QUIC
//! only if and when the user actually pastes.

use crate::Result;
use std::{
    path::PathBuf,
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use tokio::sync::Notify;

#[cfg(all(not(test), target_os = "macos"))]
#[path = "lazy_mac.rs"]
mod platform;
#[cfg(all(not(test), windows))]
#[path = "lazy_win.rs"]
mod platform;

struct Shared {
    demand: Notify,
    cancelled: AtomicBool,
    result: Mutex<Option<Option<Vec<PathBuf>>>>,
    changed: Condvar,
}

/// Handle held by the native OS clipboard provider (`WM_RENDERFORMAT` on
/// Windows, `NSPasteboardItemDataProvider` on macOS).
#[derive(Clone)]
pub(crate) struct ClipPromise {
    #[allow(dead_code)]
    count: usize,
    shared: Arc<Shared>,
}

/// Sender-side completion guard paired with a [`ClipPromise`].
/// Dropping it without calling [`finish`](Self::finish) unblocks any waiting
/// OS paste call with `None`.
pub(crate) struct ClipCompletion {
    shared: Arc<Shared>,
}

impl ClipPromise {
    pub(crate) fn pair(count: usize) -> (Self, ClipCompletion) {
        let shared = Arc::new(Shared {
            demand: Notify::new(),
            cancelled: AtomicBool::new(false),
            result: Mutex::new(None),
            changed: Condvar::new(),
        });
        (
            Self {
                count: count.max(1),
                shared: shared.clone(),
            },
            ClipCompletion { shared },
        )
    }

    #[allow(dead_code)]
    pub(crate) fn count(&self) -> usize {
        self.count
    }

    /// Signals that the user replaced the local clipboard, so the waiting
    /// remote offer can close cleanly without transferring any bytes.
    pub(crate) fn cancel(&self) {
        let _guard = self.shared.result.lock().ok();
        self.shared.cancelled.store(true, Ordering::Release);
        self.shared.changed.notify_all();
        self.shared.demand.notify_one();
    }

    /// Called by the OS clipboard callback when the user actually triggers
    /// Paste (right-click Paste or Ctrl+V / Cmd+V). Blocks until the files
    /// finish downloading and verifying, caching the result for multi-item
    /// callbacks.
    pub(crate) fn materialize(&self) -> Option<Vec<PathBuf>> {
        self.wait_for_files(Duration::from_secs(2))
    }
    fn wait_for_files(&self, budget: Duration) -> Option<Vec<PathBuf>> {
        if self.shared.cancelled.load(Ordering::Acquire) {
            return None;
        }
        self.shared.demand.notify_one();
        let guard = self.shared.result.lock().ok()?;
        let (result, _) = self
            .shared
            .changed
            .wait_timeout_while(guard, budget, |r| {
                r.is_none() && !self.shared.cancelled.load(Ordering::Acquire)
            })
            .ok()?;
        if self.shared.cancelled.load(Ordering::Acquire) {
            return None;
        }
        result.clone().flatten()
    }
}

impl ClipCompletion {
    pub(crate) fn is_cancelled(&self) -> bool {
        self.shared.cancelled.load(Ordering::Acquire)
    }

    pub(crate) async fn wait_demand(&self) -> bool {
        if self.is_cancelled() {
            return false;
        }
        self.shared.demand.notified().await;
        !self.is_cancelled()
    }

    pub(crate) fn finish(&self, paths: Option<Vec<PathBuf>>) {
        if let Ok(mut slot) = self.shared.result.lock()
            && slot.is_none()
        {
            *slot = Some(paths);
            self.shared.changed.notify_all();
        }
    }
}

impl Drop for ClipCompletion {
    fn drop(&mut self) {
        self.finish(None);
    }
}

#[cfg(test)]
static TEST_PROMISE: Mutex<Option<ClipPromise>> = Mutex::new(None);

#[cfg(test)]
pub(crate) fn take_test_promise() -> Option<ClipPromise> {
    TEST_PROMISE.lock().unwrap().take()
}

/// Registers a delayed-rendering file clipboard entry with the native OS and
/// records the resulting clipboard revision in the anti-echo guard.
pub(crate) fn install_lazy_files(promise: ClipPromise) -> Result<u64> {
    #[cfg(test)]
    {
        *TEST_PROMISE.lock().unwrap() = Some(promise);
        Ok(0)
    }
    #[cfg(all(not(test), any(windows, target_os = "macos")))]
    {
        #[cfg(target_os = "macos")]
        let _pb = super::PASTEBOARD_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let _lock = super::IMPORT.lock().unwrap();
        let rev = platform::install(promise)?;
        drop(_lock);
        super::record_file_import(rev);
        Ok(rev)
    }
    #[cfg(all(not(test), not(any(windows, target_os = "macos"))))]
    {
        let _ = promise;
        Ok(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slow_render_returns_control_and_later_reads_reuse_download() {
        let (p, c) = ClipPromise::pair(1);
        assert!(p.wait_for_files(Duration::from_millis(5)).is_none());
        let paths = vec![PathBuf::from("sample")];
        c.finish(Some(paths.clone()));
        assert_eq!(p.materialize(), Some(paths));
    }
    #[test]
    fn promise_cancel_unblocks_and_returns_none() {
        let (promise, completion) = ClipPromise::pair(2);
        assert_eq!(promise.count(), 2);
        promise.cancel();
        assert!(completion.is_cancelled());
        assert!(promise.materialize().is_none());
    }

    #[test]
    fn promise_materialize_caches_verified_paths() {
        let (promise, completion) = ClipPromise::pair(1);
        let worker = {
            let p = promise.clone();
            std::thread::spawn(move || p.materialize())
        };
        let expected = vec![PathBuf::from("/tmp/demo.txt")];
        completion.finish(Some(expected.clone()));
        assert_eq!(worker.join().unwrap(), Some(expected.clone()));
        // Repeated OS callbacks hit the cached result immediately.
        assert_eq!(promise.materialize(), Some(expected));
    }

    #[test]
    fn dropping_completion_unblocks_waiters_with_none() {
        let (promise, completion) = ClipPromise::pair(1);
        let worker = {
            let p = promise.clone();
            std::thread::spawn(move || p.materialize())
        };
        drop(completion);
        assert!(worker.join().unwrap().is_none());
    }
}
