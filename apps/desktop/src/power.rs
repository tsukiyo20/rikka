//! Platform power-management hooks: keep background LAN sessions responsive
//! across display sleep (without blocking idle system sleep) and trigger an
//! immediate LAN rescan when the machine wakes up.
use rikka_session::Client;

#[cfg(target_os = "macos")]
pub fn init(client: &Client) {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        use block2::RcBlock;
        use objc2_app_kit::{
            NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification,
        };
        use objc2_foundation::{NSActivityOptions, NSNotification, NSProcessInfo, ns_string};
        use rikka_session::Command;
        use std::ptr::NonNull;

        // Disable App Nap throttling while still allowing macOS idle system sleep.
        let process = NSProcessInfo::processInfo();
        let activity = process.beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            ns_string!("Keep Rikka LAN input and clipboard sessions responsive"),
        );
        // Intentionally leaked for the lifetime of the process so App Nap stays off.
        std::mem::forget(activity);

        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: notifications are delivered on the workspace notification center;
        // the cloned `Client` handle is `Send + Sync` and `Command::Scan` is non-blocking.
        for name in unsafe {
            [
                NSWorkspaceDidWakeNotification,
                NSWorkspaceScreensDidWakeNotification,
            ]
        } {
            let wake_client = client.clone();
            let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                tracing::info!("macOS workspace wake notification received; triggering LAN rescan");
                wake_client.send(Command::Scan);
            });
            let observer = unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            };
            std::mem::forget(observer);
        }
    });
}

#[cfg(not(target_os = "macos"))]
pub fn init(_client: &Client) {}
