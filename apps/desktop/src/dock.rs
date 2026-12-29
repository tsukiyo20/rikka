//! Only the main window owns the Dock tile. Drop targets and the file
//! island can stay open while the application lives in the menu bar.
use objc2::MainThreadMarker;
use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy as Policy};
use objc2_foundation::NSAppleEventManager;

use std::sync::atomic::{AtomicBool, Ordering};

static LOGIN_LAUNCH: AtomicBool = AtomicBool::new(false);

// Capture the opening Apple event on AppKit's thread. NSH builds the
// component on its engine thread, after the event may have expired.
pub fn observe_launch() {
    let block = block2::RcBlock::new(|_: std::ptr::NonNull<objc2_foundation::NSNotification>| {
        LOGIN_LAUNCH.store(is_login_event(), Ordering::Release);
    });
    // SAFETY: the center copies the block for this process-wide notification.
    let observer = unsafe {
        objc2_foundation::NSNotificationCenter::defaultCenter()
            .addObserverForName_object_queue_usingBlock(
                Some(objc2_app_kit::NSApplicationDidFinishLaunchingNotification),
                None,
                None,
                &block,
            )
    };
    std::mem::forget(observer);
}

pub fn launched_at_login() -> bool {
    LOGIN_LAUNCH.load(Ordering::Acquire)
}

fn is_login_event() -> bool {
    match objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
        let Some(event) = NSAppleEventManager::sharedAppleEventManager().currentAppleEvent() else {
            return false;
        };
        // kAEOpenApplication with keyAELaunchedAsLogInItem (AERegistry.h).
        // SAFETY: eventID and AEKeyword are UInt32, and the returned descriptor
        // is borrowed only for this null check.
        unsafe {
            let id: u32 = objc2::msg_send![&*event, eventID];
            if id != u32::from_be_bytes(*b"oapp") {
                return false;
            }
            let item: *mut objc2::runtime::AnyObject =
                objc2::msg_send![&*event, paramDescriptorForKeyword: u32::from_be_bytes(*b"lgit")];
            !item.is_null()
        }
    })) {
        Ok(val) => val,
        Err(exc) => {
            let detail = exc
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown Objective-C exception".into());
            tracing::error!(exception = %detail, "caught Objective-C exception in dock::is_login_event");
            false
        }
    }
}

pub fn set_visible(visible: bool) {
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Err(exc) = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            let main = MainThreadMarker::new().expect("main dispatch queue");
            let app = NSApplication::sharedApplication(main);
            let policy = if visible {
                Policy::Regular
            } else {
                Policy::Accessory
            };
            if app.activationPolicy() != policy {
                let _ = app.setActivationPolicy(policy);
            }
        })) {
            let detail = exc
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown Objective-C exception".into());
            tracing::error!(exception = %detail, "caught Objective-C exception in dock::set_visible");
        }
    });
}
