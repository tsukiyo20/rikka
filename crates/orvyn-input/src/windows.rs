use crate::{
    Result,
    config::{INJECTED_TAG, ShareConfig, StopHandle},
    protocol::*,
};
use crate::{capture::Capture as WinCapture, routing::Routes};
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

fn desktop_bounds() -> Result<orvyn_core::topology::Rect> {
    // SAFETY: dimensions and origin of the same virtual desktop used by SendInput.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        Ok(orvyn_core::topology::Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        ))
    }
}
pub fn screen() -> Result<Screen> {
    let b = desktop_bounds()?;
    Screen::decode(
        Screen {
            width: b.width,
            height: b.height,
        }
        .bytes(),
    )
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
    game: bool,
    held: [bool; 3],
}

impl Mouse {
    fn inject(&mut self, f: Frame) -> Result<()> {
        if f.kind == ENTER {
            self.game = false;
        }
        if f.kind == GAME {
            self.game = f.value == 1;
        }
        let m = f.at.motion;
        if f.kind == REL_MOVE {
            return send(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE,
                m.x as i32,
                m.y as i32,
                0,
            );
        }
        if !self.game {
            let scale = |v: i64, n: i32| ((2 * v + 1) * 32768 / i64::from(n)) as i32;
            send(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                scale(m.x, self.screen.width),
                scale(m.y, self.screen.height),
                0,
            )?;
        }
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
        self.release_buttons();
    }
}
impl Mouse {
    fn release_buttons(&mut self) {
        for (held, flag) in self.held.iter().zip(RELEASE) {
            if *held {
                let _ = send(flag, 0, 0, 0);
            }
        }
        self.held = [false; 3];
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
        game: false,
        held: [false; 3],
    };
    let mut lease = None;
    let mut keys = Keyboard::default();
    let mut gate = Gate::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = tick.tick() => {
                stop.revoke_if_blocked()?;
                if stop.reclaim.load(Ordering::Acquire)!=0{
                    mouse.release_buttons();keys.release()?;
                }else if !stop.keyboard.load(Ordering::Acquire){keys.release()?;}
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
        if f.kind == RECLAIM {
            if stop.handoff {
                stop.returning
                    .fetch_max(f.at.motion.epoch, Ordering::AcqRel);
            }
            continue;
        }
        stop.revoke_if_blocked()?;
        if stop.reclaim.load(Ordering::Acquire) != 0 {
            mouse.release_buttons();
            keys.release()?;
        }
        if f.kind == EXIT && mouse.held.contains(&true) {
            // Forced return (permission revocation or hook shutdown).
            mouse.release_buttons();
        }
        if f.kind == ENTER {
            if gate.is_active() {
                return Err("unexpected entry".into());
            }
            lease = stop.admit(f.at.motion.epoch)?;
        }
        gate.apply(f, |event| {
            if lease.is_none()
                || stop.block_receive.load(Ordering::Acquire)
                || stop.reclaim.load(Ordering::Acquire) != 0
            {
                return Ok(());
            }
            if event.kind != REL_MOVE {
                stop.validate_target(&event)?;
            }
            if event.kind == GAME && event.value == 1 && !stop.game.load(Ordering::Acquire) {
                return Err("relative input not enabled".into());
            }
            if event.kind == REL_MOVE && !stop.game.load(Ordering::Acquire) {
                return Ok(());
            }
            if matches!(event.kind, KEY_DOWN | KEY_UP) {
                if stop.keyboard.load(Ordering::Acquire) {
                    keys.apply(event)?;
                }
                return Ok(());
            }
            if event.kind == GAME {
                stop.in_game.store(event.value == 1, Ordering::Release);
            }
            let start = Instant::now();
            let result = mouse.inject(event);
            stop.inject_us.fetch_max(
                start.elapsed().as_micros().min(u32::MAX as u128) as u32,
                Ordering::Relaxed,
            );
            result
        })?;
        if !gate.is_active() && lease.is_some() {
            stop.in_game.store(false, Ordering::Release);
            stop.incoming.store(0, Ordering::Release);
            stop.reclaim.store(0, Ordering::Release);
            keys.release()?;
            stop.engaged.store(false, Ordering::Release);
            lease = None;
        }
        receiving.store(lease.is_some(), Ordering::SeqCst);
    }
}

thread_local! {
    static HOOK_STATE: Cell<*mut WinCapture> = const { Cell::new(null_mut()) };
}

