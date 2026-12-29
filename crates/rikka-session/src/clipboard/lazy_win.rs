//! Windows delayed-rendering clipboard (`SetClipboardData(CF_HDROP, NULL)`).
//!
//! Owns a dedicated hidden `HWND_MESSAGE` window on a background thread so
//! Explorer right-click "Paste" and `Ctrl+V` activate immediately without
//! transferring any file bytes until Windows sends `WM_RENDERFORMAT`.

use super::ClipPromise;
use crate::Result;
use std::{
    ffi::OsStr,
    mem::size_of,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    ptr::{copy_nonoverlapping, null_mut},
    sync::{Mutex, OnceLock, mpsc},
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{GlobalFree, HWND, LPARAM, LRESULT, POINT, WPARAM},
    System::{
        DataExchange::{
            CloseClipboard, EmptyClipboard, GetClipboardSequenceNumber, OpenClipboard,
            SetClipboardData,
        },
        LibraryLoader::GetModuleHandleW,
        Memory::{GMEM_MOVEABLE, GMEM_ZEROINIT, GlobalAlloc, GlobalLock, GlobalUnlock},
        Ole::CF_HDROP,
    },
    UI::{
        Shell::DROPFILES,
        WindowsAndMessaging::{
            CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, HWND_MESSAGE, MSG,
            PostMessageW, RegisterClassW, TranslateMessage, WM_APP, WM_DESTROYCLIPBOARD,
            WM_RENDERALLFORMATS, WM_RENDERFORMAT, WNDCLASSW,
        },
    },
};

const WM_INSTALL_LAZY: u32 = WM_APP + 1;

struct Host {
    hwnd: usize,
    pending: Mutex<Option<(ClipPromise, mpsc::SyncSender<Result<u64>>)>>,
    active: Mutex<Option<ClipPromise>>,
}

static HOST: OnceLock<Host> = OnceLock::new();

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn build_hdrop(paths: &[PathBuf]) -> Option<*mut core::ffi::c_void> {
    let mut utf16: Vec<u16> = Vec::new();
    for p in paths {
        utf16.extend(p.as_os_str().encode_wide());
        utf16.push(0);
    }
    utf16.push(0); // double-NUL terminator required by CF_HDROP
    let header_bytes = size_of::<DROPFILES>();
    let total_bytes = header_bytes + utf16.len() * size_of::<u16>();
    // SAFETY: allocates movable global memory for SetClipboardData(CF_HDROP).
    unsafe {
        let hmem = GlobalAlloc(GMEM_MOVEABLE | GMEM_ZEROINIT, total_bytes);
        if hmem.is_null() {
            return None;
        }
        let ptr = GlobalLock(hmem) as *mut u8;
        if ptr.is_null() {
            let _ = GlobalFree(hmem);
            return None;
        }
        let header = DROPFILES {
            pFiles: header_bytes as u32,
            pt: POINT { x: 0, y: 0 },
            fNC: 0,
            fWide: 1,
        };
        copy_nonoverlapping(&raw const header as *const u8, ptr, header_bytes);
        copy_nonoverlapping(
            utf16.as_ptr() as *const u8,
            ptr.add(header_bytes),
            utf16.len() * size_of::<u16>(),
        );
        GlobalUnlock(hmem);
        Some(hmem)
    }
}

fn open_clipboard_retry(hwnd: HWND) -> bool {
    for attempt in 0..5 {
        // SAFETY: `hwnd` is our owned message-only window.
        if unsafe { OpenClipboard(hwnd) } != 0 {
            return true;
        }
        if attempt < 4 {
            std::thread::sleep(Duration::from_millis(12));
        }
    }
    false
}

