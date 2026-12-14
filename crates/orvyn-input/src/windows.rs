use crate::{
    Result,
    config::{Edge, INJECTED_TAG, ShareConfig, StopHandle},
    protocol::*,
};
use orvyn_core::pointer::{Button, Source};
use std::{
    cell::Cell,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

pub fn preflight() -> Result<()> {
    Ok(())
}

pub fn screen() -> Result<Screen> {
    // SAFETY: called before querying physical primary monitor dimensions.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let screen = Screen {
            width: GetSystemMetrics(SM_CXSCREEN),
            height: GetSystemMetrics(SM_CYSCREEN),
        };
        Screen::decode(screen.bytes())
    }
}

const PRESS: [u32; 3] = [
    MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_MIDDLEDOWN,
];
const RELEASE: [u32; 3] = [
    MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_MIDDLEUP,
];

fn send(flags: u32, dx: i32, dy: i32, data: i32) -> Result<()> {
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
    // SAFETY: INPUT is initialized for INPUT_MOUSE and lives through this call.
    if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } != 1 {
        return Err("SendInput failed; sharing stopped".into());
    }
    Ok(())
}

struct Mouse {
    screen: Screen,
    held: [bool; 3],
}

impl Mouse {
    fn inject(&mut self, f: Frame) -> Result<()> {
        let m = f.at.motion;
        let scale = |v: i64, n: i32| ((2 * v + 1) * 32768 / i64::from(n)) as i32;
        send(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
            scale(m.x, self.screen.width),
            scale(m.y, self.screen.height),
            0,
        )?;
        match f.kind {
            DOWN | UP => {
                let i = f.value as usize;
                let down = f.kind == DOWN;
                if self.held[i] == down {
                    return Err("unexpected button state".into());
                }
                send(if down { PRESS[i] } else { RELEASE[i] }, 0, 0, 0)?;
                self.held[i] = down;
            }
            WHEEL => send(MOUSEEVENTF_WHEEL, 0, 0, f.value)?,
            _ => {}
        }
        Ok(())
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        for (held, flag) in self.held.iter().zip(RELEASE) {
            if *held {
                let _ = send(flag, 0, 0, 0);
            }
        }
    }
}

pub async fn run_inject(
    conn: &quinn::Connection,
    mut rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    struct Reset(Arc<AtomicBool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _reset = Reset(receiving.clone());

    let mut mouse = Mouse {
        screen,
        held: [false; 3],
    };
    let mut gate = Gate::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = tick.tick() => {
                // SAFETY: only the local emergency key is queried.
                if unsafe { GetAsyncKeyState(VK_ESCAPE.into()) } < 0 {
                    return Ok(());
                }
                continue;
            }
            // read is cancellation safe; keep a partial frame across datagrams.
            n = rx.read(&mut bytes[used..]) => {
                let Some(n) = n? else { return Ok(()) };
                used += n;
                if used < LEN { continue }
                used = 0;
                Frame::parse(&bytes, screen, false)?
            }
            packet = conn.read_datagram() => Frame::parse(&packet?, screen, true)?
        };
        if f.kind == EXIT && mouse.held.contains(&true) {
            return Err("exit during drag".into());
        }
        gate.apply(f, |event| mouse.inject(event))?;
        receiving.store(gate.is_active(), Ordering::SeqCst);
    }
}

thread_local! {
    static HOOK_STATE: Cell<*mut WinCapture> = const { Cell::new(null_mut()) };
}

struct WinCapture {
    conn: quinn::Connection,
    out: Sender<Frame>,
    remote_screen: Screen,
    local_screen: Screen,
    anchor: (i32, i32),
    edge: Edge,
    receiving: Arc<AtomicBool>,
    remote: bool,
    failed: bool,
    held: u8,
    epoch: u64,
    source: Source,
    period: Duration,
    next: Instant,
    dirty: bool,
    rest: Option<Instant>,
    last_local: Option<(i32, i32)>,
}

impl WinCapture {
    fn frame(&self, kind: u8, value: i32) -> Frame {
        Frame {
            at: self.source.snapshot(),
            kind,
            value,
        }
    }

    fn ordered(&mut self, kind: u8, value: i32) -> Result<()> {
        let frame = self.frame(kind, value);
        if matches!(kind, DOWN | UP | WHEEL) {
            self.source
                .button(Button {
                    usage: if kind == WHEEL { 3 } else { value as u16 },
                    down: kind == DOWN,
                })
                .ok_or("button overflow")?;
        }
        self.dirty = false;
        self.rest = None;
        self.out.try_send(frame)?;
        Ok(())
    }

