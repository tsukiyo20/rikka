//! The window under the pointer owns WM_SETCURSOR. A small non-activating
//! window at the hook anchor keeps other apps from restoring their cursor.
//! Using a real 32x32 transparent blank HCURSOR on the window class (instead of
//! NULL) lets Win32k switch the hardware cursor sprite atomically on SetCursorPos
//! without flashing one frame of the previous window's arrow at screen center.
use super::*;
use std::sync::OnceLock;
use windows_sys::Win32::{
    Foundation::HWND,
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CURSORINFO, CreateCursor, GetCursorInfo, HCURSOR, ShowCursor, WindowFromPoint,
    },
};

const ANCHOR_SIZE: i32 = 16;
const ANCHOR_HALF: i32 = ANCHOR_SIZE / 2;

static BLANK_CURSOR: OnceLock<usize> = OnceLock::new();

fn blank_cursor() -> HCURSOR {
    *BLANK_CURSOR.get_or_init(|| {
        // 32x32 monochrome cursor: AND=0xFF, XOR=0x00 => 100% transparent.
        // Kept alive for the process lifetime because the shared window class
        // `RikkaCursorAnchor` references this handle across peer threads.
        let and_mask = [0xFFu8; 128];
        let xor_mask = [0x00u8; 128];
        // SAFETY: valid 128-byte (32x32 1bpp) masks and module instance.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            CreateCursor(
                instance,
                0,
                0,
                32,
                32,
                and_mask.as_ptr().cast(),
                xor_mask.as_ptr().cast(),
            ) as usize
        }
    }) as HCURSOR
}

fn cursor_snapshot(hider: HWND, pt: (i32, i32)) -> (u32, usize, bool) {
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        flags: 0,
        hCursor: null_mut(),
        ptScreenPos: windows_sys::Win32::Foundation::POINT::default(),
    };
    let (flags, hcur) = if unsafe { GetCursorInfo(&raw mut info) } != 0 {
        (info.flags, info.hCursor as usize)
    } else {
        (u32::MAX, 0)
    };
    let under =
        unsafe { WindowFromPoint(windows_sys::Win32::Foundation::POINT { x: pt.0, y: pt.1 }) };
    (flags, hcur, under == hider)
}

