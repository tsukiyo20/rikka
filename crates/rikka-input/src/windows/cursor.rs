//! Two tiny 64x64 non-activating windows (`edge_window` + `center_window`) keep
//! other apps from restoring their cursor with zero DWM allocation overhead.
//! Because Windows does not dispatch `WM_SETCURSOR` while inside `WH_MOUSE_LL`,
//! `begin_hide_at_edge` places `edge_window` at the departure edge and
//! `center_window` at `anchor` simultaneously; `poll_warp` runs on the message
//! loop (outside `WH_MOUSE_LL`), confirms via `GetCursorInfo` that the global
//! cursor is hidden inside `edge_window`, warps directly into `center_window`
//! (never uncovering the edge before the warp), and then hides `edge_window`.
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

const ANCHOR_SIZE: i32 = 64;
const ANCHOR_HALF: i32 = ANCHOR_SIZE / 2;
const WARP_CONFIRM_TIMEOUT: Duration = Duration::from_millis(25);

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
    // SAFETY: `info.cbSize` is initialized to `size_of::<CURSORINFO>()`.
    let (flags, hcur) = if unsafe { GetCursorInfo(&raw mut info) } != 0 {
        (info.flags, info.hCursor as usize)
    } else {
        (u32::MAX, 0)
    };
    // SAFETY: `WindowFromPoint` is a stateless Win32 query taking screen coordinates.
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
    edge_window: HWND,
    visible: bool,
    edge_visible: bool,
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

