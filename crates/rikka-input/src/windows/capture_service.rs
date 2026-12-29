//! SYSTEM-level Windows low-level input capture proxy served by `--input-worker`
//! over two dedicated local-only Named Pipes:
//! - `\\.\pipe\RikkaInputCaptureControl` (desktop app -> SYSTEM worker)
//! - `\\.\pipe\RikkaInputCaptureEvents`  (SYSTEM worker -> desktop app)
//!
//! Safety guarantees:
//! - Using two unidirectional pipes eliminates Win32 synchronous duplex handle
//!   serialization deadlocks between concurrent `ReadFile` and `WriteFile`.
//! - Hooks (`WH_MOUSE_LL` / `WH_KEYBOARD_LL`) are installed ONLY while an
//!   authorized local interactive client is connected.
//! - Hook callbacks are 100% lock-free / non-blocking (`try_send` into a
//!   bounded channel) so Windows never times out or stalls the cursor.
//! - If the client disconnects (`EOF` / `ERROR_BROKEN_PIPE`) OR misses
//!   heartbeats for >600 ms while `remote == true`, the worker immediately
//!   releases interception so local mouse and keyboard can never be locked out.

use crate::{
    config::INJECTED_TAG,
    windows_ipc::{
        CAPTURE_CONTROL_PIPE, CAPTURE_EVENTS_PIPE, CaptureControl, CaptureEvent, PACKET_SIZE,
    },
};
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering},
        mpsc::{self, SyncSender},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_PIPE_CONNECTED, GetLastError, HANDLE, INVALID_HANDLE_VALUE, LPARAM,
        LRESULT, LocalFree, WPARAM,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
    },
    Storage::FileSystem::{
        FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_INBOUND, PIPE_ACCESS_OUTBOUND, ReadFile,
        WriteFile,
    },
    System::{
        IO::CancelIoEx,
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT,
        },
        SystemInformation::GetTickCount64,
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetCursorPos, GetMessageW, KBDLLHOOKSTRUCT, KillTimer,
        LLKHF_INJECTED, LLKHF_UP, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW,
        SetCursorPos, SetTimer, SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx,
        WH_KEYBOARD_LL, WH_MOUSE_LL, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP,
        WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP,
        WM_TIMER, WM_XBUTTONDOWN, WM_XBUTTONUP,
    },
};

const HEARTBEAT_TIMEOUT_MS: u64 = 600;

struct SharedState {
    connected: AtomicBool,
    remote: AtomicBool,
    pin_cursor: AtomicBool,
    pass_release: AtomicBool,
    grab_keyboard: AtomicBool,
    watch_local_keys: AtomicBool,
    anchor_x: AtomicI32,
    anchor_y: AtomicI32,
    epoch: AtomicU32,
    return_guard_until_ms: AtomicU64,
    remote_keys: [AtomicU64; 4],
    last_mouse_hook_ms: AtomicU64,
    last_heartbeat_ms: AtomicU64,
    events_tx: Mutex<Option<SyncSender<CaptureEvent>>>,
}

impl SharedState {
    fn new() -> Self {
        Self {
            connected: AtomicBool::new(false),
            remote: AtomicBool::new(false),
            pin_cursor: AtomicBool::new(false),
            pass_release: AtomicBool::new(false),
            grab_keyboard: AtomicBool::new(false),
            watch_local_keys: AtomicBool::new(false),
            anchor_x: AtomicI32::new(0),
            anchor_y: AtomicI32::new(0),
            epoch: AtomicU32::new(0),
            return_guard_until_ms: AtomicU64::new(0),
            remote_keys: [
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
                AtomicU64::new(0),
            ],
            last_mouse_hook_ms: AtomicU64::new(0),
            last_heartbeat_ms: AtomicU64::new(0),
            events_tx: Mutex::new(None),
        }
    }

    fn touch_heartbeat(&self) {
        // SAFETY: monotonic millisecond tick count since boot.
        let now = unsafe { GetTickCount64() };
        self.last_heartbeat_ms.store(now, Ordering::Release);
    }

    fn is_remote_active(&self) -> bool {
        if !self.connected.load(Ordering::Acquire) || !self.remote.load(Ordering::Acquire) {
            return false;
        }
        // SAFETY: monotonic millisecond tick count since boot.
        let now = unsafe { GetTickCount64() };
        let last = self.last_heartbeat_ms.load(Ordering::Acquire);
        if now.saturating_sub(last) > HEARTBEAT_TIMEOUT_MS {
            // Fail-safe auto-release if the desktop app froze or crashed.
            self.connected.store(false, Ordering::Release);
            self.remote.store(false, Ordering::Release);
            self.grab_keyboard.store(false, Ordering::Release);
            return false;
        }
        true
    }

