//! The window under the pointer owns WM_SETCURSOR. A small 16x16 non-activating
//! window keeps other apps from restoring their cursor without DWM overhead.
//! Because Windows does not dispatch `WM_SETCURSOR` while inside `WH_MOUSE_LL`,
//! `begin_hide_at_edge` places the 16x16 cover at the departure edge and returns
//! immediately; `poll_warp` then runs on the message loop (outside `WH_MOUSE_LL`),
//! confirms via `GetCursorInfo` that the global cursor is hidden, and only then
//! moves the 16x16 cover and warps to `anchor`.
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
        WindowFromPoint,
    },
};

const ANCHOR_SIZE: i32 = 16;
const ANCHOR_HALF: i32 = ANCHOR_SIZE / 2;
const WARP_CONFIRM_TIMEOUT: Duration = Duration::from_millis(120);

static BLANK_CURSOR: OnceLock<usize> = OnceLock::new();

fn blank_cursor() -> HCURSOR {
    *BLANK_CURSOR.get_or_init(|| {
        // 32x32 monochrome cursor: AND=0xFF, XOR=0x00 => 100% transparent.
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

fn is_hidden_snapshot(flags: u32, hcur: usize) -> bool {
    flags != u32::MAX
        && ((flags & CURSOR_SHOWING) == 0 || hcur == 0 || hcur == blank_cursor() as usize)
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
    started_at: Instant,
    deadline: Instant,
    nudged: bool,
    polls: u32,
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
    /// Phase 1 (called from `enter()` / `WH_MOUSE_LL`): place the tiny 16x16
    /// cover at the current edge position WITHOUT calling `SetCursorPos(anchor)`.
    /// Keeping the window 16x16 avoids DWM layered-surface allocation stalls.
    pub(crate) fn begin_hide_at_edge(&mut self, anchor: (i32, i32)) {
        // SAFETY: `self.window` and the message loop belong to this thread.
        unsafe {
            let mut cur = windows_sys::Win32::Foundation::POINT::default();
            let has_cur = GetCursorPos(&raw mut cur) != 0;
            let already_at_anchor =
                has_cur && (cur.x - anchor.0).abs() <= 2 && (cur.y - anchor.1).abs() <= 2;
            if !has_cur || already_at_anchor {
                self.pending_warp = None;
                self.hide(Some(anchor));
                return;
            }
            self.hide(Some((cur.x, cur.y)));
            let now = Instant::now();
            self.pending_warp = Some(PendingWarp {
                from: (cur.x, cur.y),
                anchor,
                started_at: now,
                deadline: now + WARP_CONFIRM_TIMEOUT,
                nudged: false,
                polls: 0,
            });
        }
    }
    /// Phase 2 (called from the message loop AFTER `WH_MOUSE_LL` returns):
    /// nudge 1px in place at the edge to trigger `WM_SETCURSOR`, verify via
    /// `GetCursorInfo` that the global cursor is genuinely hidden, and only
    /// then move the 16x16 cover and warp to `anchor`.
    pub(crate) fn poll_warp(&mut self) -> WarpPoll {
        let Some(mut pending) = self.pending_warp else {
            return WarpPoll::Idle;
        };
        pending.polls = pending.polls.saturating_add(1);
        if !pending.nudged {
            pending.nudged = true;
            // SAFETY: in-place 1px vertical nudge at the departure edge (outside
            // WH_MOUSE_LL) so Windows immediately dispatches WM_SETCURSOR to the
            // 16x16 cover window at `pending.from`.
            unsafe {
                let nudge_y = if pending.from.1 > 0 {
                    pending.from.1 - 1
                } else {
                    pending.from.1 + 1
                };
                let _ = SetCursorPos(pending.from.0, nudge_y);
                let _ = SetCursorPos(pending.from.0, pending.from.1);
            }
        }
        self.flush_hide();
        let before = cursor_snapshot(self.window, pending.from);
        if is_hidden_snapshot(before.0, before.1) {
            self.pending_warp = None;
            self.hide(Some(pending.anchor));
            // SAFETY: global cursor was just confirmed hidden outside WH_MOUSE_LL.
            let warped = unsafe { SetCursorPos(pending.anchor.0, pending.anchor.1) != 0 };
            if !warped {
                self.hide(Some(pending.from));
            }
            self.flush_hide();
            if crate::verbose_diagnostics() {
                let after = cursor_snapshot(self.window, pending.anchor);
                tracing::info!(
                    from_x = pending.from.0,
                    from_y = pending.from.1,
                    anchor_x = pending.anchor.0,
                    anchor_y = pending.anchor.1,
                    warped,
                    polls = pending.polls,
                    elapsed_us = pending.started_at.elapsed().as_micros() as u64,
                    before = ?before,
                    after = ?after,
                    "beta cursor deferred warp confirmed"
                );
            }
            return if warped {
                WarpPoll::Warped
            } else {
                WarpPoll::BlockedByUipi
            };
        }
        if (pending.polls >= 2 && !before.2) || Instant::now() >= pending.deadline {
            self.pending_warp = None;
            if crate::verbose_diagnostics() {
                tracing::info!(
                    from_x = pending.from.0,
                    from_y = pending.from.1,
                    anchor_x = pending.anchor.0,
                    anchor_y = pending.anchor.1,
                    polls = pending.polls,
                    elapsed_us = pending.started_at.elapsed().as_micros() as u64,
                    before = ?before,
                    "beta cursor deferred warp aborted (occluded or timed out)"
                );
            }
            return WarpPoll::TimedOut;
        }
        self.pending_warp = Some(pending);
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