fn create_hider_window(
    class: *const u16,
    instance: windows_sys::Win32::Foundation::HMODULE,
) -> Result<HWND> {
    // SAFETY: static class name and procedure owned by this capture thread.
    unsafe {
        let hwnd = CreateWindowExW(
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
        if hwnd.is_null() || SetLayeredWindowAttributes(hwnd, 0, 1, LWA_ALPHA) == 0 {
            if !hwnd.is_null() {
                DestroyWindow(hwnd);
            }
            return Err(std::io::Error::last_os_error().into());
        }
        Ok(hwnd)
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
            self.window = create_hider_window(class, instance)?;
            self.edge_window = create_hider_window(class, instance)?;
        }
        Ok(())
    }
    fn place_edge(&mut self, x: i32, y: i32) {
        if self.edge_window.is_null() {
            return;
        }
        // SAFETY: `self.edge_window` is owned by this thread.
        unsafe {
            self.edge_visible = SetWindowPos(
                self.edge_window,
                HWND_TOPMOST,
                x - ANCHOR_HALF,
                y - ANCHOR_HALF,
                ANCHOR_SIZE,
                ANCHOR_SIZE,
                SWP_NOACTIVATE | SWP_SHOWWINDOW,
            ) != 0;
        }
    }
    fn hide_edge(&mut self) {
        if std::mem::take(&mut self.edge_visible) && !self.edge_window.is_null() {
            // SAFETY: `self.edge_window` is owned by this thread.
            unsafe {
                ShowWindow(self.edge_window, SW_HIDE);
            }
        }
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
    /// Phase 1 (called from `enter()` / `WH_MOUSE_LL`): place two tiny 64x64
    /// windows — `edge_window` at the departure edge and `window` at `anchor` —
    /// so the edge is NEVER uncovered before `SetCursorPos(anchor)` lands.
    pub(crate) fn begin_hide_at_edge(&mut self, anchor: (i32, i32)) {
        // SAFETY: `self.window` and `self.edge_window` belong to this thread.
        unsafe {
            let mut cur = windows_sys::Win32::Foundation::POINT::default();
            let has_cur = GetCursorPos(&raw mut cur) != 0;
            let already_at_anchor =
                has_cur && (cur.x - anchor.0).abs() <= 2 && (cur.y - anchor.1).abs() <= 2;
            if !has_cur || already_at_anchor {
                self.pending_warp = None;
                self.hide_edge();
                self.hide(Some(anchor));
                return;
            }
            // Place center anchor window first, then edge cover window on top.
            self.hide(Some(anchor));
            self.place_edge(cur.x, cur.y);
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
    /// track live `GetCursorPos` with `edge_window`, nudge 1px in place to
    /// trigger `WM_SETCURSOR`, verify via `GetCursorInfo` that the global
    /// cursor is hidden, warp directly into the already-placed `window` at
    /// `anchor`, and only then hide `edge_window`.
    pub(crate) fn poll_warp(&mut self) -> WarpPoll {
        let Some(mut pending) = self.pending_warp else {
            return WarpPoll::Idle;
        };
        pending.polls = pending.polls.saturating_add(1);
        // Track live physical cursor in case fast motion moved it after enter().
        let mut live = windows_sys::Win32::Foundation::POINT {
            x: pending.from.0,
            y: pending.from.1,
        };
        // SAFETY: `live` is a valid stack `POINT` out-parameter.
        if unsafe { GetCursorPos(&raw mut live) != 0 }
            && ((live.x - pending.from.0).abs() > 16 || (live.y - pending.from.1).abs() > 16)
        {
            pending.from = (live.x, live.y);
            self.place_edge(live.x, live.y);
            pending.nudged = false;
        }
        if !pending.nudged {
            pending.nudged = true;
            // SAFETY: in-place 1px vertical nudge at the departure edge (outside
            // WH_MOUSE_LL) so Windows immediately dispatches WM_SETCURSOR to
            // `edge_window` at `pending.from`.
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
        let before = cursor_snapshot(self.edge_window, pending.from);
        if is_hidden_snapshot(before.0, before.1) {
            self.pending_warp = None;
            // `self.window` is ALREADY in place at `pending.anchor` and
            // `self.edge_window` is STILL covering `pending.from`, so the cursor
            // transitions directly from hidden-edge into hidden-center with zero
            // gap for Desktop/Chrome to restore IDC_ARROW.
            // SAFETY: Moves the system cursor to the pre-placed hidden anchor window.
            let warped = unsafe { SetCursorPos(pending.anchor.0, pending.anchor.1) != 0 };
            if warped {
                self.hide_edge();
            } else {
                self.hide(Some(pending.from));
                self.hide_edge();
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
                    "beta cursor dual-64 warp confirmed"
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
            self.hide_edge();
            if crate::verbose_diagnostics() {
                tracing::info!(
                    from_x = pending.from.0,
                    from_y = pending.from.1,
                    anchor_x = pending.anchor.0,
                    anchor_y = pending.anchor.1,
                    polls = pending.polls,
                    elapsed_us = pending.started_at.elapsed().as_micros() as u64,
                    before = ?before,
                    "beta cursor dual-64 warp aborted"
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
    /// Synchronously drain pending messages (notably `WM_SETCURSOR`) for both
    /// hider windows so Windows applies the hidden cursor immediately.
    pub(crate) fn flush_hide(&self) {
        // SAFETY: Pumps only messages belonging to our thread-owned hider windows
        // and clears the cursor image on this capture thread.
        unsafe {
            let mut msg: MSG = std::mem::zeroed();
            for hwnd in [self.edge_window, self.window] {
                if hwnd.is_null() {
                    continue;
                }
                for _ in 0..16 {
                    if PeekMessageW(&raw mut msg, hwnd, 0, 0, PM_REMOVE) == 0 {
                        break;
                    }
                    DispatchMessageW(&msg);
                }
            }
            if self.visible || self.edge_visible {
                SetCursor(null_mut());
            }
        }
    }
    pub(crate) fn is_hidden(&self) -> bool {
        self.visible || self.edge_visible
    }
    pub(crate) fn show(&mut self) {
        self.pending_warp = None;
        self.pos = None;
        self.hide_edge();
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
        // SAFETY: both windows are owned by this capture thread.
        unsafe {
            if !self.edge_window.is_null() {
                DestroyWindow(self.edge_window);
            }
            if !self.window.is_null() {
                DestroyWindow(self.window);
            }
        }
    }
}