    fn intercept_mouse(&self, msg: u32) -> bool {
        self.is_remote_active()
            && !(msg == WM_LBUTTONUP && self.pass_release.load(Ordering::Acquire))
    }

    fn emit(&self, ev: CaptureEvent) -> bool {
        let sent = self
            .events_tx
            .try_lock()
            .ok()
            .and_then(|slot| {
                slot.as_ref()
                    .map(|tx| crate::windows_ipc::queue_event(tx, ev))
            })
            .unwrap_or(false);
        if !sent {
            self.connected.store(false, Ordering::Release);
        }
        sent
    }

    fn reset(&self) {
        self.connected.store(false, Ordering::Release);
        self.remote.store(false, Ordering::Release);
        self.pin_cursor.store(false, Ordering::Release);
        self.grab_keyboard.store(false, Ordering::Release);
        self.watch_local_keys.store(false, Ordering::Release);
        self.epoch.store(0, Ordering::Release);
        self.return_guard_until_ms.store(0, Ordering::Release);
        for slot in &self.remote_keys {
            slot.store(0, Ordering::Release);
        }
        if let Ok(mut guard) = self.events_tx.lock() {
            *guard = None;
        }
    }
}

static STATE: OnceLock<Arc<SharedState>> = OnceLock::new();

fn state() -> &'static Arc<SharedState> {
    STATE.get_or_init(|| Arc::new(SharedState::new()))
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: `lparam` points to a valid `MSLLHOOKSTRUCT` for `WH_MOUSE_LL`.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != INJECTED_TAG as usize && info.flags & LLMHF_INJECTED == 0 {
            let st = state();
            if st.connected.load(Ordering::Acquire) {
                let msg = wparam as u32;
                // Swallow stale in-flight WM_MOUSEMOVE packets computed by the
                // Win32 raw-input thread from the old center anchor just before
                // SetCursorPos(back) moved the cursor to the return seam; letting
                // them through teleports the Windows cursor back to the center.
                if msg == WM_MOUSEMOVE && !st.is_remote_active() {
                    let guard_until = st.return_guard_until_ms.load(Ordering::Acquire);
                    if guard_until != 0 {
                        // SAFETY: `GetTickCount64` is a stateless Win32 monotonic clock query.
                        let now_ms = unsafe { GetTickCount64() };
                        if now_ms < guard_until {
                            let ax = st.anchor_x.load(Ordering::Acquire);
                            let ay = st.anchor_y.load(Ordering::Acquire);
                            let pt_near_anchor =
                                (info.pt.x - ax).abs() <= 250 && (info.pt.y - ay).abs() <= 250;
                            if pt_near_anchor {
                                let mut cur = windows_sys::Win32::Foundation::POINT::default();
                                // SAFETY: `cur` is a valid stack `POINT` out-parameter.
                                if unsafe { GetCursorPos(&raw mut cur) != 0 }
                                    && ((cur.x - ax).abs() > 250 || (cur.y - ay).abs() > 250)
                                {
                                    return 1;
                                }
                            }
                        } else {
                            st.return_guard_until_ms.store(0, Ordering::Release);
                        }
                    }
                }
                let event = match msg {
                    WM_MOUSEMOVE => {
                        // SAFETY: `GetTickCount64` is a stateless Win32 monotonic clock query.
                        st.last_mouse_hook_ms
                            .store(unsafe { GetTickCount64() }, Ordering::Release);
                        Some(CaptureEvent::MouseMove {
                            x: info.pt.x,
                            y: info.pt.y,
                            epoch: st.epoch.load(Ordering::Acquire),
                        })
                    }
                    WM_LBUTTONDOWN => Some(CaptureEvent::MouseButton {
                        button: 0,
                        down: true,
                    }),
                    WM_LBUTTONUP => Some(CaptureEvent::MouseButton {
                        button: 0,
                        down: false,
                    }),
                    WM_RBUTTONDOWN => Some(CaptureEvent::MouseButton {
                        button: 1,
                        down: true,
                    }),
                    WM_RBUTTONUP => Some(CaptureEvent::MouseButton {
                        button: 1,
                        down: false,
                    }),
                    WM_MBUTTONDOWN => Some(CaptureEvent::MouseButton {
                        button: 2,
                        down: true,
                    }),
                    WM_MBUTTONUP => Some(CaptureEvent::MouseButton {
                        button: 2,
                        down: false,
                    }),
                    WM_XBUTTONDOWN | WM_XBUTTONUP => {
                        let xbtn = ((info.mouseData >> 16) & 0xFFFF) as u16;
                        let button = match xbtn {
                            1 => Some(3),
                            2 => Some(4),
                            _ => None,
                        };
                        button.map(|b| CaptureEvent::MouseButton {
                            button: b,
                            down: msg == WM_XBUTTONDOWN,
                        })
                    }
                    WM_MOUSEWHEEL => Some(CaptureEvent::MouseWheel {
                        horizontal: false,
                        delta: i32::from(((info.mouseData >> 16) & 0xFFFF) as i16),
                    }),
                    WM_MOUSEHWHEEL => Some(CaptureEvent::MouseWheel {
                        horizontal: true,
                        delta: i32::from(((info.mouseData >> 16) & 0xFFFF) as i16),
                    }),
                    _ => None,
                };
                if let Some(ev) = event {
                    st.emit(ev);
                }
                if st.intercept_mouse(msg) {
                    return 1;
                }
            }
        }
    }
    // SAFETY: forward unhandled or local events down the Win32 hook chain.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

