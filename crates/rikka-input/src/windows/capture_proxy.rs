//! Process-wide shared client for the Windows SYSTEM capture proxy.
//!
//! One `Rikka.exe` process opens at most one pair of local Named Pipes
//! (`RikkaInputCaptureControl` + `RikkaInputCaptureEvents`) regardless of how
//! many paired peers are connected, fanning out `CaptureEvent`s to all active
//! `WinCapture` threads and aggregating their remote-control state into a single
//! `CaptureControl::SetState` stream.

use crate::windows_ipc::{
    CAPTURE_CONTROL_PIPE, CAPTURE_EVENTS_PIPE, CaptureControl, CaptureEvent, PACKET_SIZE,
};
use std::{
    collections::HashMap,
    ffi::OsStr,
    os::windows::ffi::OsStrExt,
    ptr::null_mut,
    sync::{
        Arc, Mutex, OnceLock,
        atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering},
        mpsc::{self, Receiver, SyncSender},
    },
    time::Duration,
};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, ERROR_PIPE_BUSY, GENERIC_READ, GENERIC_WRITE, GetLastError, HANDLE,
        INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{CreateFileW, FILE_ATTRIBUTE_NORMAL, OPEN_EXISTING, ReadFile, WriteFile},
    System::{IO::CancelIoEx, Pipes::WaitNamedPipeW},
};

const HEARTBEAT_INTERVAL: Duration = Duration::from_millis(200);

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct PeerProxyState {
    pub remote: bool,
    pub grab_keyboard: bool,
    pub pin_cursor: bool,
    pub pass_release: bool,
    pub watch_local_keys: bool,
    pub anchor_x: i32,
    pub anchor_y: i32,
}

struct Subscriber {
    tx: SyncSender<CaptureEvent>,
    wake: Box<dyn Fn() + Send + Sync>,
    wake_pending: Arc<AtomicBool>,
    state: PeerProxyState,
}

struct Connection {
    ctl_pipe: Mutex<HANDLE>,
    evt_pipe: AtomicUsize,
    alive: Arc<AtomicBool>,
    subs: Arc<Mutex<HashMap<u64, Subscriber>>>,
    last_sent: Mutex<Option<PeerProxyState>>,
    epoch: AtomicU32,
}

// SAFETY: Win32 pipe HANDLEs are process-wide kernel handles safe to send/share
// when synchronized by `Mutex`.
unsafe impl Send for Connection {}
// SAFETY: All interior state is synchronized via `Mutex` or atomics.
unsafe impl Sync for Connection {}

impl Connection {
    fn write_control(&self, ctl: CaptureControl) -> bool {
        if !self.alive.load(Ordering::Acquire) {
            return false;
        }
        let Ok(guard) = self.ctl_pipe.lock() else {
            return false;
        };
        let h = *guard;
        if h.is_null() || h == INVALID_HANDLE_VALUE {
            return false;
        }
        let bytes = ctl.encode();
        let mut written = 0u32;
        // SAFETY: `h` is a valid open outbound pipe handle protected by `ctl_pipe`.
        let ok = unsafe {
            WriteFile(
                h,
                bytes.as_ptr(),
                bytes.len() as u32,
                &raw mut written,
                null_mut(),
            )
        } != 0
            && written as usize == bytes.len();
        if !ok {
            let err = std::io::Error::last_os_error();
            tracing::warn!(error = %err, "Windows SYSTEM capture proxy control write failed");
            self.alive.store(false, Ordering::Release);
        }
        ok
    }

    fn sync_aggregated_state(&self) -> u32 {
        // Serialize the snapshot and its write, not just each pipe write.
        let Ok(mut last) = self.last_sent.lock() else {
            return self.epoch.load(Ordering::Acquire);
        };
        let agg = {
            let Ok(subs) = self.subs.lock() else {
                return self.epoch.load(Ordering::Acquire);
            };
            let mut merged = PeerProxyState::default();
            for sub in subs.values() {
                if sub.state.watch_local_keys {
                    merged.watch_local_keys = true;
                }
                if sub.state.remote {
                    merged.remote = true;
                    merged.grab_keyboard = sub.state.grab_keyboard;
                    merged.pin_cursor = sub.state.pin_cursor;
                    merged.pass_release = sub.state.pass_release;
                    merged.anchor_x = sub.state.anchor_x;
                    merged.anchor_y = sub.state.anchor_y;
                }
            }
            merged
        };

        if *last != Some(agg) {
            *last = Some(agg);
            let epoch = self.epoch.fetch_add(1, Ordering::AcqRel).wrapping_add(1);
            let _ = self.write_control(CaptureControl::SetState {
                remote: agg.remote,
                grab_keyboard: agg.grab_keyboard,
                pin_cursor: agg.pin_cursor,
                pass_release: agg.pass_release,
                watch_local_keys: agg.watch_local_keys,
                anchor_x: agg.anchor_x,
                anchor_y: agg.anchor_y,
                epoch,
            });
            epoch
        } else {
            self.epoch.load(Ordering::Acquire)
        }
    }

