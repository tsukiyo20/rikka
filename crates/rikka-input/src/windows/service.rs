//! Optional Windows SYSTEM input helper service & active-session worker.
//!
//! Architecture:
//! - `--input-service`: runs as a `LocalSystem` Windows Service in Session 0.
//!   It monitors `WTSGetActiveConsoleSessionId()` and spawns `--input-worker`
//!   inside the active interactive console session using a duplicated primary
//!   `LocalSystem` token with `TokenSessionId` set to that session.
//! - `--input-worker`: runs as `NT AUTHORITY\SYSTEM` inside the user's active
//!   console session, hosting a local-only Named Pipe (`\\.\pipe\RikkaInputService`)
//!   restricted to SYSTEM and the active logon
//!   (`PIPE_REJECT_REMOTE_CLIENTS`). Before injecting via `SendInput`, it tracks
//!   `OpenInputDesktop` and switches its thread desktop via `SetThreadDesktop`
//!   so remote input works seamlessly across `Default`, UAC, and `Winlogon`
//!   (Lock Screen) desktops.

use crate::{
    config::INJECTED_TAG,
    windows_ipc::{HelperPacket, PACKET_SIZE, PIPE_NAME, SERVICE_NAME},
};
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    ptr::{null, null_mut},
    sync::{
        Mutex, OnceLock,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_BROKEN_PIPE, ERROR_PIPE_CONNECTED, GENERIC_ALL, GENERIC_WRITE,
        GetLastError, HANDLE, INVALID_HANDLE_VALUE, LocalFree, WAIT_OBJECT_0,
    },
    Security::{
        Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
        DuplicateTokenEx, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, SecurityIdentification,
        SetTokenInformation, TOKEN_ALL_ACCESS, TokenPrimary, TokenSessionId,
    },
    Storage::FileSystem::{
        CreateFileW, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING, PIPE_ACCESS_INBOUND, ReadFile,
        WriteFile,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_READMODE_MESSAGE,
            PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_MESSAGE, PIPE_WAIT, WaitNamedPipeW,
        },
        Power::{ES_DISPLAY_REQUIRED, SetThreadExecutionState},
        RemoteDesktop::WTSGetActiveConsoleSessionId,
        Services::{
            RegisterServiceCtrlHandlerExW, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_SHUTDOWN,
            SERVICE_ACCEPT_STOP, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE,
            SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_RUNNING, SERVICE_START_PENDING,
            SERVICE_STATUS, SERVICE_STATUS_HANDLE, SERVICE_STOP_PENDING, SERVICE_STOPPED,
            SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS, SetServiceStatus,
            StartServiceCtrlDispatcherW,
        },
        StationsAndDesktops::{
            CloseDesktop, GetUserObjectInformationW, HDESK, OpenInputDesktop, SetThreadDesktop,
            UOI_NAME,
        },
        Threading::{
            CREATE_NO_WINDOW, CreateEventW, CreateProcessAsUserW, GetCurrentProcess,
            OpenProcessToken, PROCESS_INFORMATION, STARTUPINFOW, SetEvent, TerminateProcess,
            WaitForMultipleObjects, WaitForSingleObject,
        },
    },
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::{
            INPUT, INPUT_0, INPUT_KEYBOARD, INPUT_MOUSE, KEYBDINPUT, MOUSEEVENTF_MOVE, MOUSEINPUT,
            SendInput,
        },
    },
};

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

// ============================================================================
// Client side (used by `windows::inject` inside the user-session desktop app)
// ============================================================================

struct PipeClient {
    handle: HANDLE,
    last_attempt: Option<Instant>,
}

// SAFETY: `PipeClient` is only accessed while holding the `Mutex` in `CLIENT`.
unsafe impl Send for PipeClient {}

impl PipeClient {
    const fn new() -> Self {
        Self {
            handle: INVALID_HANDLE_VALUE,
            last_attempt: None,
        }
    }