unsafe extern "system" fn keyboard_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: `lparam` points to a valid `KBDLLHOOKSTRUCT` for `WH_KEYBOARD_LL`.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        if info.dwExtraInfo != INJECTED_TAG as usize && info.flags & LLKHF_INJECTED == 0 {
            let st = state();
            if st.connected.load(Ordering::Acquire) {
                let remote_grab = st.is_remote_active() && st.grab_keyboard.load(Ordering::Acquire);
                let watch_local = !remote_grab && st.watch_local_keys.load(Ordering::Acquire);
                let down = info.flags & LLKHF_UP == 0;
                let vk = (info.vkCode & 0xFF) as usize;
                let mask = 1u64 << (vk % 64);
                let swallow = if remote_grab && st.connected.load(Ordering::Acquire) {
                    if down {
                        st.remote_keys[vk / 64].fetch_or(mask, Ordering::AcqRel);
                        true
                    } else {
                        // Only swallow KEYUP for keys that were pressed while remote;
                        // unmatched KEYUPs belong to Windows (e.g. modifiers held before crossing).
                        st.remote_keys[vk / 64].fetch_and(!mask, Ordering::AcqRel) & mask != 0
                    }
                } else {
                    false
                };
                if swallow || watch_local {
                    st.emit(CaptureEvent::Key {
                        scan: info.scanCode as u16,
                        vk: info.vkCode as u16,
                        flags: info.flags,
                        down,
                    });
                }
                if swallow {
                    return 1;
                }
            }
        }
    }
    // SAFETY: forward unhandled or local keyboard events down the Win32 hook chain.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

fn create_local_pipe(name: &str, access: u32, out_buf: u32, in_buf: u32) -> HANDLE {
    let Some(sddl) = super::pipe_auth::descriptor("GRGW") else {
        return INVALID_HANDLE_VALUE;
    };
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `sddl` is NUL-terminated UTF-16; `sd` is freed with `LocalFree`.
    let sd_ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut sd,
            null_mut(),
        )
    } != 0;
    if !sd_ok || sd.is_null() {
        return INVALID_HANDLE_VALUE;
    }

    let mut sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };

    let wide_name = wide(name);
    // SAFETY: creates a single-instance, local-only message pipe.
    let pipe = unsafe {
        CreateNamedPipeW(
            wide_name.as_ptr(),
            access | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            out_buf,
            in_buf,
            0,
            &raw mut sa,
        )
    };
    // SAFETY: `sd` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`
    // and is no longer referenced after `CreateNamedPipeW` returns.
    unsafe {
        LocalFree(sd);
    }
    pipe
}

fn wait_client(pipe: HANDLE) -> bool {
    // SAFETY: wait for a local interactive client to connect.
    unsafe { ConnectNamedPipe(pipe, null_mut()) != 0 || GetLastError() == ERROR_PIPE_CONNECTED }
}

