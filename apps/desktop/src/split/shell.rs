//! One owner for tray, hotkeys, drop targets, overlays and scheduled checks.
//! Only coarse shell state and explicit actions cross the socket.
use super::*;
use crate::{Tab, pages::files::IslandController};
use nsh_core::prelude::*;
use serde::{Deserialize, Serialize};
use std::sync::{LazyLock, Mutex};
use tokio::sync::{mpsc, watch};

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub(crate) enum Page {
    #[default]
    Open,
    Devices,
    Files,
    General,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize, PartialEq)]
pub(crate) struct Status {
    launch: (u64, Page),
    island: bool,
    conflict: bool,
    #[cfg(feature = "release-updates")]
    updates: crate::updates::schedule::Status,
}

#[derive(Serialize, Deserialize, Debug)]
pub(crate) enum Action {
    Island,
    Refresh,
    Opened(u64),
    #[cfg(feature = "release-updates")]
    Update(crate::updates::schedule::Action),
}

pub(super) static STATUS: LazyLock<watch::Sender<Status>> =
    LazyLock::new(|| watch::channel(Status::default()).0);
static ACTIONS: OnceLock<mpsc::UnboundedSender<Action>> = OnceLock::new();
static QUEUED: Mutex<Option<Page>> = Mutex::new(None);

pub(super) fn receive(action: Action) {
    // Acknowledge directly on the socket reader. Do not put the receipt
    // behind work on the NSH thread while AppKit is reaping this child.
    if let Action::Opened(id) = action {
        if super::probe::slow_ack() {
            thread::sleep(std::time::Duration::from_millis(900));
            eprintln!("P3_ACK {id}");
        }
        acknowledged(id);
        return;
    }
    if let Some(tx) = ACTIONS.get() {
        let _ = tx.send(action);
    }
}

pub(crate) fn show(page: Page) {
    if option_env!("RIKKA_P0").is_some() {
        eprintln!("P2_REQUEST {page:?}");
    }
    dispatch2::DispatchQueue::main().exec_async(move || request(page));
}

pub(super) fn request(page: Page) {
    if EXITING.load(Ordering::Acquire) {
        return;
    }
    // Publish the pending request before a running child can acknowledge it.
    {
        let mut pending = QUEUED.lock().unwrap();
        *pending = Some(page);
        STATUS.send_modify(|s| s.launch = (s.launch.0.wrapping_add(1), page));
    }
    open_or_log();
}

pub(super) fn acknowledged(id: u64) {
    let mut pending = QUEUED.lock().unwrap();
    if STATUS.borrow().launch.0 == id {
        *pending = None;
    }
}

pub(super) fn reaped(success: bool) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        UI_PID.store(0, Ordering::Release);
        #[cfg(feature = "release-updates")]
        receive(Action::Update(crate::updates::schedule::Action::Busy(
            false,
        )));
        let pending = QUEUED.lock().unwrap().take();
        if option_env!("RIKKA_P0").is_some() {
            eprintln!("P2_REAP {success} {pending:?}");
        }
        if success && pending.is_some() && !EXITING.load(Ordering::Acquire) {
            open_or_log();
        }
    });
}

pub(crate) fn bind(island: IslandController, tab: Signal<Tab>) {
    if let Some(proxy) = crate::CLIENT.get() {
        let mut rx = proxy.status.clone();
        spawn(async move {
            let mut last = None;
            loop {
                // A closing UI cannot fulfill a reopen. Leave the request
                // pending for the next child, even during native teardown.
                if EXITING.load(Ordering::Acquire) {
                    break;
                }
                let value = rx.borrow_and_update().clone();
                let (id, page) = value.launch;
                if last != Some(id) {
                    match page {
                        Page::Open => (),
                        Page::Devices => tab.set(Tab::Devices),
                        Page::Files => tab.set(Tab::Files),
                        Page::General => tab.set(Tab::General),
                    }
                    if option_env!("RIKKA_P0").is_some() {
                        eprintln!("P2_PAGE {page:?}");
                    }
                    proxy.action(Action::Opened(id));
                    last = Some(id);
                }
                island.mirror(value.island, value.conflict);
                #[cfg(feature = "release-updates")]
                crate::updates::schedule::mirror(value.updates);
                if rx.changed().await.is_err() {
                    break;
                }
            }
        });
        return;
    }
    let Some(core) = CORE.get() else {
        return;
    };
    let (tx, mut rx) = mpsc::unbounded_channel();
    ACTIONS.set(tx).unwrap();
    spawn(async move {
        while let Some(action) = rx.recv().await {
            match action {
                Action::Island => island.toggle(),
                Action::Refresh => crate::monitors::refresh(),
                Action::Opened(id) => acknowledged(id),
                #[cfg(feature = "release-updates")]
                Action::Update(a) => crate::updates::schedule::apply(a),
            }
        }
    });
    effect(move || {
        let open = island.is_open();
        let conflict = island.has_conflict();
        #[cfg(feature = "release-updates")]
        let updates = crate::updates::schedule::status();
        STATUS.send_if_modified(|s| {
            let next = Status {
                launch: s.launch,
                island: open,
                conflict,
                #[cfg(feature = "release-updates")]
                updates,
            };
            if *s == next {
                return false;
            }
            *s = next;
            true
        });
    });
    let session = core.snapshot();
    if needs_window(
        crate::dock::launched_at_login() || super::probe::login(),
        &session,
    ) {
        show(Page::Open);
    }
}

fn needs_window(login: bool, s: &rikka_session::Snapshot) -> bool {
    !login || s.recovery || s.review_permissions || s.permissions_unsaved || s.service_stopped
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn login_is_quiet_unless_recovery_or_permission_review_is_needed() {
        let mut s = rikka_session::Snapshot::default();
        assert!(needs_window(false, &s));
        assert!(!needs_window(true, &s));
        s.review_permissions = true;
        assert!(needs_window(true, &s));
        s.review_permissions = false;
        s.recovery = true;
        assert!(needs_window(true, &s));
    }
    #[test]
    fn stale_ack_cannot_cancel_a_newer_page_request() {
        STATUS.send_modify(|s| s.launch = (8, Page::Files));
        *QUEUED.lock().unwrap() = Some(Page::Files);
        acknowledged(7);
        assert_eq!(*QUEUED.lock().unwrap(), Some(Page::Files));
        acknowledged(8);
        assert!(QUEUED.lock().unwrap().is_none());
    }
}