    fn disconnect(&mut self) {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
            // SAFETY: valid handle owned exclusively by this client.
            unsafe {
                CloseHandle(self.handle);
            }
        }
        self.handle = INVALID_HANDLE_VALUE;
    }

    fn ensure_connected(&mut self) -> bool {
        if self.handle != INVALID_HANDLE_VALUE && !self.handle.is_null() {
            return true;
        }
        if let Some(last) = self.last_attempt
            && last.elapsed() < Duration::from_secs(2)
        {
            return false;
        }
        self.last_attempt = Some(Instant::now());
        let name = wide(PIPE_NAME);
        // SAFETY: `name` is NUL-terminated UTF-16 and lives across `CreateFileW`.
        let handle = unsafe {
            CreateFileW(
                name.as_ptr(),
                GENERIC_WRITE,
                0,
                null(),
                OPEN_EXISTING,
                0,
                null_mut(),
            )
        };
        if handle == INVALID_HANDLE_VALUE || handle.is_null() {
            return false;
        }
        if super::pipe_auth::peer(handle, false).is_none() {
            // SAFETY: we own the newly opened handle.
            unsafe {
                CloseHandle(handle);
            }
            return false;
        }
        self.handle = handle;
        true
    }

    fn send(&mut self, packet: HelperPacket) -> bool {
        if !self.ensure_connected() {
            return false;
        }
        let bytes = packet.encode();
        let mut written = 0u32;
        // SAFETY: `self.handle` is an open Named Pipe handle and `bytes` is 24 bytes.
        let ok = unsafe {
            WriteFile(
                self.handle,
                bytes.as_ptr(),
                bytes.len() as u32,
                &raw mut written,
                null_mut(),
            )
        } != 0;
        if !ok || written as usize != bytes.len() {
            self.disconnect();
            return false;
        }
        true
    }
}

impl Drop for PipeClient {
    fn drop(&mut self) {
        self.disconnect();
    }
}

static CLIENT: OnceLock<Mutex<PipeClient>> = OnceLock::new();

/// Forward an input packet to the SYSTEM input helper worker if connected.
/// Returns `true` if the packet was handed off to the worker, or `false` if
/// the service is not installed/running (caller should fall back to local `SendInput`).
pub(crate) fn send_packet(packet: HelperPacket) -> bool {
    let client = CLIENT.get_or_init(|| Mutex::new(PipeClient::new()));
    let Ok(mut guard) = client.lock() else {
        return false;
    };
    guard.send(packet)
}

/// Returns `true` if the SYSTEM input helper Named Pipe is currently listening.
pub fn helper_available() -> bool {
    let name = wide(PIPE_NAME);
    // SAFETY: `name` is NUL-terminated UTF-16.
    unsafe { WaitNamedPipeW(name.as_ptr(), 0) != 0 }
}

// ============================================================================
// Worker side (`--input-worker`, runs as SYSTEM in the active console session)
// ============================================================================

struct DesktopTracker {
    current: HDESK,
    current_name: Vec<u16>,
    last_check: Instant,
}

impl DesktopTracker {
    fn new() -> Self {
        Self {
            current: null_mut(),
            current_name: Vec::new(),
            last_check: Instant::now() - Duration::from_secs(1),
        }
    }

    /// Synchronize the calling thread's desktop with the active input desktop
    /// (`Default` or `Winlogon`). Passing `force = true` bypasses the 50 ms
    /// throttle so a failed `SendInput` immediately switches desktops and retries.
    fn sync(&mut self, force: bool) -> bool {
        if !force && self.last_check.elapsed() < Duration::from_millis(50) {
            return false;
        }
        self.last_check = Instant::now();
        // SAFETY: queries the currently active input desktop in this session.
        let desk = unsafe { OpenInputDesktop(0, 0, GENERIC_ALL) };
        if desk.is_null() {
            return false;
        }
        let name = desktop_name(desk);
        if !name.is_empty() && name == self.current_name && !self.current.is_null() {
            // SAFETY: `desk` is a freshly opened duplicate handle we don't need.
            unsafe {
                CloseDesktop(desk);
            }
            return false;
        }
        // SAFETY: this worker thread owns no windows or hooks, so `SetThreadDesktop`
        // can switch cleanly between `Default` and `Winlogon`.
        let switched = unsafe { SetThreadDesktop(desk) } != 0;
        if switched {
            if !self.current.is_null() {
                // SAFETY: previous desktop handle is no longer active on this thread.
                unsafe {
                    CloseDesktop(self.current);
                }
            }
            self.current = desk;
            self.current_name = name;
            true
        } else {
            // SAFETY: close the unused handle on failure.
            unsafe {
                CloseDesktop(desk);
            }
            false
        }
    }
}

