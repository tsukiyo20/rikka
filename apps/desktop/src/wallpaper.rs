//! Permission-free desktop wallpaper path discovery for macOS and Windows.
//!
//! Reads the OS wallpaper file paths per display (zero Screen Recording
//! permission required) so `rikka-session` can decode, aspect-crop, cache, and
//! sync lightweight thumbnails to paired computers on the Workspace canvas.
use rikka_session::DisplayInfo;
use std::collections::BTreeMap;
use std::path::PathBuf;

/// Collects `display_id -> wallpaper file path` for the given local displays
/// asynchronously, hopping to the macOS AppKit main queue when invoked from
/// NSH's non-main engine thread.
pub fn read_local_wallpapers_async(
    displays: Vec<DisplayInfo>,
    on_done: impl FnOnce(BTreeMap<String, PathBuf>) + Send + 'static,
) {
    if displays.is_empty() {
        return;
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            let map = mac::read_on_main(mtm, &displays);
            if !map.is_empty() {
                on_done(map);
            }
        } else {
            dispatch2::DispatchQueue::main().exec_async(move || {
                if let Some(mtm) = objc2::MainThreadMarker::new() {
                    let map = mac::read_on_main(mtm, &displays);
                    if !map.is_empty() {
                        on_done(map);
                    }
                }
            });
        }
    }
    #[cfg(windows)]
    {
        std::thread::spawn(move || {
            let map = win::read(&displays);
            if !map.is_empty() {
                on_done(map);
            }
        });
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (displays, on_done);
    }
}

#[allow(dead_code)]
#[derive(Clone, Debug)]
struct ScreenWallpaper {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    path: PathBuf,
}

#[allow(dead_code)]
fn match_displays(
    displays: &[DisplayInfo],
    screens: &[ScreenWallpaper],
) -> BTreeMap<String, PathBuf> {
    let mut out = BTreeMap::new();
    if screens.is_empty() {
        return out;
    }
    for d in displays {
        let best = screens.iter().min_by_key(|s| {
            let dx = (s.x - d.x).abs() as i64;
            let dy = (s.y - d.y).abs() as i64;
            let dw = (s.width - d.width).abs() as i64;
            let dh = (s.height - d.height).abs() as i64;
            dx + dy + dw + dh
        });
        if let Some(s) = best {
            out.insert(d.id.clone(), s.path.clone());
        }
    }
    out
}

#[cfg(target_os = "macos")]
mod mac {
    use super::{ScreenWallpaper, match_displays};
    use objc2::MainThreadMarker;
    use objc2_app_kit::{NSScreen, NSWorkspace};
    use rikka_session::DisplayInfo;
    use std::collections::BTreeMap;
    use std::panic::AssertUnwindSafe;
    use std::path::PathBuf;

