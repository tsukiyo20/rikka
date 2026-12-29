//! Use physical desktop pixels, as in the Windows display inventory.
use super::*;
use std::ptr::null_mut;
use windows_sys::Win32::{
    Foundation::{CloseHandle, HWND, RECT},
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        Gdi::*,
    },
    System::Threading::*,
    UI::WindowsAndMessaging::*,
};

fn process_path(pid: u32) -> Option<String> {
    let mut path = vec![0u16; 32768];
    let mut size = path.len() as u32;
    // SAFETY: the limited-query handle is closed on both result paths.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut size);
        CloseHandle(process);
        if ok == 0 || size == 0 {
            return None;
        }
    }
    Some(String::from_utf16_lossy(&path[..size as usize]))
}
fn identity(pid: u32) -> Option<String> {
    Some(app_key(&process_path(pid)?.to_lowercase()))
}
fn candidate(hwnd: HWND) -> Option<(u32, Frame)> {
    // SAFETY: Win32 checks the borrowed HWND on each call. All output
    // buffers live across their respective calls.
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid == 0
            || pid == std::process::id()
            || IsWindowVisible(hwnd) == 0
            || IsIconic(hwnd) != 0
            || IsZoomed(hwnd) != 0
            || !GetWindow(hwnd, GW_OWNER).is_null()
            || hwnd == GetShellWindow()
            || hwnd == GetDesktopWindow()
            || GetWindowLongW(hwnd, GWL_EXSTYLE) as u32 & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE) != 0
            || GetWindowLongW(hwnd, GWL_STYLE) as u32 & (WS_THICKFRAME | WS_CAPTION)
                != (WS_THICKFRAME | WS_CAPTION)
        {
            return None;
        }
        let mut cloaked = 0u32;
        let mut r = RECT::default();
        if DwmGetWindowAttribute(hwnd, DWMWA_CLOAKED as u32, (&raw mut cloaked).cast(), 4) != 0
            || cloaked != 0
            || GetWindowRect(hwnd, &mut r) == 0
        {
            return None;
        }
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if GetMonitorInfoW(MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST), &mut m) == 0 {
            return None;
        }
        let b = m.rcMonitor;
        if r.left <= b.left && r.top <= b.top && r.right >= b.right && r.bottom >= b.bottom {
            return None;
        }
        Some((
            pid,
            Frame {
                x: r.left,
                y: r.top,
                w: r.right.checked_sub(r.left)?,
                h: r.bottom.checked_sub(r.top)?,
            },
        ))
    }
}
fn place(&(hwnd, pid): &(HWND, u32), target: Frame) -> bool {
    if !candidate(hwnd).is_some_and(|(current, _)| current == pid) {
        return false;
    }
    let rect = RECT {
        left: target.x,
        top: target.y,
        right: target.x + target.w,
        bottom: target.y + target.h,
    };
    let mut monitor = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: no Z order or focus changes. Dispatch asynchronously to
    // avoid blocking the worker on an unresponsive application.
    unsafe {
        if GetMonitorInfoW(MonitorFromRect(&rect, MONITOR_DEFAULTTONULL), &mut monitor) == 0 {
            return false;
        }
        let area = monitor.rcWork;
        let w = target.w.min(area.right - area.left);
        let h = target.h.min(area.bottom - area.top);
        if w <= 0 || h <= 0 {
            return false;
        }
        SetWindowPos(
            hwnd,
            null_mut(),
            target.x.clamp(area.left, area.right - w),
            target.y.clamp(area.top, area.bottom - h),
            w,
            h,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER | SWP_ASYNCWINDOWPOS,
        ) != 0
    }
}
pub(super) fn run(work: &Work) -> Outcome {
    unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
        // SAFETY: EnumWindows calls back synchronously.
        unsafe { (*(data as *mut Vec<HWND>)).push(hwnd) };
        1
    }
    let mut handles = Vec::<HWND>::new();
    // SAFETY: `EnumWindows` invokes `collect` synchronously on this thread with
    // `&raw mut handles` valid for the entire duration of the call.
    if unsafe { EnumWindows(Some(collect), (&raw mut handles) as isize) } == 0 {
        return Outcome::Status(WindowStatus::Unavailable);
    }
    let mut apps = BTreeMap::new();
    let mut windows = Vec::new();
    for hwnd in handles {
        if work.cancelled() {
            return Outcome::Status(WindowStatus::Cancelled);
        }
        let Some((pid, frame)) = candidate(hwnd) else {
            continue;
        };
        let Some(app) = apps.entry(pid).or_insert_with(|| identity(pid)) else {
            continue;
        };
        windows.push(Window {
            app: app.clone(),
            instance: ((pid as u64) << 32) | (hwnd as usize as u32 as u64),
            frame,
            handle: (hwnd, pid),
        });
    }
    arrange(windows, work, place)
}

pub(super) fn foreground() -> Option<String> {
    let mut pid = 0;
    // SAFETY: the foreground HWND is borrowed. No window text is queried.
    unsafe {
        let hwnd = GetForegroundWindow();
        if hwnd.is_null() {
            return None;
        }
        GetWindowThreadProcessId(hwnd, &mut pid);
    }
    if pid == 0 || pid == std::process::id() {
        return None;
    }
    identity(pid)
}
pub(super) fn applications() -> Vec<AppIdentity> {
    unsafe extern "system" fn collect(hwnd: HWND, data: isize) -> i32 {
        // SAFETY: EnumWindows invokes this callback synchronously.
        unsafe {
            let mut pid = 0;
            if IsWindowVisible(hwnd) != 0
                && GetWindow(hwnd, GW_OWNER).is_null()
                && GetWindowThreadProcessId(hwnd, &mut pid) != 0
                && pid != std::process::id()
            {
                (*(data as *mut BTreeSet<u32>)).insert(pid);
            }
        }
        1
    }
    let mut pids = BTreeSet::new();
    // SAFETY: `EnumWindows` invokes `collect` synchronously on this thread with
    // `&raw mut pids` valid for the entire duration of the call.
    unsafe {
        EnumWindows(Some(collect), (&raw mut pids) as isize);
    }
    pids.into_iter()
        .filter_map(|pid| {
            let path = process_path(pid)?;
            let label = std::path::Path::new(&path).file_stem()?.to_str()?;
            AppIdentity::new(label, app_key(&path.to_lowercase()))
        })
        .collect()
}