impl Drop for DesktopTracker {
    fn drop(&mut self) {
        if !self.current.is_null() {
            // SAFETY: close our retained desktop handle on exit.
            unsafe {
                CloseDesktop(self.current);
            }
        }
    }
}

fn desktop_name(desk: HDESK) -> Vec<u16> {
    let mut buf = [0u16; 128];
    let mut needed = 0u32;
    // SAFETY: `buf` is sized in bytes as required by `GetUserObjectInformationW`.
    let ok = unsafe {
        GetUserObjectInformationW(
            desk,
            UOI_NAME,
            buf.as_mut_ptr().cast(),
            (buf.len() * size_of::<u16>()) as u32,
            &raw mut needed,
        )
    } != 0;
    if !ok {
        return Vec::new();
    }
    let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    buf[..len].to_vec()
}

fn send_input_with_desktop(input: &INPUT, tracker: &mut DesktopTracker) {
    tracker.sync(false);
    // SAFETY: `input` is a valid initialized `INPUT` struct.
    if unsafe { SendInput(1, input, size_of::<INPUT>() as i32) } != 1 {
        // Desktop may have just transitioned (e.g. UAC or Lock Screen appeared);
        // force a desktop sync and retry once immediately.
        if tracker.sync(true) {
            // SAFETY: `input` is a valid initialized `INPUT` struct.
            unsafe {
                let _ = SendInput(1, input, size_of::<INPUT>() as i32);
            }
        }
    }
}

fn execute_packet(packet: HelperPacket, tracker: &mut DesktopTracker) {
    match packet {
        HelperPacket::Mouse {
            flags,
            dx,
            dy,
            data,
        } => {
            let input = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx,
                        dy,
                        mouseData: data as u32,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: INJECTED_TAG as usize,
                    },
                },
            };
            send_input_with_desktop(&input, tracker);
        }
        HelperPacket::Keyboard { vk, scan, flags } => {
            let input = INPUT {
                r#type: INPUT_KEYBOARD,
                Anonymous: INPUT_0 {
                    ki: KEYBDINPUT {
                        wVk: vk,
                        wScan: scan,
                        dwFlags: flags,
                        time: 0,
                        dwExtraInfo: INJECTED_TAG as usize,
                    },
                },
            };
            send_input_with_desktop(&input, tracker);
        }
        HelperPacket::WakeDisplay => {
            // SAFETY: notify Windows power manager of user activity to wake the display.
            unsafe {
                SetThreadExecutionState(ES_DISPLAY_REQUIRED);
            }
            let nudge = INPUT {
                r#type: INPUT_MOUSE,
                Anonymous: INPUT_0 {
                    mi: MOUSEINPUT {
                        dx: 0,
                        dy: 0,
                        mouseData: 0,
                        dwFlags: MOUSEEVENTF_MOVE,
                        time: 0,
                        dwExtraInfo: INJECTED_TAG as usize,
                    },
                },
            };
            send_input_with_desktop(&nudge, tracker);
        }
        HelperPacket::Ping => {}
    }
}

