//! AX positions and NSH desktop bounds both use top-left logical points.
use super::*;
use core_foundation::{
    array::CFArray,
    base::{CFType, CFTypeID, CFTypeRef, TCFType},
    boolean::CFBoolean,
    string::{CFString, CFStringRef},
};
use objc2_app_kit::{NSApplicationActivationPolicy, NSWorkspace};
use std::ffi::{c_char, c_void};

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
    fn AXUIElementCreateApplication(pid: i32) -> CFTypeRef;
    fn AXUIElementGetTypeID() -> CFTypeID;
    fn AXUIElementSetMessagingTimeout(item: CFTypeRef, seconds: f32) -> i32;
    fn AXUIElementCopyAttributeValue(
        item: CFTypeRef,
        key: CFStringRef,
        value: *mut CFTypeRef,
    ) -> i32;
    fn AXUIElementIsAttributeSettable(item: CFTypeRef, key: CFStringRef, out: *mut u8) -> i32;
    fn AXUIElementSetAttributeValue(item: CFTypeRef, key: CFStringRef, value: CFTypeRef) -> i32;
    fn AXValueGetTypeID() -> CFTypeID;
    fn AXValueGetValue(value: CFTypeRef, kind: u32, out: *mut c_void) -> bool;
    fn AXValueCreate(kind: u32, value: *const c_void) -> CFTypeRef;
    fn dlsym(handle: *mut c_void, key: *const c_char) -> *mut c_void;
}

fn attribute(item: &CFType, key: &str) -> Option<CFType> {
    let mut out = std::ptr::null();
    // SAFETY: Copy returns a retained CF object on success.
    unsafe {
        if AXUIElementCopyAttributeValue(
            item.as_CFTypeRef(),
            CFString::new(key).as_concrete_TypeRef(),
            &mut out,
        ) != 0
            || out.is_null()
        {
            return None;
        }
        Some(CFType::wrap_under_create_rule(out))
    }
}
fn movable(item: &CFType) -> bool {
    let flag = |key| {
        attribute(item, key)
            .is_some_and(|v| v.as_CFTypeRef() == CFBoolean::true_value().as_CFTypeRef())
    };
    attribute(item, "AXSubrole")
        .and_then(|v| v.downcast_into::<CFString>())
        .is_some_and(|s| s == CFString::new("AXStandardWindow"))
        && !flag("AXMinimized")
        && !flag("AXFullScreen")
        && ["AXPosition", "AXSize"].into_iter().all(|key| {
            let mut yes = 0;
            // SAFETY: setter query fills one Boolean.
            unsafe {
                AXUIElementIsAttributeSettable(
                    item.as_CFTypeRef(),
                    CFString::new(key).as_concrete_TypeRef(),
                    &mut yes,
                ) == 0
                    && yes != 0
            }
        })
}
// On 64-bit macOS CGPoint and CGSize are two consecutive CGFloat doubles.
fn pair(item: &CFType, key: &str, kind: u32) -> Option<[i32; 2]> {
    let value = attribute(item, key)?;
    let mut data = [0.0f64; 2];
    // SAFETY: check the CF type before unpacking a point (1) or size (2).
    unsafe {
        if value.type_of() != AXValueGetTypeID()
            || !AXValueGetValue(value.as_CFTypeRef(), kind, data.as_mut_ptr().cast())
        {
            return None;
        }
    }
    data.iter()
        .all(|n| n.is_finite())
        .then(|| data.map(|v| v.round() as i32))
}
fn frame(item: &CFType) -> Option<Frame> {
    let [x, y] = pair(item, "AXPosition", 1)?;
    let [w, h] = pair(item, "AXSize", 2)?;
    Some(Frame { x, y, w, h })
}
fn set(item: &CFType, key: &str, kind: u32, data: [i32; 2]) -> bool {
    let pair = data.map(f64::from);
    // SAFETY: AXValueCreate copies the pair and returns an owned reference.
    unsafe {
        let v = AXValueCreate(kind, pair.as_ptr().cast());
        if v.is_null() {
            return false;
        }
        let value = CFType::wrap_under_create_rule(v);
        AXUIElementSetAttributeValue(
            item.as_CFTypeRef(),
            CFString::new(key).as_concrete_TypeRef(),
            value.as_CFTypeRef(),
        ) == 0
    }
}
fn place(item: &CFType, target: Frame) -> bool {
    if !movable(item) {
        return false;
    }
    let pos = [target.x, target.y];
    if !set(item, "AXPosition", 1, pos) {
        return false;
    }
    let resized = set(item, "AXSize", 2, [target.w, target.h]);
    // Some applications constrain the initial move to the previous size.
    resized && set(item, "AXPosition", 1, pos)
}