fn set_thread_cursor_visible(visible: bool) {
    // SAFETY: adjusts only this capture thread's cursor display counter.
    unsafe {
        for _ in 0..8 {
            let count = ShowCursor(i32::from(visible));
            if visible && count >= 0 || !visible && count < 0 {
                break;
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct Hider {
    window: HWND,
    visible: bool,
    cursor_suppressed: bool,
    pos: Option<(i32, i32)>,
}

unsafe extern "system" fn cursor_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: no userdata, callbacks run on the hook's message thread.
    unsafe {
        if msg == WM_SETCURSOR {
            SetCursor(blank_cursor());
            return 1;
        }
        DefWindowProcW(hwnd, msg, w, l)
    }
}

impl Hider {
    pub(crate) fn prepare(&mut self) -> Result<()> {
        let class = windows_sys::w!("RikkaCursorAnchor");
        let blank = blank_cursor();
        // SAFETY: static class name and procedure. Other peer threads may
        // already have registered this class in the same executable.
        unsafe {
            let instance = GetModuleHandleW(null_mut());
            RegisterClassW(&WNDCLASSW {
                hInstance: instance,
                hCursor: blank,
                lpfnWndProc: Some(cursor_proc),
                lpszClassName: class,
                ..Default::default()
            });
            self.window = CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_LAYERED,
                class,
                null_mut(),
                WS_POPUP,
                0,
                0,
                ANCHOR_SIZE,
                ANCHOR_SIZE,
                null_mut(),
                null_mut(),
                instance,
                null_mut(),
            );
            // Alpha zero is hit-test transparent and passes WM_SETCURSOR through.
            if self.window.is_null()
                || SetLayeredWindowAttributes(self.window, 0, 1, LWA_ALPHA) == 0
            {
                return Err(std::io::Error::last_os_error().into());
            }
        }
        Ok(())
    }
    pub(crate) fn hide(&mut self, anchor: Option<(i32, i32)>) {
        // SAFETY: the window and message loop belong to this thread. When
        // incoming control ends keep the cursor at its last physical location.
        unsafe {
            let (x, y) = match anchor {
                Some(point) => point,
                None => {
                    let mut p = windows_sys::Win32::Foundation::POINT::default();
                    if GetCursorPos(&mut p) == 0 {
                        return;
                    }
                    (p.x, p.y)
                }
            };
            // Avoid redundant SetWindowPos calls while idle-parked at the same
            // point, but always reposition and re-raise HWND_TOPMOST when an
            // explicit anchor is requested or the target coordinates changed.
            if self.visible && anchor.is_none() && self.pos == Some((x, y)) {
                return;
            }
            if !self.cursor_suppressed {
                set_thread_cursor_visible(false);
                self.cursor_suppressed = true;
            }
            self.visible = SetWindowPos(
                self.window,
                HWND_TOPMOST,
                x - ANCHOR_HALF,
                y - ANCHOR_HALF,
                ANCHOR_SIZE,
                ANCHOR_SIZE,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ) != 0;
            if self.visible {
                self.pos = Some((x, y));
                SetCursor(blank_cursor());
            }
        }
    }
    /// Hide the hardware cursor in place at its current edge position BEFORE
    /// warping to `anchor`, so `SetCursorPos(anchor)` moves an already-invisible
    /// cursor sprite and never flashes a frame at screen center.
    /// Returns `true` when `SetCursorPos(anchor)` succeeded.
    pub(crate) fn hide_and_warp(&mut self, anchor: (i32, i32)) -> bool {
        let verbose = crate::verbose_diagnostics();
        let t0 = verbose.then(std::time::Instant::now);
        // SAFETY: `self.window` and the message loop belong to this thread.
        unsafe {
            let mut cur = windows_sys::Win32::Foundation::POINT::default();
            let has_cur = GetCursorPos(&raw mut cur) != 0;
            let already_at_anchor = has_cur && cur.x == anchor.0 && cur.y == anchor.1;
            let pre = verbose.then(|| cursor_snapshot(self.window, (cur.x, cur.y)));
            if has_cur && !already_at_anchor {
                // Phase 1: cover the cursor right where it currently rests (e.g.
                // screen edge) and nudge 1px vertically so Windows immediately
                // hits RikkaCursorAnchor and hides the sprite before warping.
                self.hide(Some((cur.x, cur.y)));
                let nudge_y = if cur.y > 0 { cur.y - 1 } else { cur.y + 1 };
                let _ = SetCursorPos(cur.x, nudge_y);
                let _ = SetCursorPos(cur.x, cur.y);
                self.flush_hide();
            }
            let after_p1 = verbose.then(|| cursor_snapshot(self.window, (cur.x, cur.y)));

            // Phase 2: move the anchor window to the center anchor and warp the
            // already-hidden cursor there.
            self.hide(Some(anchor));
            if already_at_anchor {
                let _ = SetCursorPos(anchor.0.saturating_add(1), anchor.1);
            }
            let warped = SetCursorPos(anchor.0, anchor.1) != 0;
            if !warped && has_cur && !already_at_anchor {
                // UIPI blocked warping to center; keep the hider over the live
                // cursor position so it does not remain visible at the edge.
                self.hide(Some((cur.x, cur.y)));
            }
            self.flush_hide();
            if verbose {
                let after_p2 = cursor_snapshot(self.window, anchor);
                let blank = blank_cursor() as usize;
                let elapsed_us = t0.map_or(0, |t| t.elapsed().as_micros() as u64);
                tracing::info!(
                    from_x = cur.x,
                    from_y = cur.y,
                    anchor_x = anchor.0,
                    anchor_y = anchor.1,
                    warped,
                    elapsed_us,
                    blank_hcur = blank,
                    pre = ?pre,
                    after_p1 = ?after_p1,
                    after_p2 = ?after_p2,
                    "beta cursor hide_and_warp trace"
                );
            }
            warped
        }
    }
    /// Synchronously drain pending messages (notably `WM_SETCURSOR`) for the
    /// anchor window right after `SetCursorPos(anchor)` so Windows hides the
    /// cursor sprite immediately instead of flashing one frame at screen center.
    pub(crate) fn flush_hide(&self) {
        if !self.visible || self.window.is_null() {
            return;
        }
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            for _ in 0..16 {
                if PeekMessageW(&raw mut msg, self.window, 0, 0, PM_REMOVE) == 0 {
                    break;
                }
                DispatchMessageW(&msg);
            }
            SetCursor(blank_cursor());
        }
    }
    pub(crate) fn is_hidden(&self) -> bool {
        self.visible
    }
    pub(crate) fn show(&mut self) {
        self.pos = None;
        if std::mem::take(&mut self.visible) {
            // SAFETY: hide the anchor window without forcing SetCursor(IDC_ARROW)
            // at the old center sprite; Windows dispatches WM_SETCURSOR to the real
            // window at the restored edge position automatically.
            unsafe {
                ShowWindow(self.window, SW_HIDE);
            }
        }
        if std::mem::take(&mut self.cursor_suppressed) {
            set_thread_cursor_visible(true);
        }
    }
}
impl Drop for Hider {
    fn drop(&mut self) {
        self.show();
        if !self.window.is_null() {
            // SAFETY: owned by this capture thread.
            unsafe {
                DestroyWindow(self.window);
            }
        }
    }
}