    fn flush(&mut self, now: Instant) -> Result<()> {
        if self.rest.is_some_and(|at| now >= at) {
            self.ordered(REST, 0)?;
        }
        if self.dirty && now >= self.next {
            let b = self.frame(MOVE, 0).bytes();
            self.conn.send_datagram(b.to_vec().into())?;
            self.next = now + self.period;
            self.dirty = false;
        }
        Ok(())
    }

    fn enter(&mut self, local_x: i32, local_y: i32) -> Result<()> {
        self.epoch += 1;
        self.source = Source::new(self.epoch);
        let (x, y) = match self.edge {
            Edge::Left => (
                self.remote_screen.width - 3,
                (i64::from(local_y) * i64::from(self.remote_screen.height)
                    / i64::from(self.local_screen.height)) as i32,
            ),
            Edge::Right => (
                2,
                (i64::from(local_y) * i64::from(self.remote_screen.height)
                    / i64::from(self.local_screen.height)) as i32,
            ),
            Edge::Top => (
                (i64::from(local_x) * i64::from(self.remote_screen.width)
                    / i64::from(self.local_screen.width)) as i32,
                self.remote_screen.height - 3,
            ),
            Edge::Bottom => (
                (i64::from(local_x) * i64::from(self.remote_screen.width)
                    / i64::from(self.local_screen.width)) as i32,
                2,
            ),
        };
        self.source
            .sample(
                x.clamp(0, self.remote_screen.width - 1),
                y.clamp(0, self.remote_screen.height - 1),
            )
            .ok_or("invalid entry")?;
        self.ordered(ENTER, 0)?;
        self.remote = true;
        // SAFETY: moves cursor to the center anchor so subsequent deltas stay unclamped.
        unsafe {
            SetCursorPos(self.anchor.0, self.anchor.1);
        }
        Ok(())
    }

    fn restore(&mut self) {
        if self.remote {
            self.remote = false;
            let m = self.source.snapshot().motion;
            let (x, y) = match self.edge {
                Edge::Left => (
                    6,
                    (m.y * i64::from(self.local_screen.height)
                        / i64::from(self.remote_screen.height)) as i32,
                ),
                Edge::Right => (
                    self.local_screen.width - 7,
                    (m.y * i64::from(self.local_screen.height)
                        / i64::from(self.remote_screen.height)) as i32,
                ),
                Edge::Top => (
                    (m.x * i64::from(self.local_screen.width) / i64::from(self.remote_screen.width))
                        as i32,
                    6,
                ),
                Edge::Bottom => (
                    (m.x * i64::from(self.local_screen.width) / i64::from(self.remote_screen.width))
                        as i32,
                    self.local_screen.height - 7,
                ),
            };
            // SAFETY: restores the local cursor just inside the shared edge.
            unsafe {
                SetCursorPos(
                    x.clamp(0, self.local_screen.width - 1),
                    y.clamp(0, self.local_screen.height - 1),
                );
            }
        }
    }