    fn close(&self) {
        self.alive.store(false, Ordering::Release);
        let evt = self.evt_pipe.load(Ordering::Acquire);
        if evt != 0 {
            // SAFETY: unblocks the reader thread's synchronous ReadFile(evt_pipe)
            // so the client handle closes cleanly and the SYSTEM server can accept
            // the next connection without deadlocking.
            unsafe {
                let _ = CancelIoEx(evt as HANDLE, null_mut());
            }
        }
        if let Ok(mut guard) = self.ctl_pipe.lock() {
            let h = *guard;
            *guard = INVALID_HANDLE_VALUE;
            if !h.is_null() && h != INVALID_HANDLE_VALUE {
                // SAFETY: closing our owned handle; triggers EOF on server reader.
                unsafe {
                    let _ = CloseHandle(h);
                }
            }
        }
    }
}

struct Manager {
    next_id: AtomicU64,
    conn: Mutex<Option<Arc<Connection>>>,
}

static MANAGER: OnceLock<Manager> = OnceLock::new();

fn manager() -> &'static Manager {
    MANAGER.get_or_init(|| Manager {
        next_id: AtomicU64::new(1),
        conn: Mutex::new(None),
    })
}

fn wide(s: &str) -> Vec<u16> {
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn open_pipe(name: &str, access: u32) -> Option<HANDLE> {
    let w = wide(name);
    for _ in 0..8 {
        // SAFETY: `w` is NUL-terminated UTF-16.
        let h = unsafe {
            CreateFileW(
                w.as_ptr(),
                access,
                0,
                null_mut(),
                OPEN_EXISTING,
                FILE_ATTRIBUTE_NORMAL,
                null_mut(),
            )
        };
        if !h.is_null() && h != INVALID_HANDLE_VALUE {
            return Some(h);
        }
        // SAFETY: `GetLastError` is a stateless thread-local Win32 error query.
        let err = unsafe { GetLastError() };
        if err == ERROR_PIPE_BUSY {
            // SAFETY: `w` is NUL-terminated UTF-16; waits up to 250 ms for the
            // server pipe instance to finish disconnecting and accept again.
            let _ = unsafe { WaitNamedPipeW(w.as_ptr(), 250) };
            continue;
        }
        break;
    }
    None
}

fn start_connection() -> Option<Arc<Connection>> {
    let ctl = open_pipe(CAPTURE_CONTROL_PIPE, GENERIC_WRITE)?;
    let Some(evt) = open_pipe(CAPTURE_EVENTS_PIPE, GENERIC_READ) else {
        // SAFETY: `ctl` was opened above and is not shared yet; close on error.
        unsafe {
            let _ = CloseHandle(ctl);
        }
        return None;
    };

    if !matches!((super::pipe_auth::peer(ctl,false),super::pipe_auth::peer(evt,false)),(Some(a),Some(b)) if a==b)
    {
        tracing::warn!("Windows SYSTEM capture proxy peer authentication failed");
        // SAFETY: no threads own these handles yet.
        unsafe {
            CloseHandle(ctl);
            CloseHandle(evt);
        }
        return None;
    }
    let alive = Arc::new(AtomicBool::new(true));
    let subs: Arc<Mutex<HashMap<u64, Subscriber>>> = Arc::new(Mutex::new(HashMap::new()));
    let conn = Arc::new(Connection {
        ctl_pipe: Mutex::new(ctl),
        evt_pipe: AtomicUsize::new(evt as usize),
        alive: alive.clone(),
        subs: subs.clone(),
        last_sent: Mutex::new(None),
        epoch: AtomicU32::new(0),
    });

    // Reader thread: streams CaptureEvents to all active subscribers.
    let reader_conn = conn.clone();
    let evt_addr = evt as usize;
    std::thread::spawn(move || {
        let h = evt_addr as HANDLE;
        let mut buf = [0u8; PACKET_SIZE];
        'reader: loop {
            let mut read = 0u32;
            // SAFETY: `h` is owned exclusively by this reader thread until it exits.
            let ok = unsafe {
                ReadFile(
                    h,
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
                && let Some(ev) = CaptureEvent::decode(&buf)
                && let Ok(guard) = reader_conn.subs.lock()
            {
                for sub in guard.values() {
                    if !crate::windows_ipc::queue_event(&sub.tx, ev) {
                        break 'reader;
                    }
                    if !sub.wake_pending.swap(true, Ordering::AcqRel) {
                        (sub.wake)();
                    }
                }
            }
        }
        reader_conn.evt_pipe.store(0, Ordering::Release);
        // SAFETY: This reader thread is the sole owner of `h` and is exiting.
        unsafe {
            let _ = CloseHandle(h);
        }
        reader_conn.close();
        // Drop all subscriber senders so every peer immediately detects EOF
        // and restarts the input epoch without carrying over held keys.
        if let Ok(mut guard) = reader_conn.subs.lock() {
            for (_, sub) in guard.drain() {
                (sub.wake)();
            }
        }
        if let Ok(mut slot) = manager().conn.lock()
            && slot.as_ref().is_some_and(|c| Arc::ptr_eq(c, &reader_conn))
        {
            *slot = None;
        }
    });

    Some(conn)
}

/// Subscription handle held by one `WinCapture` peer loop.
/// Automatically unsubscribes and releases the shared pipe when the last peer drops.
pub(crate) struct ProxySubscription {
    last_pulse: std::time::Instant,
    id: u64,
    conn: Arc<Connection>,
    wake_pending: Arc<AtomicBool>,
    pub rx: Receiver<CaptureEvent>,
}

impl ProxySubscription {
    pub(crate) fn subscribe(wake: impl Fn() + Send + Sync + 'static) -> Option<Self> {
        let mgr = manager();
        let mut slot = mgr.conn.lock().ok()?;
        let conn = match slot.as_ref() {
            Some(existing) if existing.alive.load(Ordering::Acquire) => existing.clone(),
            _ => {
                let fresh = start_connection()?;
                *slot = Some(fresh.clone());
                fresh
            }
        };
        let id = mgr.next_id.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = mpsc::sync_channel(512);
        let wake_pending = Arc::new(AtomicBool::new(false));
        {
            let mut subs = conn.subs.lock().ok()?;
            subs.insert(
                id,
                Subscriber {
                    tx,
                    wake: Box::new(wake),
                    wake_pending: wake_pending.clone(),
                    state: PeerProxyState::default(),
                },
            );
        }
        Some(Self {
            last_pulse: std::time::Instant::now(),
            id,
            conn,
            wake_pending,
            rx,
        })
    }

    pub(crate) fn clear_wake(&self) {
        self.wake_pending.store(false, Ordering::Release);
    }

    pub(crate) fn is_alive(&self) -> bool {
        self.conn.alive.load(Ordering::Acquire)
    }

    pub(crate) fn update_state(&mut self, state: PeerProxyState) -> u32 {
        // Only a progressing capture loop may renew interception.
        if state.remote && self.last_pulse.elapsed() >= HEARTBEAT_INTERVAL {
            self.last_pulse = std::time::Instant::now();
            self.conn.write_control(CaptureControl::Heartbeat);
        }
        if let Ok(mut subs) = self.conn.subs.lock()
            && let Some(sub) = subs.get_mut(&self.id)
        {
            if sub.state == state {
                return self.conn.epoch.load(Ordering::Acquire);
            }
            sub.state = state;
        }
        self.conn.sync_aggregated_state()
    }

    pub(crate) fn set_cursor_pos(&self, x: i32, y: i32) {
        let _ = self
            .conn
            .write_control(CaptureControl::SetCursorPos { x, y });
    }
}

impl Drop for ProxySubscription {
    fn drop(&mut self) {
        // Serialize last-drop with subscribe (manager before subscriber lock).
        let Ok(mut slot) = manager().conn.lock() else {
            self.conn.close();
            return;
        };
        let empty = if let Ok(mut subs) = self.conn.subs.lock() {
            subs.remove(&self.id);
            subs.is_empty()
        } else {
            false
        };
        if empty {
            if slot.as_ref().is_some_and(|c| Arc::ptr_eq(c, &self.conn)) {
                *slot = None;
            }
            self.conn.close();
        } else {
            self.conn.sync_aggregated_state();
        }
    }
}