/// Entry point for `--input-worker`. Runs inside the active console session as
/// `LocalSystem`, serving local input packets over `\\.\pipe\RikkaInputService`.
pub fn run_worker() -> i32 {
    // SAFETY: match Per-Monitor-V2 DPI coordinate space used by the desktop app.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }

    // Spawn the SYSTEM low-level capture proxy pipe server alongside the injection pipe.
    std::thread::spawn(super::capture_service::run_capture_pipe_server);

    let Some(sddl) = super::pipe_auth::descriptor("GRGW") else {
        return 1;
    };
    let mut sd: PSECURITY_DESCRIPTOR = null_mut();
    // SAFETY: `sddl` is NUL-terminated UTF-16; `sd` is freed with `LocalFree` below.
    let sd_ok = unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &raw mut sd,
            null_mut(),
        )
    } != 0;
    if !sd_ok || sd.is_null() {
        return 1;
    }

    let mut sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };

    let pipe_name = wide(PIPE_NAME);
    // SAFETY: creates a single-instance, local-only message pipe with our SDDL DACL.
    let pipe = unsafe {
        CreateNamedPipeW(
            pipe_name.as_ptr(),
            PIPE_ACCESS_INBOUND | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_MESSAGE | PIPE_READMODE_MESSAGE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            0,
            (PACKET_SIZE * 64) as u32,
            0,
            &raw mut sa,
        )
    };
    // SAFETY: `sd` was allocated by `ConvertStringSecurityDescriptorToSecurityDescriptorW`.
    unsafe {
        LocalFree(sd);
    }

    if pipe == INVALID_HANDLE_VALUE || pipe.is_null() {
        return 2;
    }

    let mut tracker = DesktopTracker::new();
    let mut buf = [0u8; PACKET_SIZE];

    loop {
        // SAFETY: blocks until a local interactive client connects to the pipe.
        let connected = unsafe { ConnectNamedPipe(pipe, null_mut()) } != 0
            || unsafe { GetLastError() } == ERROR_PIPE_CONNECTED;
        if !connected || super::pipe_auth::peer(pipe, true).is_none() {
            // SAFETY: reset the server instance before accepting another client.
            unsafe {
                DisconnectNamedPipe(pipe);
            }
            std::thread::sleep(Duration::from_millis(100));
            continue;
        }

        loop {
            let mut read = 0u32;
            // SAFETY: reads one fixed-size 24-byte packet from the message-mode pipe.
            let ok = unsafe {
                ReadFile(
                    pipe,
                    buf.as_mut_ptr(),
                    PACKET_SIZE as u32,
                    &raw mut read,
                    null_mut(),
                )
            } != 0;
            if !ok {
                // SAFETY: `GetLastError` reads the calling thread's last Win32 error code.
                let err = unsafe { GetLastError() };
                if err == ERROR_BROKEN_PIPE {
                    break;
                }
                break;
            }
            if read as usize == PACKET_SIZE
                && let Some(packet) = HelperPacket::decode(&buf)
            {
                execute_packet(packet, &mut tracker);
            }
        }

        // SAFETY: reset the pipe instance for the next client connection.
        unsafe {
            let _ = DisconnectNamedPipe(pipe);
        }
    }
}

// ============================================================================
// Service side (`--input-service`, runs as `LocalSystem` in Session 0)
// ============================================================================

struct ServiceControl {
    status_handle: SERVICE_STATUS_HANDLE,
    stop_event: HANDLE,
    wake_event: HANDLE,
}

// SAFETY: Win32 `HANDLE`s here are kernel event/service-status handles safe to
// signal from the SCM control handler thread.
unsafe impl Send for ServiceControl {}
// SAFETY: `ServiceControl` is only accessed through `SERVICE_CTRL: OnceLock<Mutex<...>>`.
unsafe impl Sync for ServiceControl {}

static SERVICE_CTRL: OnceLock<Mutex<ServiceControl>> = OnceLock::new();
static STOP_REQUESTED: AtomicBool = AtomicBool::new(false);

fn report_status(handle: SERVICE_STATUS_HANDLE, state: u32, exit_code: u32) {
    if handle.is_null() {
        return;
    }
    let controls_accepted = if state == SERVICE_RUNNING {
        SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE
    } else {
        0
    };
    let status = SERVICE_STATUS {
        dwServiceType: SERVICE_WIN32_OWN_PROCESS,
        dwCurrentState: state,
        dwControlsAccepted: controls_accepted,
        dwWin32ExitCode: exit_code,
        dwServiceSpecificExitCode: 0,
        dwCheckPoint: 0,
        dwWaitHint: if state == SERVICE_START_PENDING || state == SERVICE_STOP_PENDING {
            3000
        } else {
            0
        },
    };
    // SAFETY: `handle` was returned by `RegisterServiceCtrlHandlerExW`.
    unsafe {
        let _ = SetServiceStatus(handle, &status);
    }
}