    fn handle_event(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> Result<bool> {
        if info.dwExtraInfo == INJECTED_TAG as usize {
            return Ok(false);
        }
        if !self.remote {
            if self.receiving.load(Ordering::Relaxed) {
                self.last_local = None;
                return Ok(false);
            }
            if msg == WM_MOUSEMOVE {
                let (px, py) = (info.pt.x, info.pt.y);
                let (prev_x, prev_y) = self.last_local.replace((px, py)).unwrap_or((px, py));
                let crossed = match self.edge {
                    Edge::Left => px <= 0 && px <= prev_x,
                    Edge::Right => px >= self.local_screen.width - 1 && px >= prev_x,
                    Edge::Top => py <= 0 && py <= prev_y,
                    Edge::Bottom => py >= self.local_screen.height - 1 && py >= prev_y,
                };
                if crossed {
                    self.enter(px, py)?;
                    return Ok(true);
                }
            }
            return Ok(false);
        }

        match msg {
            WM_MOUSEMOVE => {
                let dx = info.pt.x - self.anchor.0;
                let dy = info.pt.y - self.anchor.1;
                if dx != 0 || dy != 0 {
                    let m = self.source.snapshot().motion;
                    let at = (m.x as i32, m.y as i32);
                    if let Some((x, y)) =
                        self.remote_screen
                            .step(at, (dx, dy), self.edge, self.held != 0)
                    {
                        if (x, y) != at {
                            self.source
                                .sample(x - at.0, y - at.1)
                                .ok_or("motion overflow")?;
                            let now = Instant::now();
                            self.dirty = true;
                            self.rest = Some(now + Duration::from_millis(18));
                            self.flush(now)?;
                        }
                    } else {
                        self.ordered(EXIT, 0)?;
                        self.restore();
                    }
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONUP | WM_RBUTTONDOWN | WM_RBUTTONUP | WM_MBUTTONDOWN
            | WM_MBUTTONUP => {
                let (idx, down) = match msg {
                    WM_LBUTTONDOWN => (0, true),
                    WM_LBUTTONUP => (0, false),
                    WM_RBUTTONDOWN => (1, true),
                    WM_RBUTTONUP => (1, false),
                    WM_MBUTTONDOWN => (2, true),
                    _ => (2, false),
                };
                if down != (self.held & (1 << idx) != 0) {
                    self.held ^= 1 << idx;
                    self.ordered(if down { DOWN } else { UP }, idx)?;
                }
            }
            WM_MOUSEWHEEL => {
                let delta = ((info.mouseData >> 16) as u16 as i16) as i32;
                if delta != 0 {
                    self.ordered(WHEEL, delta.clamp(-12000, 12000))?;
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

impl Drop for WinCapture {
    fn drop(&mut self) {
        self.restore();
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let ptr = HOOK_STATE.with(Cell::get);
        if !ptr.is_null() {
            // SAFETY: `run_capture` owns `WinCapture` for the full lifetime of this hook.
            let state = unsafe { &mut *ptr };
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                state.handle_event(wparam as u32, info)
            })) {
                Ok(Ok(true)) => return 1,
                Ok(Ok(false)) => {}
                _ => {
                    state.failed = true;
                    return 1;
                }
            }
        }
    }
    // SAFETY: forwarding unhandled events to the next hook in the chain.
    unsafe { CallNextHookEx(null_mut(), code, wparam, lparam) }
}

pub fn run_capture(
    conn: quinn::Connection,
    out: Sender<Frame>,
    remote_screen: Screen,
    config: ShareConfig,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    let local_screen = screen()?;
    let mut state = WinCapture {
        conn,
        out,
        remote_screen,
        local_screen,
        anchor: (local_screen.width / 2, local_screen.height / 2),
        edge: config.edge,
        receiving,
        remote: false,
        failed: false,
        held: 0,
        epoch: 0,
        source: Source::default(),
        period: Duration::from_secs_f64(1. / config.hz as f64),
        next: Instant::now(),
        dirty: false,
        rest: None,
        last_local: None,
    };

    HOOK_STATE.with(|slot| slot.set(&raw mut state));
    struct ClearHook;
    impl Drop for ClearHook {
        fn drop(&mut self) {
            HOOK_STATE.with(|slot| slot.set(null_mut()));
        }
    }
    let _clear = ClearHook;

    // SAFETY: installs a thread-bound low-level mouse hook serviced by GetMessageW below.
    let hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), null_mut(), 0) };
    if hook.is_null() {
        return Err("SetWindowsHookExW failed".into());
    }
    // SAFETY: 10ms timer wakes GetMessageW to flush motion and check stop/Esc conditions.
    let timer = unsafe { SetTimer(null_mut(), 0, 10, None) };

    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let result = loop {
        let now = Instant::now();
        if state.failed {
            break Err("mouse hook or transport stopped".into());
        }
        if stop.is_stopped()
            || state.conn.close_reason().is_some()
            || unsafe { GetAsyncKeyState(VK_ESCAPE.into()) } < 0
        {
            if state.remote {
                let _ = state.ordered(EXIT, 0);
            }
            break Ok(());
        }
        if let Err(err) = state.flush(now) {
            break Err(err);
        }
        // SAFETY: standard Win32 message loop for this capture thread.
        let status = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if status <= 0 {
            break Ok(());
        }
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };

    // SAFETY: clean up timer and hook before dropping `WinCapture`.
    unsafe {
        if timer != 0 {
            KillTimer(null_mut(), timer);
        }
        UnhookWindowsHookEx(hook);
    }
    result
}