fn instance(item: &CFType, pid: i32) -> u64 {
    // Optional private bridge. When absent, only unique apps can match.
    type GetWindow = unsafe extern "C" fn(CFTypeRef, *mut u32) -> i32;
    // SAFETY: Darwin RTLD_DEFAULT and the AXUIElement/CGWindowID signature.
    unsafe {
        let symbol = dlsym((-2isize) as *mut c_void, c"_AXUIElementGetWindow".as_ptr());
        if symbol.is_null() {
            return 0;
        }
        let get: GetWindow = std::mem::transmute(symbol);
        let mut id = 0;
        if get(item.as_CFTypeRef(), &mut id) == 0 && id != 0 {
            ((pid as u64) << 32) | u64::from(id)
        } else {
            0
        }
    }
}
fn catch_objc<T>(context: &str, fallback: T, f: impl FnOnce() -> T) -> T {
    match objc2::exception::catch(std::panic::AssertUnwindSafe(f)) {
        Ok(val) => val,
        Err(exc) => {
            let detail = exc
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown Objective-C exception".into());
            tracing::error!(
                context,
                exception = %detail,
                "caught Objective-C exception in macOS window manager"
            );
            fallback
        }
    }
}

pub(super) fn run(work: &Work) -> Outcome {
    // Never request permission or display a prompt from a background worker.
    // SAFETY: `AXIsProcessTrusted` is a thread-safe ApplicationServices query
    // with no pointer arguments or UI side effects.
    if !unsafe { AXIsProcessTrusted() } {
        return Outcome::Status(WindowStatus::Permission);
    }
    objc2::rc::autoreleasepool(|_| {
        catch_objc(
            "windows::mac::run",
            Outcome::Status(WindowStatus::Unavailable),
            || {
                let mut windows = Vec::new();
                let apps = NSWorkspace::sharedWorkspace().runningApplications();
                for i in 0..apps.count() {
                    if work.cancelled() {
                        return Outcome::Status(WindowStatus::Cancelled);
                    }
                    let app = apps.objectAtIndex(i);
                    let pid = app.processIdentifier();
                    if pid <= 0
                        || pid as u32 == std::process::id()
                        || app.isHidden()
                        || app.activationPolicy() != NSApplicationActivationPolicy::Regular
                    {
                        continue;
                    }
                    let Some(bundle) = app.bundleIdentifier() else {
                        continue;
                    };
                    let key = app_key(&bundle.to_string());
                    if work
                        .saved
                        .as_ref()
                        .is_some_and(|saved| !saved.iter().any(|s| s.app == key))
                    {
                        continue;
                    }
                    // SAFETY: Create gives an owned reference. Retain each AX window
                    // before its parent CFArray is dropped, all on this worker.
                    unsafe {
                        let raw = AXUIElementCreateApplication(pid);
                        if raw.is_null() {
                            continue;
                        }
                        let application = CFType::wrap_under_create_rule(raw);
                        AXUIElementSetMessagingTimeout(raw, 0.15);
                        let Some(list) = attribute(&application, "AXWindows")
                            .and_then(|a| a.downcast_into::<CFArray>())
                        else {
                            continue;
                        };
                        for raw in list.get_all_values() {
                            if work.cancelled() {
                                return Outcome::Status(WindowStatus::Cancelled);
                            }
                            if raw.is_null() {
                                continue;
                            }
                            let item = CFType::wrap_under_get_rule(raw);
                            if item.type_of() != AXUIElementGetTypeID() {
                                continue;
                            }
                            AXUIElementSetMessagingTimeout(raw, 0.15);
                            if movable(&item)
                                && let Some(frame) = frame(&item)
                            {
                                windows.push(Window {
                                    app: key.clone(),
                                    instance: instance(&item, pid),
                                    frame,
                                    handle: item,
                                });
                            }
                        }
                    }
                }
                arrange(windows, work, place)
            },
        )
    })
}

pub(super) fn foreground() -> Option<String> {
    objc2::rc::autoreleasepool(|_| {
        catch_objc("windows::mac::foreground", None, || {
            let app = NSWorkspace::sharedWorkspace().frontmostApplication()?;
            if app.processIdentifier() as u32 == std::process::id() {
                return None;
            }
            Some(app_key(&app.bundleIdentifier()?.to_string()))
        })
    })
}
pub(super) fn applications() -> Vec<AppIdentity> {
    objc2::rc::autoreleasepool(|_| {
        catch_objc("windows::mac::applications", Vec::new(), || {
            let apps = NSWorkspace::sharedWorkspace().runningApplications();
            (0..apps.count())
                .filter_map(|i| {
                    let app = apps.objectAtIndex(i);
                    if app.processIdentifier() as u32 == std::process::id()
                        || app.activationPolicy() != NSApplicationActivationPolicy::Regular
                    {
                        return None;
                    }
                    AppIdentity::new(
                        &app.localizedName()?.to_string(),
                        app_key(&app.bundleIdentifier()?.to_string()),
                    )
                })
                .collect()
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catch_objc_returns_fallback_on_ns_exception() {
        let empty = objc2_foundation::NSArray::<objc2_foundation::NSString>::new();
        let val = catch_objc("test_ns_range_exception", 42usize, || {
            // SAFETY: Deliberately triggers `NSRangeException` on an empty
            // `NSArray` inside `catch_objc` to verify it returns the fallback
            // instead of aborting the process.
            let _: *mut objc2::runtime::AnyObject =
                unsafe { objc2::msg_send![&*empty, objectAtIndex: 0usize] };
            0usize
        });
        assert_eq!(val, 42);
    }
}