    pub(super) fn read_on_main(
        mtm: MainThreadMarker,
        displays: &[DisplayInfo],
    ) -> BTreeMap<String, PathBuf> {
        let caught = objc2::exception::catch(AssertUnwindSafe(|| {
            let ns_screens = NSScreen::screens(mtm);
            let count = ns_screens.count();
            if count == 0 {
                return Vec::new();
            }
            let primary_h = ns_screens.objectAtIndex(0).frame().size.height;
            let ws = NSWorkspace::sharedWorkspace();
            let mut found = Vec::with_capacity(count);
            for idx in 0..count {
                let screen = ns_screens.objectAtIndex(idx);
                let frame = screen.frame();
                let top_y = (primary_h - (frame.origin.y + frame.size.height)).round() as i32;
                if let Some(url) = ws.desktopImageURLForScreen(&screen)
                    && let Some(ns_path) = url.path()
                {
                    let path = PathBuf::from(ns_path.to_string());
                    if path.is_file() {
                        found.push(ScreenWallpaper {
                            x: frame.origin.x.round() as i32,
                            y: top_y,
                            width: frame.size.width.round() as i32,
                            height: frame.size.height.round() as i32,
                            path,
                        });
                    }
                }
            }
            found
        }));
        match caught {
            Ok(screens) => match_displays(displays, &screens),
            Err(_) => {
                tracing::debug!("macOS wallpaper query raised NSException; skipping");
                BTreeMap::new()
            }
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{ScreenWallpaper, match_displays};
    use rikka_session::DisplayInfo;
    use std::collections::BTreeMap;
    use std::path::PathBuf;
    use windows::Win32::System::Com::{
        CLSCTX_ALL, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
        CoUninitialize,
    };
    use windows::Win32::UI::Shell::{DesktopWallpaper, IDesktopWallpaper};
    use windows::core::PWSTR;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SPI_GETDESKWALLPAPER, SystemParametersInfoW,
    };

    struct CoUninitGuard(bool);
    impl Drop for CoUninitGuard {
        fn drop(&mut self) {
            if self.0 {
                // SAFETY: matches a successful `CoInitializeEx` on this thread.
                unsafe { CoUninitialize() };
            }
        }
    }

    struct CoMemGuard(PWSTR);
    impl Drop for CoMemGuard {
        fn drop(&mut self) {
            if !self.0.0.is_null() {
                // SAFETY: `self.0` was allocated by COM (`IDesktopWallpaper`) via CoTaskMemAlloc.
                unsafe { CoTaskMemFree(Some(self.0.0.cast())) };
            }
        }
    }

    fn read_via_com() -> Vec<ScreenWallpaper> {
        // SAFETY: initializing COM STA on the calling thread; paired with `CoUninitGuard`.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let _guard = CoUninitGuard(hr.is_ok());

        // SAFETY: `DesktopWallpaper` is a standard Windows Shell COM class implementing `IDesktopWallpaper`.
        let Ok(wp): windows::core::Result<IDesktopWallpaper> =
            (unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) })
        else {
            return Vec::new();
        };
        // SAFETY: `wp` is a valid `IDesktopWallpaper` COM interface pointer.
        let Ok(count) = (unsafe { wp.GetMonitorDevicePathCount() }) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for idx in 0..count.min(16) {
            // SAFETY: `idx < count`, returned `PWSTR` is freed by `CoMemGuard`.
            let Ok(mon_id) = (unsafe { wp.GetMonitorDevicePathAt(idx) }) else {
                continue;
            };
            let _mon_guard = CoMemGuard(mon_id);
            // SAFETY: `mon_id` is a valid NUL-terminated UTF-16 monitor device path.
            let Ok(rect) = (unsafe { wp.GetMonitorRECT(mon_id) }) else {
                continue;
            };
            // SAFETY: `mon_id` is valid; returned `PWSTR` is freed by `CoMemGuard`.
            let Ok(path_pwstr) = (unsafe { wp.GetWallpaper(mon_id) }) else {
                continue;
            };
            let _path_guard = CoMemGuard(path_pwstr);
            // SAFETY: `path_pwstr` is a valid NUL-terminated UTF-16 string from `GetWallpaper`.
            if let Ok(path_str) = unsafe { path_pwstr.to_string() }
                && !path_str.is_empty()
            {
                let path = PathBuf::from(path_str);
                if path.is_file() {
                    out.push(ScreenWallpaper {
                        x: rect.left,
                        y: rect.top,
                        width: rect.right - rect.left,
                        height: rect.bottom - rect.top,
                        path,
                    });
                }
            }
        }
        out
    }

    fn read_fallback_global() -> Option<PathBuf> {
        let mut buf = [0u16; 520];
        // SAFETY: `buf` is a writable UTF-16 buffer of length `buf.len()`; last slot stays NUL.
        let ok = unsafe {
            SystemParametersInfoW(
                SPI_GETDESKWALLPAPER,
                (buf.len() - 1) as u32,
                buf.as_mut_ptr().cast(),
                0,
            )
        };
        if ok == 0 {
            return None;
        }
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        if len == 0 {
            return None;
        }
        let path = PathBuf::from(String::from_utf16_lossy(&buf[..len]));
        path.is_file().then_some(path)
    }

    pub(super) fn read(displays: &[DisplayInfo]) -> BTreeMap<String, PathBuf> {
        let com_screens = read_via_com();
        if !com_screens.is_empty() {
            return match_displays(displays, &com_screens);
        }
        if let Some(path) = read_fallback_global() {
            return displays
                .iter()
                .map(|d| (d.id.clone(), path.clone()))
                .collect();
        }
        BTreeMap::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn match_displays_maps_each_monitor_to_closest_wallpaper_rect() {
        let displays = vec![
            DisplayInfo {
                id: "left".into(),
                name: "Left".into(),
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                scale: 1.0,
                primary: false,
                hidden: false,
                probe: Default::default(),
            },
            DisplayInfo {
                id: "main".into(),
                name: "Main".into(),
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                scale: 2.0,
                primary: true,
                hidden: false,
                probe: Default::default(),
            },
        ];
        let screens = vec![
            ScreenWallpaper {
                x: 0,
                y: 0,
                width: 2560,
                height: 1440,
                path: PathBuf::from("/tmp/main.jpg"),
            },
            ScreenWallpaper {
                x: -1920,
                y: 0,
                width: 1920,
                height: 1080,
                path: PathBuf::from("/tmp/left.jpg"),
            },
        ];
        let mapped = match_displays(&displays, &screens);
        assert_eq!(mapped.get("main"), Some(&PathBuf::from("/tmp/main.jpg")));
        assert_eq!(mapped.get("left"), Some(&PathBuf::from("/tmp/left.jpg")));
    }
}
