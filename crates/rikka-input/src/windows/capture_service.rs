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
        atomic::{AtomicBool, AtomicI32, AtomicU64, Ordering},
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
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT, WaitNamedPipeW,
        },
        SystemInformation::GetTickCount64,
        Threading::GetCurrentThreadId,
    },
    UI::WindowsAndMessaging::{
        CallNextHookEx, DispatchMessageW, GetMessageW, KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLKHF_UP,
        LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW, SetCursorPos, SetWindowsHookExW,
        TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEHWHEEL, WM_MOUSEMOVE, WM_MOUSEWHEEL,
        WM_QUIT, WM_RBUTTONDOWN, WM_RBUTTONUP, WM_XBUTTONDOWN, WM_XBUTTONUP,
    },
};

const HEARTBEAT_TIMEOUT_MS: u64 = 600;

struct SharedState {
    connected: AtomicBool,
    remote: AtomicBool,
    grab_keyboard: AtomicBool,
    watch_local_keys: AtomicBool,
    anchor_x: AtomicI32,
    anchor_y: AtomicI32,
    last_heartbeat_ms: AtomicU64,
    events_tx: Mutex<Option<SyncSender<CaptureEvent>>>,
}

impl SharedState {
    fn new() -> Self {
        Self {
            connected: AtomicBool::new(false),
            remote: AtomicBool::new(false),
            grab_keyboard: AtomicBool::new(false),
            watch_local_keys: AtomicBool::new(false),
            anchor_x: AtomicI32::new(0),
            anchor_y: AtomicI32::new(0),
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
            self.remote.store(false, Ordering::Release);
            self.grab_keyboard.store(false, Ordering::Release);
            return false;
        }
        true
    }

    fn emit(&self, ev: CaptureEvent) {
        if let Ok(guard) = self.events_tx.try_lock()
            && let Some(tx) = guard.as_ref()
        {
            let _ = tx.try_send(ev);
        }
    }

    fn reset(&self) {
        self.connected.store(false, Ordering::Release);
        self.remote.store(false, Ordering::Release);
        self.grab_keyboard.store(false, Ordering::Release);
        self.watch_local_keys.store(false, Ordering::Release);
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

/// Returns `true` if the SYSTEM capture proxy Named Pipes are currently listening.
pub fn capture_available() -> bool {
    let ctl = wide(CAPTURE_CONTROL_PIPE);
    let evt = wide(CAPTURE_EVENTS_PIPE);
    // SAFETY: both strings are NUL-terminated UTF-16.
    unsafe { WaitNamedPipeW(ctl.as_ptr(), 0) != 0 && WaitNamedPipeW(evt.as_ptr(), 0) != 0 }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 && lparam != 0 {
        // SAFETY: `lparam` points to a valid `MSLLHOOKSTRUCT` for `WH_MOUSE_LL`.
        let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
        if info.dwExtraInfo != INJECTED_TAG as usize && info.flags & LLMHF_INJECTED == 0 {
            let st = state();
            if st.connected.load(Ordering::Acquire) {
                let msg = wparam as u32;
                let event = match msg {
                    WM_MOUSEMOVE => Some(CaptureEvent::MouseMove {
                        x: info.pt.x,
                        y: info.pt.y,
                    }),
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
                if st.is_remote_active() {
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
                if remote_grab || watch_local {
                    st.emit(CaptureEvent::Key {
                        scan: info.scanCode as u16,
                        vk: info.vkCode as u16,
                        flags: info.flags,
                        down: info.flags & LLKHF_UP == 0,
                    });
                }
                if remote_grab {
                    return 1;
                }
            }
        }
    }
    // SAFETY: forward unhandled or local keyboard events down the Win32 hook chain.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

fn create_local_pipe(name: &str, access: u32, out_buf: u32, in_buf: u32) -> HANDLE {
    let sddl = wide("D:(A;;GA;;;SY)(A;;GA;;;BA)(A;;GRGW;;;IU)");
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
        unsafe {
            CloseHandle(ctl_pipe);
        }
        return;
    }

    let st = state();

    loop {
        if !wait_client(ctl_pipe) {
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }
        if !wait_client(evt_pipe) {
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
                let _ = tid_tx.send(GetCurrentThreadId());
                let m_hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), null_mut(), 0);
                let k_hook =
                    SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook_proc), null_mut(), 0);
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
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

        // Spawn writer thread draining CaptureEvents to the outbound events pipe.
        let evt_addr = evt_pipe as usize;
        let writer_thread = std::thread::spawn(move || {
            let h = evt_addr as HANDLE;
            while let Ok(ev) = rx.recv() {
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
                    break;
                }
            }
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
                st.touch_heartbeat();
                match ctl {
                    CaptureControl::SetState {
                        remote,
                        grab_keyboard,
                        pin_cursor,
                        watch_local_keys,
                        anchor_x,
                        anchor_y,
                    } => {
                        st.anchor_x.store(anchor_x, Ordering::Release);
                        st.anchor_y.store(anchor_y, Ordering::Release);
                        st.grab_keyboard.store(grab_keyboard, Ordering::Release);
                        st.watch_local_keys
                            .store(watch_local_keys, Ordering::Release);
                        st.remote.store(remote, Ordering::Release);
                        if remote && pin_cursor {
                            // SAFETY: position cursor at anchor as SYSTEM.
                            unsafe {
                                let _ = SetCursorPos(anchor_x + 1, anchor_y);
                                let _ = SetCursorPos(anchor_x, anchor_y);
                            }
                        }
                    }
                    CaptureControl::SetCursorPos { x, y } => {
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
        // Disconnect the outbound events pipe first so any blocked WriteFile unblocks.
        unsafe {
            let _ = DisconnectNamedPipe(evt_pipe);
        }
        let _ = writer_thread.join();
        let _ = hook_thread.join();
        // SAFETY: reset control pipe for next client connection.
        unsafe {
            let _ = DisconnectNamedPipe(ctl_pipe);
        }
    }
}
