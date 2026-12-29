// Read only the focused window's full-screen state, never its title or content.
#[cfg(target_os = "macos")]
pub fn active() -> bool {
    use core_foundation::{
        base::{CFRelease, CFTypeRef, TCFType},
        boolean::CFBoolean,
        string::{CFString, CFStringRef},
    };
    #[link(name = "ApplicationServices", kind = "framework")]
    unsafe extern "C" {
        fn AXUIElementCreateSystemWide() -> CFTypeRef;
        fn AXUIElementCopyAttributeValue(
            item: CFTypeRef,
            key: CFStringRef,
            value: *mut CFTypeRef,
        ) -> i32;
        fn AXUIElementSetMessagingTimeout(item: CFTypeRef, seconds: f32) -> i32;
    }
    // SAFETY: Each successful `AXUIElementCopyAttributeValue` returns a retained
    // CF object just like `AXUIElementCreateSystemWide`, and every non-null
    // object is released before returning or advancing to the next attribute.
    unsafe {
        let mut item = AXUIElementCreateSystemWide();
        if item.is_null() {
            return false;
        }
        for key in ["AXFocusedApplication", "AXFocusedWindow", "AXFullScreen"] {
            AXUIElementSetMessagingTimeout(item, 0.1);
            let mut value = std::ptr::null();
            let ok = AXUIElementCopyAttributeValue(
                item,
                CFString::new(key).as_concrete_TypeRef(),
                &mut value,
            );
            CFRelease(item);
            if ok != 0 || value.is_null() {
                return false;
            }
            item = value;
        }
        let active = item == CFBoolean::true_value().as_CFTypeRef();
        CFRelease(item);
        active
    }
}
#[cfg(windows)]
pub fn active() -> bool {
    use windows_sys::Win32::{Foundation::RECT, Graphics::Gdi::*, UI::WindowsAndMessaging::*};
    // SAFETY: system handles are borrowed and both output structs live through the calls.
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() || w == GetShellWindow() || w == GetDesktopWindow() || IsIconic(w) != 0 {
            return false;
        }
        let mut rect = RECT::default();
        let mut info = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetWindowRect(w, &mut rect) == 0
            || GetMonitorInfoW(MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), &mut info) == 0
        {
            return false;
        }
        let m = info.rcMonitor;
        rect.left <= m.left && rect.top <= m.top && rect.right >= m.right && rect.bottom >= m.bottom
    }
}
#[cfg(not(any(windows, target_os = "macos")))]
pub fn active() -> bool {
    false
}