/// Runs the `RikkaInputCaptureControl` + `RikkaInputCaptureEvents` server loop
/// inside `--input-worker`.
pub fn run_capture_pipe_server() {
    let ctl_pipe = create_local_pipe(
        CAPTURE_CONTROL_PIPE,
        PIPE_ACCESS_INBOUND,
        0,
        (PACKET_SIZE * 64) as u32,
    );
    if ctl_pipe == INVALID_HANDLE_VALUE || ctl_pipe.is_null() {
        return;
    }
    let evt_pipe = create_local_pipe(
        CAPTURE_EVENTS_PIPE,
        PIPE_ACCESS_OUTBOUND,
        (PACKET_SIZE * 256) as u32,
        0,
    );
    if evt_pipe == INVALID_HANDLE_VALUE || evt_pipe.is_null() {
        // SAFETY: `ctl_pipe` is a valid pipe handle owned here; close on error.
        unsafe {
            CloseHandle(ctl_pipe);
        }
        return;
    }

    let st = state();

    loop {
        if !wait_client(ctl_pipe) || super::pipe_auth::peer(ctl_pipe, true).is_none() {
            // SAFETY: reset rejected or broken server connection.
            unsafe {
                DisconnectNamedPipe(ctl_pipe);
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if !wait_client(evt_pipe)
            || !matches!((super::pipe_auth::peer(ctl_pipe,true),super::pipe_auth::peer(evt_pipe,true)),(Some(a),Some(b)) if a==b)
        {
            // SAFETY: no transfer threads exist until both endpoints match.
            unsafe {
                DisconnectNamedPipe(evt_pipe);
            }
            // SAFETY: `ctl_pipe` is an active server pipe handle with no worker threads running.
            unsafe {
                let _ = DisconnectNamedPipe(ctl_pipe);
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }

        let (tx, rx) = mpsc::sync_channel::<CaptureEvent>(512);
        if let Ok(mut guard) = st.events_tx.lock() {
            *guard = Some(tx);
        }
        st.touch_heartbeat();
        st.connected.store(true, Ordering::Release);

        // Spawn dedicated Win32 hook thread for the duration of this connection.
        let (tid_tx, tid_rx) = mpsc::sync_channel::<u32>(1);
        let hook_thread = std::thread::spawn(move || {
            // SAFETY: thread-local low-level hooks serviced by GetMessageW below.
            unsafe {
                let mut m_hook =
                    SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), null_mut(), 0);
                let mut k_hook =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), null_mut(), 0);
                let mut msg: MSG = std::mem::zeroed();
                super::PeekMessageW(&mut msg, null_mut(), 0, 0, super::PM_NOREMOVE);
                let ready = !m_hook.is_null() && !k_hook.is_null();
                let _ = tid_tx.send(if ready { GetCurrentThreadId() } else { 0 });
                let watch_timer = if ready {
                    SetTimer(null_mut(), 0, 3000, None)
                } else {
                    0
                };
                let mut last_pos = windows_sys::Win32::Foundation::POINT::default();
                let _ = GetCursorPos(&raw mut last_pos);
                state()
                    .last_mouse_hook_ms
                    .store(GetTickCount64(), Ordering::Release);
                while ready && GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
                    if msg.message == WM_TIMER {
                        let st = state();
                        let mut pt = windows_sys::Win32::Foundation::POINT::default();
                        if !st.remote.load(Ordering::Acquire) && GetCursorPos(&raw mut pt) != 0 {
                            let moved =
                                (pt.x - last_pos.x).abs() > 20 || (pt.y - last_pos.y).abs() > 20;
                            let now_ms = GetTickCount64();
                            let stale = now_ms
                                .saturating_sub(st.last_mouse_hook_ms.load(Ordering::Acquire))
                                > 2000;
                            if moved && stale {
                                tracing::warn!(
                                    "Windows SYSTEM WH_MOUSE_LL appears silently evicted; reinstalling hooks"
                                );
                                let _ = UnhookWindowsHookEx(m_hook);
                                let _ = UnhookWindowsHookEx(k_hook);
                                m_hook = SetWindowsHookExW(
                                    WH_MOUSE_LL,
                                    Some(mouse_hook_proc),
                                    null_mut(),
                                    0,
                                );
                                k_hook = SetWindowsHookExW(
                                    WH_KEYBOARD_LL,
                                    Some(keyboard_hook_proc),
                                    null_mut(),
                                    0,
                                );
                                st.last_mouse_hook_ms.store(now_ms, Ordering::Release);
                            }
                            last_pos = pt;
                        }
                    }
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
                if watch_timer != 0 {
                    let _ = KillTimer(null_mut(), watch_timer);
                }
                if !k_hook.is_null() {
                    let _ = UnhookWindowsHookEx(k_hook);
                }
                if !m_hook.is_null() {
                    let _ = UnhookWindowsHookEx(m_hook);
                }
            }
        });
        let hook_tid = tid_rx.recv().unwrap_or(0);
        if hook_tid == 0 {
            st.reset();
            // SAFETY: failed hook setup before starting pipe I/O.
            unsafe {
                DisconnectNamedPipe(evt_pipe);
                DisconnectNamedPipe(ctl_pipe);
            }
            let _ = hook_thread.join();
            continue;
        }

        // Spawn writer thread draining CaptureEvents to the outbound events pipe.
        // Coalesce back-to-back MouseMove events in the same epoch so high-rate
        // mice (e.g. 4000-8000 Hz) never flood the Named Pipe with redundant
        // syscalls, while preserving 100% of relative displacement when pinned.
        let evt_addr = evt_pipe as usize;
        let writer_thread = std::thread::spawn(move || {
            let h = evt_addr as HANDLE;
            let mut deferred: Option<CaptureEvent> = None;
            while state().connected.load(Ordering::Acquire) {
                let mut ev = match deferred.take() {
                    Some(ev) => ev,
                    None => match rx.recv_timeout(Duration::from_millis(100)) {
                        Ok(ev) => ev,
                        Err(mpsc::RecvTimeoutError::Timeout) => {
                            // Expire a frozen capture even when the mouse is stationary.
                            let _ = state().is_remote_active();
                            continue;
                        }
                        Err(_) => break,
                    },
                };
                if let CaptureEvent::MouseMove {
                    ref mut x,
                    ref mut y,
                    epoch,
                } = ev
                {
                    let st = state();
                    let pinned = st.remote.load(Ordering::Acquire)
                        && st.pin_cursor.load(Ordering::Acquire)
                        && st.epoch.load(Ordering::Acquire) == epoch;
                    let ax = st.anchor_x.load(Ordering::Acquire);
                    let ay = st.anchor_y.load(Ordering::Acquire);
                    while let Ok(next) = rx.try_recv() {
                        match next {
                            CaptureEvent::MouseMove {
                                x: nx,
                                y: ny,
                                epoch: ne,
                            } if ne == epoch => {
                                if pinned {
                                    // Only accumulate relative deltas when both samples
                                    // are post-warp near the anchor; never subtract
                                    // `ax/ay` from a stale pre-warp edge coordinate.
                                    let cur_near = (*x - ax).abs() <= 250 && (*y - ay).abs() <= 250;
                                    let next_near =
                                        (nx - ax).abs() <= 250 && (ny - ay).abs() <= 250;
                                    if cur_near && next_near {
                                        *x = x.saturating_add(nx.saturating_sub(ax));
                                        *y = y.saturating_add(ny.saturating_sub(ay));
                                    } else if next_near {
                                        *x = nx;
                                        *y = ny;
                                    }
                                } else {
                                    *x = nx;
                                    *y = ny;
                                }
                            }
                            other => {
                                deferred = Some(other);
                                break;
                            }
                        }
                    }
                }
                let bytes = ev.encode();
                let mut written = 0u32;
                // SAFETY: `h` stays open until after `writer_thread.join()`.
                let ok = unsafe {
                    WriteFile(
                        h,
                        bytes.as_ptr(),
                        bytes.len() as u32,
                        &raw mut written,
                        null_mut(),
                    )
                } != 0;
                if !ok || written as usize != bytes.len() {
                    state().connected.store(false, Ordering::Release);
                    break;
                }
            }
            // The server main loop owns `DisconnectNamedPipe(evt_pipe)` after
            // `writer_thread.join()` so two threads never serialize concurrently
            // on the same synchronous pipe handle.
        });

        // Read CaptureControl commands on the inbound control pipe until EOF.
        let mut buf = [0u8; PACKET_SIZE];
        loop {
            let mut read = 0u32;
            // SAFETY: reads one fixed-size 24-byte control packet.
            let ok = unsafe {
                ReadFile(
                    ctl_pipe,
                    buf.as_mut_ptr(),
                    PACKET_SIZE as u32,
                    &raw mut read,
                    null_mut(),
                )
            } != 0;
            if !ok {
                break;
            }
            if read as usize == PACKET_SIZE
                && let Some(ctl) = CaptureControl::decode(&buf)
            {
                if matches!(ctl, CaptureControl::Heartbeat)
                    || matches!(ctl, CaptureControl::SetState { remote: true, .. })
                        && !st.remote.load(Ordering::Acquire)
                {
                    st.touch_heartbeat();
                }
                match ctl {
                    CaptureControl::SetState {
                        pass_release,
                        remote,
                        grab_keyboard,
                        pin_cursor,
                        watch_local_keys,
                        anchor_x,
                        anchor_y,
                        epoch,
                    } => {
                        st.pass_release.store(pass_release, Ordering::Release);
                        st.pin_cursor.store(pin_cursor, Ordering::Release);
                        st.anchor_x.store(anchor_x, Ordering::Release);
                        st.anchor_y.store(anchor_y, Ordering::Release);
                        st.grab_keyboard.store(grab_keyboard, Ordering::Release);
                        st.watch_local_keys
                            .store(watch_local_keys, Ordering::Release);
                        st.remote.store(remote, Ordering::Release);
                        if !remote || !grab_keyboard {
                            for slot in &st.remote_keys {
                                slot.store(0, Ordering::Release);
                            }
                        }
                        if remote && pin_cursor {
                            // SAFETY: position cursor at anchor as SYSTEM before
                            // publishing `epoch` so any MouseMove tagged with the
                            // new epoch is guaranteed to be post-warp. Skip the
                            // redundant cross-process warp if the desktop process
                            // already centered the cursor to avoid a second flash.
                            unsafe {
                                let mut cur = windows_sys::Win32::Foundation::POINT::default();
                                let already_at_anchor = GetCursorPos(&raw mut cur) != 0
                                    && (cur.x - anchor_x).abs() <= 2
                                    && (cur.y - anchor_y).abs() <= 2;
                                if !already_at_anchor {
                                    let _ = SetCursorPos(anchor_x.saturating_add(1), anchor_y);
                                    let _ = SetCursorPos(anchor_x, anchor_y);
                                }
                            }
                        }
                        st.epoch.store(epoch, Ordering::Release);
                    }
                    CaptureControl::SetCursorPos { x, y } => {
                        // Arm a brief post-return guard so any in-flight kernel
                        // WM_MOUSEMOVE still anchored at the center cannot overwrite
                        // the restored edge position after `remote` flips false.
                        // SAFETY: `GetTickCount64` is a stateless Win32 monotonic clock query.
                        let until = unsafe { GetTickCount64() }.saturating_add(50);
                        st.return_guard_until_ms.store(until, Ordering::Release);
                        // SAFETY: position cursor as SYSTEM.
                        unsafe {
                            let _ = SetCursorPos(x, y);
                        }
                    }
                    CaptureControl::Heartbeat => {}
                }
            }
        }

        // Client disconnected: immediately release interception, unhook, and clean up.
        st.reset();
        if hook_tid != 0 {
            // SAFETY: wake hook thread's `GetMessageW` loop to exit and unhook.
            unsafe {
                let _ = PostThreadMessageW(hook_tid, WM_QUIT, 0, 0);
            }
        }
        // Cancel any blocked synchronous WriteFile on evt_pipe BEFORE joining
        // writer_thread, then disconnect both pipes only after all I/O threads
        // have exited (calling DisconnectNamedPipe concurrently with a blocked
        // synchronous WriteFile deadlocks on Win32 Named Pipes).
        // SAFETY: `evt_pipe` is a valid open handle; cancelling pending I/O
        // unblocks `writer_thread` before joining it.
        unsafe {
            let _ = CancelIoEx(evt_pipe, null_mut());
        }
        let _ = writer_thread.join();
        let _ = hook_thread.join();
        // SAFETY: both worker threads have exited; reset both pipes for next client.
        unsafe {
            let _ = DisconnectNamedPipe(evt_pipe);
            let _ = DisconnectNamedPipe(ctl_pipe);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn drag_release_reaches_ole_and_stale_lease_stops_interception() {
        let st = SharedState::new();
        st.connected.store(true, Ordering::Release);
        st.remote.store(true, Ordering::Release);
        st.touch_heartbeat();
        assert!(st.intercept_mouse(WM_LBUTTONUP));
        st.pass_release.store(true, Ordering::Release);
        assert!(!st.intercept_mouse(WM_LBUTTONUP));
        assert!(st.intercept_mouse(WM_MOUSEMOVE));
        // SAFETY: read-only monotonic system tick.
        let now = unsafe { GetTickCount64() };
        if now > HEARTBEAT_TIMEOUT_MS {
            st.last_heartbeat_ms
                .store(now - HEARTBEAT_TIMEOUT_MS - 1, Ordering::Release);
            assert!(!st.intercept_mouse(WM_MOUSEMOVE));
            assert!(!st.connected.load(Ordering::Acquire));
        }
    }
}