impl WinCapture {
    fn enter(&mut self, p: (i32, i32), delta: (i32, i32)) -> Result<bool> {
        if !self.control.can_send() {
            return Ok(false);
        }
        let current = self
            .control
            .routes
            .read()
            .map_err(|_| "routing unavailable")?;
        let routes = current.as_ref().unwrap_or(&self.routes);
        let locked = !routes.local.is_empty()
            && self.control.fullscreen.load(Ordering::Relaxed)
            && self.control.locked.load(Ordering::Relaxed);
        let Some(((x, y), back)) = routes.enter(p, delta).filter(|_| !locked) else {
            if routes.guard && routes.blocked(p) {
                let (x, y) = routes.visible_point(p);
                self.last_local = Some((x, y));
                unsafe {
                    SetCursorPos(x, y);
                }
                return Ok(true);
            }
            return Ok(false);
        };
        let Some(lease) = self.control.focus.acquire() else {
            return Ok(false);
        };
        if !routes.local.is_empty() && routes.blocked(self.anchor) {
            let r = routes
                .local
                .iter()
                .find(|r| {
                    r.x <= back.0 && r.right() > back.0 && r.y <= back.1 && r.bottom() > back.1
                })
                .ok_or("no visible anchor")?;
            self.anchor = (r.x + r.width / 2, r.y + r.height / 2);
        }
        self.motion = crate::routing::Motion::start(routes, back);
        self.routes = routes.clone();
        drop(current);
        self.lease = Some(lease);
        self.back = back;
        if !self.begin((x, y))? {
            return Ok(false);
        }
        self.native = true;
        // SAFETY: moves cursor to the center anchor so subsequent deltas stay unclamped.
        unsafe {
            if !self.dragging {
                SetCursorPos(self.anchor.0, self.anchor.1);
            }
            // Wake GetMessage immediately to arm the negotiated keyboard hook.
            PostMessageW(null_mut(), WM_NULL, 0, 0);
        }
        Ok(true)
    }
    pub(crate) fn resume_anchor(&self) {
        // SAFETY: the capture still owns the pointer and the original UP has been delivered.
        unsafe {
            SetCursorPos(self.anchor.0, self.anchor.1);
        }
    }
    pub(crate) fn restore(&mut self) {
        if self.remote {
            self.captured = Default::default();
            self.relative.set(false, 0);
            self.control.in_game.store(false, Ordering::Release);
            self.remote = false;
            self.control.engaged.store(false, Ordering::Release);
            if std::mem::take(&mut self.native) {
                let (x, y) = self.back;
                // SAFETY: return to the selected monitor in desktop coordinates.
                unsafe {
                    SetCursorPos(x, y);
                }
            }
        }
        self.reset_target();
        self.last_local = None;
    }
    fn handle_event(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> Result<bool> {
        if info.dwExtraInfo == INJECTED_TAG as usize || info.flags & LLMHF_INJECTED != 0 {
            return Ok(false);
        }
        if msg == WM_LBUTTONUP && self.release_drag() {
            // Leave the cursor over the native drop target until OLE processes UP.
            // Retain the remote lease. flush() recenters after the OLE grace period.
            return Ok(false);
        }
        if !self.remote {
            if self.receiving.load(Ordering::Relaxed) {
                self.control.take_back(&self.out)?;
                self.last_local = None;
                return Ok(false);
            }
            if msg == WM_MOUSEMOVE {
                let at = (info.pt.x, info.pt.y);
                if unsafe { GetAsyncKeyState(VK_LBUTTON.into()) } < 0 {
                    let prev = self.last_local.replace(at).unwrap_or(at);
                    if self.drag_at(at) {
                        self.dragging = true;
                        let captured = self.enter(at, (at.0 - prev.0, at.1 - prev.1))?;
                        self.dragging = self.remote;
                        return Ok(captured);
                    }
                    return self.enter(at, (0, 0));
                }
                // Other drags must stay local.
                if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                    .iter()
                    .any(|&key| unsafe { GetAsyncKeyState(key.into()) } < 0)
                {
                    self.last_local = None;
                    return self.enter((info.pt.x, info.pt.y), (0, 0));
                }
                let (px, py) = (info.pt.x, info.pt.y);
                let (prev_x, prev_y) = self.last_local.replace((px, py)).unwrap_or((px, py));
                return self.enter((px, py), (px - prev_x, py - prev_y));
            }
            return Ok(false);
        }

        match msg {
            WM_MOUSEMOVE => {
                let anchor = if self.dragging || self.close_drop.is_some() {
                    let mut pt = windows_sys::Win32::Foundation::POINT::default();
                    if unsafe { GetCursorPos(&mut pt) } == 0 {
                        return Ok(true);
                    }
                    (pt.x, pt.y)
                } else {
                    self.anchor
                };
                let dx = info.pt.x - anchor.0;
                let dy = info.pt.y - anchor.1;
                if dx != 0 || dy != 0 {
                    if self.relative.active() {
                        if (dx, dy) != (0, 0) {
                            self.relative.sample(dx, dy)?;
                            let now = Instant::now();
                            self.dirty = true;
                            self.rest = Some(now + Duration::from_millis(18));
                            self.flush(now)?;
                        }
                        return Ok(true);
                    }
                    self.absolute(dx, dy)?;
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
    let mut state = WinCapture::new(
        conn,
        out,
        stop.clone(),
        receiving,
        Routes::single(screen()?, remote_screen, config.edge),
        config.hz,
    );
    state.anchor = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) / 2,
            GetSystemMetrics(SM_CYSCREEN) / 2,
        )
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
    // SAFETY: 10ms timer wakes GetMessageW to flush motion and check stop conditions.
    let timer = unsafe { SetTimer(null_mut(), 0, 10, None) };

    if timer == 0 {
        unsafe {
            UnhookWindowsHookEx(hook);
        }
        return Err("capture timer unavailable".into());
    }
    let mut keyboard: HHOOK = null_mut();
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let result = loop {
        let now = Instant::now();
        if state.failed {
            break Err("mouse hook or transport stopped".into());
        }
        if stop.is_stopped()
            || state
                .home
                .as_ref()
                .map_or(&state.conn, |h| &h.0)
                .close_reason()
                .is_some()
        {
            break Ok(());
        }
        if let Err(err) = state.flush(now) {
            break Err(err);
        }
        if state.key_monitor() && keyboard.is_null() {
            state.captured = Default::default();
            keyboard =
                unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), null_mut(), 0) };
            if keyboard.is_null() {
                break Err("keyboard hook unavailable".into());
            }
        } else if !state.key_monitor() && !keyboard.is_null() {
            unsafe {
                UnhookWindowsHookEx(keyboard);
            }
            keyboard = null_mut();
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
        if !keyboard.is_null() {
            UnhookWindowsHookEx(keyboard);
        }
        if timer != 0 {
            KillTimer(null_mut(), timer);
        }
        UnhookWindowsHookEx(hook);
    }
    result
}

unsafe extern "system" fn keyboard_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    let ptr = HOOK_STATE.with(Cell::get);
    if code == HC_ACTION as i32 && !ptr.is_null() {
        // SAFETY: this hook runs on the capture thread only while WinCapture lives.
        let state = unsafe { &mut *ptr };
        let info = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        if state.receiving.load(Ordering::Acquire)
            && info.flags & LLKHF_INJECTED == 0
            && state.control.take_back(&state.out).is_err()
        {
            state.failed = true;
        }
        if state.key_active() && info.flags & LLKHF_INJECTED == 0 {
            let scan = if info.scanCode > 0xff {
                0
            } else {
                info.scanCode as i32
                    | if info.flags & LLKHF_EXTENDED != 0 {
                        256
                    } else {
                        0
                    }
            };
            if let Some(scan) = crate::keys::windows_scan(
                scan,
                info.vkCode as u16,
                state.control.peer_mac,
                state.control.extended_keys,
            ) && let Some(scan) = state.captured.windows_key(
                scan,
                info.flags & LLKHF_UP == 0,
                state.control.mac_shortcuts.load(Ordering::Acquire),
            ) {
                let kind = if info.flags & LLKHF_UP == 0 {
                    KEY_DOWN
                } else {
                    KEY_UP
                };
                if !matches!(
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                        || state.ordered(kind, scan)
                    )),
                    Ok(Ok(()))
                ) {
                    state.failed = true;
                }
                return 1;
            }
        }
    }
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}

#[derive(Default)]
struct Keyboard(crate::keys::Held);
impl Keyboard {
    fn send(key: i32, down: bool) -> Result<()> {
        if key == crate::keys::FN {
            return Ok(());
        }
        let vk = crate::keys::windows_vk(key);
        let mut flags = if vk.is_some() { 0 } else { KEYEVENTF_SCANCODE };
        if key & 256 != 0 && key != 0x1fe {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let event = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk.unwrap_or(0),
                    wScan: if vk.is_some() { 0 } else { (key & 255) as u16 },
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: INJECTED_TAG as usize,
                },
            },
        };
        // SAFETY: event contains the keyboard variant with the correct INPUT size.
        if unsafe { SendInput(1, &event, size_of::<INPUT>() as i32) } != 1 {
            return Err("keyboard injection unavailable".into());
        }
        Ok(())
    }
    fn apply(&mut self, f: Frame) -> Result<()> {
        self.0.transition(f.kind, f.value, Self::send)
    }
    fn release(&mut self) -> Result<()> {
        self.0.release(Self::send)
    }
}
impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