unsafe extern "system" fn wnd_proc(
    hwnd: HWND,
    msg: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match msg {
        WM_INSTALL_LAZY => {
            if let Some(host) = HOST.get()
                && let Ok(mut pending) = host.pending.lock()
                && let Some((promise, reply)) = pending.take()
            {
                let res = if open_clipboard_retry(hwnd) {
                    // Cancel any previously held promise before emptying.
                    if let Ok(mut active) = host.active.lock()
                        && let Some(old) = active.take()
                    {
                        old.cancel();
                    }
                    // SAFETY: clipboard is open and owned by `hwnd`.
                    unsafe {
                        if EmptyClipboard() == 0 {
                            let err = std::io::Error::last_os_error();
                            tracing::warn!(error = %err, "EmptyClipboard failed for lazy file offer");
                        }
                        // Passing NULL registers delayed rendering: Windows
                        // lights up right-click Paste immediately and sends
                        // WM_RENDERFORMAT only when the user pastes.
                        SetClipboardData(u32::from(CF_HDROP), null_mut());
                        CloseClipboard();
                    }
                    if let Ok(mut active) = host.active.lock() {
                        *active = Some(promise);
                    }
                    // SAFETY: `GetClipboardSequenceNumber` is a stateless Win32 query.
                    Ok(u64::from(unsafe { GetClipboardSequenceNumber() }))
                } else {
                    Err("OpenClipboard failed for lazy file offer".into())
                };
                let _ = reply.send(res);
            }
            0
        }
        WM_RENDERFORMAT => {
            if wparam as u16 == CF_HDROP
                && let Some(host) = HOST.get()
            {
                let promise = host.active.lock().ok().and_then(|g| g.clone());
                if let Some(p) = promise {
                    match p.materialize() {
                        Some(paths) if !paths.is_empty() => {
                            if let Some(hmem) = build_hdrop(&paths) {
                                // SAFETY: Windows already holds the clipboard open during
                                // WM_RENDERFORMAT; ownership of `hmem` transfers on success.
                                let ok = unsafe {
                                    !SetClipboardData(u32::from(CF_HDROP), hmem).is_null()
                                };
                                if !ok {
                                    let err = std::io::Error::last_os_error();
                                    tracing::warn!(error = %err, "SetClipboardData(CF_HDROP) failed in WM_RENDERFORMAT");
                                    // SAFETY: `SetClipboardData` failed, so we still own `hmem`
                                    // and must release it with `GlobalFree`.
                                    unsafe {
                                        let _ = GlobalFree(hmem);
                                    }
                                }
                            } else {
                                tracing::warn!("build_hdrop failed to allocate CF_HDROP buffer");
                            }
                        }
                        _ => {
                            tracing::warn!(
                                "lazy clipboard materialize returned no files in WM_RENDERFORMAT"
                            );
                        }
                    }
                }
            }
            0
        }
        WM_RENDERALLFORMATS => {
            // App is exiting; never block shutdown waiting for a network fetch.
            if let Some(host) = HOST.get()
                && let Ok(mut active) = host.active.lock()
                && let Some(old) = active.take()
            {
                old.cancel();
            }
            0
        }
        WM_DESTROYCLIPBOARD => {
            if let Some(host) = HOST.get()
                && let Ok(mut active) = host.active.lock()
                && let Some(old) = active.take()
            {
                old.cancel();
            }
            0
        }
        // SAFETY: Forwards unhandled window messages to the default Win32 procedure
        // with the parameters supplied by Windows.
        _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
    }
}

fn ensure_host() -> Result<&'static Host> {
    if let Some(h) = HOST.get() {
        return Ok(h);
    }
    let (tx, rx) = mpsc::sync_channel::<Result<usize>>(1);
    std::thread::Builder::new()
        .name("rikka-lazy-clipboard".into())
        .spawn(move || {
            // SAFETY: Runs on the dedicated message-loop thread; registers a
            // private message-only window class and pumps its message queue
            // until the thread exits.
            unsafe {
                let hinst = GetModuleHandleW(null_mut());
                let class_name = wide("RikkaLazyClipboardWnd");
                let wc = WNDCLASSW {
                    style: 0,
                    lpfnWndProc: Some(wnd_proc),
                    cbClsExtra: 0,
                    cbWndExtra: 0,
                    hInstance: hinst,
                    hIcon: null_mut(),
                    hCursor: null_mut(),
                    hbrBackground: null_mut(),
                    lpszMenuName: null_mut(),
                    lpszClassName: class_name.as_ptr(),
                };
                RegisterClassW(&raw const wc);
                let hwnd = CreateWindowExW(
                    0,
                    class_name.as_ptr(),
                    null_mut(),
                    0,
                    0,
                    0,
                    0,
                    0,
                    HWND_MESSAGE,
                    null_mut(),
                    hinst,
                    null_mut(),
                );
                if hwnd.is_null() {
                    let _ = tx.send(Err("CreateWindowExW failed for lazy clipboard".into()));
                    return;
                }
                let _ = tx.send(Ok(hwnd as usize));
                let mut msg: MSG = std::mem::zeroed();
                while GetMessageW(&raw mut msg, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        })?;
    let hwnd = rx.recv().map_err(|_| "lazy clipboard thread exited")??;
    let _ = HOST.set(Host {
        hwnd,
        pending: Mutex::new(None),
        active: Mutex::new(None),
    });
    HOST.get()
        .ok_or_else(|| "lazy clipboard host unavailable".into())
}

pub(super) fn install(promise: ClipPromise) -> Result<u64> {
    let host = ensure_host()?;
    let (tx, rx) = mpsc::sync_channel(1);
    {
        let mut slot = host.pending.lock().map_err(|_| "lazy clipboard poisoned")?;
        *slot = Some((promise, tx));
    }
    // SAFETY: `host.hwnd` lives for the process lifetime on the dedicated thread.
    let posted = unsafe { PostMessageW(host.hwnd as HWND, WM_INSTALL_LAZY, 0, 0) } != 0;
    if !posted {
        return Err("PostMessageW failed for lazy clipboard".into());
    }
    rx.recv_timeout(Duration::from_secs(3))
        .map_err(|_| crate::Error::from("lazy clipboard install timed out"))?
}