unsafe extern "system" fn service_ctrl_handler(
    control: u32,
    _event_type: u32,
    _event_data: *mut core::ffi::c_void,
    _context: *mut core::ffi::c_void,
) -> u32 {
    match control {
        SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
            STOP_REQUESTED.store(true, Ordering::SeqCst);
            if let Some(ctrl) = SERVICE_CTRL.get()
                && let Ok(guard) = ctrl.lock()
            {
                report_status(guard.status_handle, SERVICE_STOP_PENDING, 0);
                if !guard.stop_event.is_null() {
                    // SAFETY: valid manual-reset event handle.
                    unsafe {
                        SetEvent(guard.stop_event);
                    }
                }
            }
            0
        }
        SERVICE_CONTROL_SESSIONCHANGE => {
            if let Some(ctrl) = SERVICE_CTRL.get()
                && let Ok(guard) = ctrl.lock()
                && !guard.wake_event.is_null()
            {
                // SAFETY: valid auto-reset event handle.
                unsafe {
                    SetEvent(guard.wake_event);
                }
            }
            0
        }
        SERVICE_CONTROL_INTERROGATE => 0,
        _ => 120, // ERROR_CALL_NOT_IMPLEMENTED
    }
}

fn spawn_worker_in_session(session_id: u32) -> Option<HANDLE> {
    let exe = std::env::current_exe().ok()?;
    let mut cmdline = wide(&format!("\"{}\" --input-worker", exe.to_string_lossy()));

    // Let the active logon verify the worker image with QUERY_LIMITED_INFORMATION.
    // No right to change the SYSTEM process or its token is granted.
    let sddl = super::pipe_auth::descriptor("0x1000")?;
    let mut own_token: HANDLE = null_mut();
    // SAFETY: opens the Session 0 LocalSystem service's own process token.
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_ALL_ACCESS, &raw mut own_token) } == 0 {
        return None;
    }

    let mut primary_token: HANDLE = null_mut();
    // SAFETY: duplicates our LocalSystem token into a primary token we can retarget.
    let dup_ok = unsafe {
        DuplicateTokenEx(
            own_token,
            TOKEN_ALL_ACCESS,
            null(),
            SecurityIdentification,
            TokenPrimary,
            &raw mut primary_token,
        )
    } != 0;
    // SAFETY: close original token handle.
    unsafe {
        CloseHandle(own_token);
    }
    if !dup_ok || primary_token.is_null() {
        return None;
    }

    // SAFETY: retargets the duplicated LocalSystem token to the active console session.
    let set_sid_ok = unsafe {
        SetTokenInformation(
            primary_token,
            TokenSessionId,
            (&raw const session_id).cast(),
            size_of::<u32>() as u32,
        )
    } != 0;
    if !set_sid_ok {
        // SAFETY: `primary_token` was opened via `DuplicateTokenEx` and is closed on error.
        unsafe {
            CloseHandle(primary_token);
        }
        return None;
    }

    let mut desktop = wide(r"winsta0\default");
    // SAFETY: `STARTUPINFOW` is a plain Win32 C struct where all-zero is valid.
    let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
    si.cb = size_of::<STARTUPINFOW>() as u32;
    si.lpDesktop = desktop.as_mut_ptr();

    // SAFETY: `PROCESS_INFORMATION` is a plain Win32 C out-struct where all-zero is valid.
    let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };
    let mut sd = null_mut();
    // SAFETY: NUL-terminated SDDL. The descriptor lives through process creation.
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            null_mut(),
        )
    } == 0
    {
        // SAFETY: the duplicated token was not transferred.
        unsafe {
            CloseHandle(primary_token);
        }
        return None;
    }
    let sa = SECURITY_ATTRIBUTES {
        nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: sd,
        bInheritHandle: 0,
    };
    // SAFETY: launches our own executable with `--input-worker` in the target session.
    let created = unsafe {
        CreateProcessAsUserW(
            primary_token,
            null(),
            cmdline.as_mut_ptr(),
            &sa,
            null(),
            0,
            CREATE_NO_WINDOW,
            null(),
            null(),
            &si,
            &raw mut pi,
        )
    } != 0;
    // SAFETY: both inputs can be freed after CreateProcessAsUserW returns.
    unsafe {
        LocalFree(sd);
        CloseHandle(primary_token);
    }
    if !created {
        return None;
    }
    if !pi.hThread.is_null() {
        // SAFETY: `CreateProcessAsUserW` succeeded and returned an owned thread handle.
        unsafe {
            CloseHandle(pi.hThread);
        }
    }
    Some(pi.hProcess)
}

