//! The window under the pointer owns WM_SETCURSOR. A small non-activating
//! window at the hook anchor keeps other apps from restoring their cursor.
//! Departure uses an acknowledged two-phase cover: first expand the cover over
//! both the departure edge and the center anchor, let the message pump process
//! WM_SETCURSOR, verify via `GetCursorInfo` that the global cursor is hidden,
//! and ONLY then call `SetCursorPos(anchor)` and shrink the cover to 16x16.
//! A timeout never authorizes a visible warp.
use super::*;
use std::{
    sync::OnceLock,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HWND,
    System::LibraryLoader::GetModuleHandleW,
    UI::WindowsAndMessaging::{
        CURSOR_SHOWING, CURSORINFO, CreateCursor, GetCursorInfo, HCURSOR, ShowCursor,
    },
};

const ANCHOR_SIZE: i32 = 16;
const ANCHOR_HALF: i32 = ANCHOR_SIZE / 2;
const WARP_CONFIRM_TIMEOUT: Duration = Duration::from_millis(120);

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

fn is_global_cursor_hidden() -> bool {
    let mut info = CURSORINFO {
        cbSize: std::mem::size_of::<CURSORINFO>() as u32,
        flags: 0,
        hCursor: null_mut(),
        ptScreenPos: windows_sys::Win32::Foundation::POINT::default(),
    };
    // SAFETY: `cbSize` is initialized to `size_of::<CURSORINFO>()`.
    if unsafe { GetCursorInfo(&raw mut info) } == 0 {
        return false;
    }
    (info.flags & CURSOR_SHOWING) == 0 || info.hCursor.is_null() || info.hCursor == blank_cursor()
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

#[derive(Clone, Copy)]
struct PendingWarp {
    from: (i32, i32),
    anchor: (i32, i32),
    deadline: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum WarpPoll {
    Idle,
    Waiting,
    Warped,
    BlockedByUipi,
    TimedOut,
}

#[derive(Default)]
pub(crate) struct Hider {
    window: HWND,
    visible: bool,
    cursor_suppressed: bool,
    pos: Option<(i32, i32)>,
    pending_warp: Option<PendingWarp>,
}

unsafe extern "system" fn cursor_proc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // SAFETY: no userdata, callbacks run on the hook's message thread.
    unsafe {
        if msg == WM_SETCURSOR {
            SetCursor(null_mut());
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
                SetCursor(null_mut());
            }
        }
    }
    /// Phase 1 of acknowledged cursor hiding: cover BOTH the current cursor
    /// position (`from`) and the destination (`anchor`) simultaneously without
    /// warping yet. `poll_warp()` will perform `SetCursorPos(anchor)` only after
    /// Windows confirms via `GetCursorInfo` that the global cursor is hidden.
    /// Returns `true` if the cursor was already at `anchor` (no warp needed).
    pub(crate) fn begin_hide_for_warp(&mut self, anchor: (i32, i32)) -> bool {
        // SAFETY: `self.window` and the message loop belong to this thread.
        unsafe {
            let mut cur = windows_sys::Win32::Foundation::POINT::default();
            let has_cur = GetCursorPos(&raw mut cur) != 0;
            let already_at_anchor =
                has_cur && (cur.x - anchor.0).abs() <= 2 && (cur.y - anchor.1).abs() <= 2;
            if !has_cur || already_at_anchor {
                self.pending_warp = None;
                self.hide(Some(anchor));
                self.flush_hide();
                return true;
            }
            if !self.cursor_suppressed {
                set_thread_cursor_visible(false);
                self.cursor_suppressed = true;
            }
            let left = cur.x.min(anchor.0) - ANCHOR_HALF;
            let top = cur.y.min(anchor.1) - ANCHOR_HALF;
            let width = (cur.x.max(anchor.0) + ANCHOR_HALF - left).max(ANCHOR_SIZE);
            let height = (cur.y.max(anchor.1) + ANCHOR_HALF - top).max(ANCHOR_SIZE);
            self.visible = SetWindowPos(
                self.window,
                HWND_TOPMOST,
                left,
                top,
                width,
                height,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ) != 0;
            if self.visible {
                self.pos = None;
                // Nudge 1px vertically in place at the edge so Windows immediately
                // dispatches WM_SETCURSOR to the cover window without moving to center.
                let nudge_y = if cur.y > 0 { cur.y - 1 } else { cur.y + 1 };
                let _ = SetCursorPos(cur.x, nudge_y);
                let _ = SetCursorPos(cur.x, cur.y);
            }
            self.pending_warp = Some(PendingWarp {
                from: (cur.x, cur.y),
                anchor,
                deadline: Instant::now() + WARP_CONFIRM_TIMEOUT,
            });
            false
        }
    }
    /// Phase 2 of acknowledged cursor hiding: once `GetCursorInfo` confirms the
    /// global cursor is hidden under the dual-point cover, warp to `anchor` and
    /// immediately shrink the cover window down to 16x16 at `anchor`.
    pub(crate) fn poll_warp(&mut self) -> WarpPoll {
        let Some(pending) = self.pending_warp else {
            return WarpPoll::Idle;
        };
        self.flush_hide();
        if is_global_cursor_hidden() {
            self.pending_warp = None;
            // SAFETY: global cursor is confirmed invisible while both `from` and
            // `anchor` are covered by `self.window`.
            let warped = unsafe { SetCursorPos(pending.anchor.0, pending.anchor.1) != 0 };
            if warped {
                self.hide(Some(pending.anchor));
                self.flush_hide();
                return WarpPoll::Warped;
            }
            self.hide(Some(pending.from));
            self.flush_hide();
            return WarpPoll::BlockedByUipi;
        }
        if Instant::now() >= pending.deadline {
            // Never authorize a visible warp; shrink cover to the live cursor point.
            self.pending_warp = None;
            self.hide(Some(pending.from));
            self.flush_hide();
            return WarpPoll::TimedOut;
        }
        WarpPoll::Waiting
    }
    pub(crate) fn is_warp_pending(&self) -> bool {
        self.pending_warp.is_some()
    }
    /// Synchronously drain pending messages (notably `WM_SETCURSOR`) for the
    /// anchor window so Windows applies the hidden cursor immediately.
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
            SetCursor(null_mut());
        }
    }
    pub(crate) fn is_hidden(&self) -> bool {
        self.visible
    }
    pub(crate) fn show(&mut self) {
        self.pending_warp = None;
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
