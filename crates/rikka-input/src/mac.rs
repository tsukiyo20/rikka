//! Shared CoreGraphics bindings, display geometry and modifier flags.
use crate::{
    Result,
    config::{INJECTED_TAG, ShareConfig, StopHandle},
    protocol::*,
};
use crate::{capture::Capture, routing::Routes};
use core_foundation::{
    base::TCFType,
    mach_port::{CFMachPort, CFMachPortInvalidate, CFMachPortRef},
    runloop::{CFRunLoop, kCFRunLoopDefaultMode},
};
use core_graphics::{
    display::CGDisplay,
    event::{CGEventType as E, EventField as Field},
    geometry::CGPoint,
};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

// The high-level event tap wrapper passes through events on None. An active
// filter must return a null event to suppress a mouse action on the Mac.
pub(super) type Event = *mut c_void;
type Callback = unsafe extern "C" fn(*mut c_void, u32, Event, *mut c_void) -> Event;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        location: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: Callback,
        info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(port: CFMachPortRef, enable: bool);
    fn CGEventTapIsEnabled(port: CFMachPortRef) -> bool;
    fn CGEventCreate(source: *mut c_void) -> Event;
    fn CGEventGetLocation(event: Event) -> CGPoint;
    fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: Event, field: u32, value: i64);
    fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        position: CGPoint,
        mouse_button: u32,
    ) -> Event;
    fn CGEventCreateScrollWheelEvent(
        source: *mut c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
        ...
    ) -> Event;
    fn CGEventCreateKeyboardEvent(source: *mut c_void, key: u16, down: bool) -> Event;
    fn CGEventGetFlags(event: Event) -> u64;
    fn CGEventSetType(event: Event, kind: u32);
    fn CGEventSetFlags(event: Event, flags: u64);
    fn CGEventPost(tap: u32, event: Event);
    fn CGDisplayHideCursor(display: u32) -> i32;
    fn CGDisplayShowCursor(display: u32) -> i32;
    fn CGGetOnlineDisplayList(
        max_displays: u32,
        online_displays: *mut u32,
        display_count: *mut u32,
    ) -> i32;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXIsProcessTrustedWithOptions(options: core_foundation::dictionary::CFDictionaryRef)
    -> bool;
    static kAXTrustedCheckOptionPrompt: core_foundation::string::CFStringRef;
}

/// Ask on behalf of the running process, never during polling or startup.
pub fn request_input_access() {
    use core_foundation::{boolean::CFBoolean, dictionary::CFDictionary, string::CFString};
    // SAFETY: ApplicationServices owns the constant, and the dictionary
    // stays alive for this call. The asynchronous prompt requires a later recheck.
    unsafe {
        let key = CFString::wrap_under_get_rule(kAXTrustedCheckOptionPrompt);
        let options = CFDictionary::from_CFType_pairs(&[(key, CFBoolean::true_value())]);
        AXIsProcessTrustedWithOptions(options.as_concrete_TypeRef());
    }
}

pub fn preflight() -> Result<()> {
    // SAFETY: this call only reads the process permission.
    if !unsafe { AXIsProcessTrusted() } {
        return Err(
            "请在“系统设置 → 隐私与安全性 → 辅助功能”中允许 Rikka，然后重新打开应用。".into(),
        );
    }
    Ok(())
}

fn online_displays() -> Vec<u32> {
    let mut ids = [0u32; 32];
    let mut count = 0u32;
    // SAFETY: `ids` has capacity 32 and `count` is a valid out-pointer.
    let err = unsafe { CGGetOnlineDisplayList(32, ids.as_mut_ptr(), &raw mut count) };
    if err != 0 {
        return Vec::new();
    }
    ids[..(count as usize).min(32)].to_vec()
}

fn union_display_bounds(ids: &[u32]) -> Option<rikka_core::topology::Rect> {
    ids.iter()
        .map(|&id| {
            let b = CGDisplay::new(id).bounds();
            rikka_core::topology::Rect::new(
                b.origin.x.round() as i32,
                b.origin.y.round() as i32,
                b.size.width.round() as i32,
                b.size.height.round() as i32,
            )
        })
        .filter(|r| r.width >= 32 && r.height >= 32)
        .reduce(rikka_core::topology::Rect::union)
}

fn desktop_bounds() -> Result<rikka_core::topology::Rect> {
    static LAST_BOUNDS: std::sync::Mutex<Option<rikka_core::topology::Rect>> =
        std::sync::Mutex::new(None);

    let active = CGDisplay::active_displays().unwrap_or_default();
    if let Some(rect) = union_display_bounds(&active) {
        if let Ok(mut guard) = LAST_BOUNDS.lock() {
            *guard = Some(rect);
        }
        return Ok(rect);
    }

    // When all macOS displays are asleep (e.g. Mac mini with external display in
    // display sleep), CGGetActiveDisplayList returns empty. Fall back to online
    // displays, then to the last known desktop bounds, so the input session can
    // still accept ENTER and trigger wake_display().
    let online = online_displays();
    if let Some(rect) = union_display_bounds(&online) {
        tracing::info!(
            width = rect.width,
            height = rect.height,
            "macOS active displays empty while asleep; using online display bounds"
        );
        if let Ok(mut guard) = LAST_BOUNDS.lock() {
            *guard = Some(rect);
        }
        return Ok(rect);
    }

    if let Ok(guard) = LAST_BOUNDS.lock()
        && let Some(cached) = *guard
    {
        tracing::info!(
            width = cached.width,
            height = cached.height,
            "macOS active and online displays empty while asleep; using cached desktop bounds"
        );
        return Ok(cached);
    }

    Err("no display".into())
}
pub fn screen() -> Result<Screen> {
    let b = desktop_bounds()?;
    Screen::decode(
        Screen {
            width: b.width,
            height: b.height,
        }
        .bytes(),
    )
}

mod capture;
pub(crate) mod cursor;
mod inject;
pub use capture::run_capture;
pub use inject::run_inject;
const K_CG_HID_EVENT_TAP: u32 = 0;
pub(super) fn post_borrowed(event: Event) {
    // SAFETY: the caller retains the event until posting completes.
    unsafe {
        CGEventSetIntegerValueField(event, Field::EVENT_SOURCE_USER_DATA, INJECTED_TAG as i64);
        CGEventPost(K_CG_HID_EVENT_TAP, event);
    }
}
// NX device masks distinguish left/right even if both are pressed.
fn modifier(code: u16) -> Option<(u64, u64)> {
    Some(match code {
        56 => (2, 1 << 17),
        60 => (4, 1 << 17),
        59 => (1, 1 << 18),
        62 => (0x2000, 1 << 18),
        58 => (0x20, 1 << 19),
        61 => (0x40, 1 << 19),
        55 => (8, 1 << 20),
        54 => (16, 1 << 20),
        63 => (1 << 23, 1 << 23),
        _ => return None,
    })
}