fn terminate_worker(worker: &mut Option<(u32, HANDLE)>) {
    if let Some((_, handle)) = worker.take() {
        // SAFETY: terminates our own child worker process and closes its handle.
        unsafe {
            let _ = TerminateProcess(handle, 0);
            let _ = WaitForSingleObject(handle, 2000);
            CloseHandle(handle);
        }
    }
}

unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
    let svc_name = wide(SERVICE_NAME);
    // SAFETY: registers our SCM control handler for this service.
    let status_handle = unsafe {
        RegisterServiceCtrlHandlerExW(svc_name.as_ptr(), Some(service_ctrl_handler), null_mut())
    };
    if status_handle.is_null() {
        return;
    }

    // SAFETY: creates two unnamed kernel events for stop and session-change wakeups.
    let stop_event = unsafe { CreateEventW(null(), 1, 0, null()) };
    // SAFETY: creates an unnamed auto-reset kernel event for session-change wakeups.
    let wake_event = unsafe { CreateEventW(null(), 0, 0, null()) };

    let _ = SERVICE_CTRL.set(Mutex::new(ServiceControl {
        status_handle,
        stop_event,
        wake_event,
    }));

    report_status(status_handle, SERVICE_START_PENDING, 0);
    report_status(status_handle, SERVICE_RUNNING, 0);

    let mut worker: Option<(u32, HANDLE)> = None;

    while !STOP_REQUESTED.load(Ordering::SeqCst) {
        // SAFETY: queries the currently active physical console session ID.
        let active_sid = unsafe { WTSGetActiveConsoleSessionId() };
        if active_sid != u32::MAX {
            let need_spawn = match worker {
                Some((sid, _)) => sid != active_sid,
                None => true,
            };
            if need_spawn {
                terminate_worker(&mut worker);
                if let Some(proc_handle) = spawn_worker_in_session(active_sid) {
                    worker = Some((active_sid, proc_handle));
                }
            }
        } else {
            terminate_worker(&mut worker);
        }

        // Wait on stop_event, wake_event, and (if alive) the worker process handle.
        let mut handles = [stop_event, wake_event, null_mut()];
        let count = if let Some((_, proc_handle)) = worker {
            handles[2] = proc_handle;
            3
        } else {
            2
        };

        // SAFETY: all handles in `handles[..count]` are valid open Win32 handles.
        let waited = unsafe { WaitForMultipleObjects(count, handles.as_ptr(), 0, 1500) };
        if waited == WAIT_OBJECT_0 {
            // stop_event signaled
            break;
        } else if waited == WAIT_OBJECT_0 + 2 {
            // worker exited unexpectedly; clean up and respawn after brief backoff
            if let Some((_, proc_handle)) = worker.take() {
                // SAFETY: `proc_handle` is our owned child process handle, closed once.
                unsafe {
                    CloseHandle(proc_handle);
                }
            }
            if !STOP_REQUESTED.load(Ordering::SeqCst) {
                // SAFETY: `stop_event` is a valid kernel event handle kept open until exit.
                unsafe {
                    let _ = WaitForSingleObject(stop_event, 1000);
                }
            }
        }
    }

    terminate_worker(&mut worker);
    if !stop_event.is_null() {
        // SAFETY: `stop_event` is closed once after the service loop exits.
        unsafe {
            CloseHandle(stop_event);
        }
    }
    if !wake_event.is_null() {
        // SAFETY: `wake_event` is closed once after the service loop exits.
        unsafe {
            CloseHandle(wake_event);
        }
    }
    report_status(status_handle, SERVICE_STOPPED, 0);
}

/// Entry point for `--input-service`. Connects to the Windows Service Control
/// Manager and blocks until the service stops.
pub fn run_service() -> i32 {
    let mut svc_name = wide(SERVICE_NAME);
    let table = [
        SERVICE_TABLE_ENTRYW {
            lpServiceName: svc_name.as_mut_ptr(),
            lpServiceProc: Some(service_main),
        },
        SERVICE_TABLE_ENTRYW {
            lpServiceName: null_mut(),
            lpServiceProc: None,
        },
    ];
    // SAFETY: `table` is NUL-terminated as required by `StartServiceCtrlDispatcherW`.
    if unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) } == 0 {
        return 1;
    }
    0
}
