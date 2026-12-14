use crate::{
    Result,
    config::{Edge, INJECTED_TAG, ShareConfig, StopHandle},
    protocol::*,
};
use core_foundation::{
    base::TCFType,
    mach_port::{CFMachPort, CFMachPortInvalidate, CFMachPortRef},
    runloop::{CFRunLoop, kCFRunLoopDefaultMode},
};
use core_graphics::{
    display::CGDisplay,
    event::{CGEventType as E, EventField as Field, KeyCode},
    geometry::CGPoint,
};
use orvyn_core::pointer::{Button, Source};
use std::{
    ffi::c_void,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;

// The high-level event tap wrapper passes through events on None. An active
// filter must return a null event to suppress a mouse action on the Mac.
type Event = *mut c_void;
type Callback = unsafe extern "C" fn(*mut c_void, u32, Event, *mut c_void) -> Event;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventTapCreate(
        location: u32,
        place: u32,
        options: u32,
        mask: u64,
        callback: Callback,
        info: *mut c_void,
    ) -> CFMachPortRef;
    fn CGEventTapEnable(port: CFMachPortRef, enable: bool);
    fn CGEventTapIsEnabled(port: CFMachPortRef) -> bool;
    fn CGEventGetLocation(event: Event) -> CGPoint;
    fn CGEventGetIntegerValueField(event: Event, field: u32) -> i64;
    fn CGEventSetIntegerValueField(event: Event, field: u32, value: i64);
    fn CGEventSourceKeyState(state: i32, key: u16) -> bool;
    fn CGEventCreateMouseEvent(
        source: *mut c_void,
        mouse_type: u32,
        position: CGPoint,
        mouse_button: u32,
    ) -> Event;
    fn CGEventCreateScrollWheelEvent(
        source: *mut c_void,
        units: u32,
        wheel_count: u32,
        wheel1: i32,
    ) -> Event;
    fn CGEventPost(tap: u32, event: Event);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(cf: *const c_void);
}

#[link(name = "ApplicationServices", kind = "framework")]
unsafe extern "C" {
    fn AXIsProcessTrusted() -> bool;
}

pub fn preflight() -> Result<()> {
    // SAFETY: this call only reads the process permission.
    if !unsafe { AXIsProcessTrusted() } {
        return Err(
            "请在“系统设置 → 隐私与安全性 → 辅助功能”中允许 Orvyn，然后重新打开应用。".into(),
        );
    }
    Ok(())
}

pub fn screen() -> Result<Screen> {
    let size = CGDisplay::main().bounds().size;
    let screen = Screen {
        width: size.width.round() as i32,
        height: size.height.round() as i32,
    };
    Screen::decode(screen.bytes())
}

struct Capture {
    conn: quinn::Connection,
    out: Sender<Frame>,
    screen: Screen,
    edge: Edge,
    width: f64,
    height: f64,
    receiving: Arc<AtomicBool>,
    remote: bool,
    hidden: bool,
    failed: bool,
    held: u8,
    epoch: u64,
    source: Source,
    period: Duration,
    next: Instant,
    dirty: bool,
    rest: Option<Instant>,
}

impl Capture {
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

    fn enter(&mut self, p: CGPoint) -> Result<()> {
        self.epoch += 1;
        self.source = Source::new(self.epoch);
        let (x, y) = match self.edge {
            Edge::Left => (
                self.screen.width - 3,
                (p.y * self.screen.height as f64 / self.height) as i32,
            ),
            Edge::Right => (2, (p.y * self.screen.height as f64 / self.height) as i32),
            Edge::Top => (
                (p.x * self.screen.width as f64 / self.width) as i32,
                self.screen.height - 3,
            ),
            Edge::Bottom => ((p.x * self.screen.width as f64 / self.width) as i32, 2),
        };
        self.source
            .sample(
                x.clamp(0, self.screen.width - 1),
                y.clamp(0, self.screen.height - 1),
            )
            .ok_or("invalid entry")?;
        self.ordered(ENTER, 0)?;
        self.remote = true;
        self.hidden = CGDisplay::main().hide_cursor().is_ok();
        Ok(())
    }

    fn restore(&mut self) {
        if self.remote {
            self.remote = false;
            let m = self.source.snapshot().motion;
            let (x, y) = match self.edge {
                Edge::Left => (6., m.y as f64 * self.height / self.screen.height as f64),
                Edge::Right => (
                    self.width - 7.,
                    m.y as f64 * self.height / self.screen.height as f64,
                ),
                Edge::Top => (m.x as f64 * self.width / self.screen.width as f64, 6.),
                Edge::Bottom => (
                    m.x as f64 * self.width / self.screen.width as f64,
                    self.height - 7.,
                ),
            };
            let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(
                x.clamp(0., self.width - 1.),
                y.clamp(0., self.height - 1.),
            ));
        }
        if self.hidden {
            let _ = CGDisplay::main().show_cursor();
            self.hidden = false;
        }
    }

    fn event(&mut self, t: u32, e: Event) -> Result<bool> {
        // SAFETY: Core Graphics owns this non-null event for this callback.
        let user_data = unsafe { CGEventGetIntegerValueField(e, Field::EVENT_SOURCE_USER_DATA) };
        if user_data as u64 == INJECTED_TAG {
            return Ok(false);
        }
        let field = |id| unsafe { CGEventGetIntegerValueField(e, id) } as i32;
        let dx = field(Field::MOUSE_EVENT_DELTA_X);
        let dy = field(Field::MOUSE_EVENT_DELTA_Y);
        if !self.remote {
            if self.receiving.load(Ordering::Relaxed) {
                return Ok(false);
            }
            if t == E::MouseMoved as u32 {
                let p = unsafe { CGEventGetLocation(e) };
                let crossed = match self.edge {
                    Edge::Left => p.x <= 0. && dx < 0,
                    Edge::Right => p.x >= self.width - 1. && dx > 0,
                    Edge::Top => p.y <= 0. && dy < 0,
                    Edge::Bottom => p.y >= self.height - 1. && dy > 0,
                };
                if crossed {
                    self.enter(p)?;
                    return Ok(true);
                }
            }
            return Ok(false);
        }
        match t {
            5 | 6 | 7 | 27 => {
                let m = self.source.snapshot().motion;
                let at = (m.x as i32, m.y as i32);
                let delta = (dx, dy);
                if let Some((x, y)) = self.screen.step(at, delta, self.edge, self.held != 0) {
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
            1..=4 | 25 | 26 => {
                let i = field(Field::MOUSE_EVENT_BUTTON_NUMBER);
                if (0..=2).contains(&i) {
                    let down = matches!(t, 1 | 3 | 25);
                    if down != (self.held & (1 << i) != 0) {
                        self.held ^= 1 << i;
                        self.ordered(if down { DOWN } else { UP }, i)?;
                    }
                }
            }
            22 => {
                let lines = field(Field::SCROLL_WHEEL_EVENT_DELTA_AXIS_1);
                let amount = if lines != 0 {
                    lines.saturating_mul(120)
                } else {
                    field(Field::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_1).saturating_mul(4)
                };
                if amount != 0 {
                    self.ordered(WHEEL, amount.clamp(-12000, 12000))?;
                }
            }
            _ => {}
        }
        Ok(true)
    }
}

impl Drop for Capture {
    fn drop(&mut self) {
        self.restore()
    }
}

unsafe extern "C" fn callback(_proxy: *mut c_void, t: u32, e: Event, info: *mut c_void) -> Event {
    // SAFETY: run owns the capture until the tap is invalidated. Callbacks
    // execute synchronously on this thread inside CFRunLoopRunInMode.
    let state = unsafe { &mut *info.cast::<Capture>() };
    if t >= 0xffff_fffe || e.is_null() || state.failed {
        state.failed = true;
        return e;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.event(t, e))) {
        Ok(Ok(true)) => null_mut(),
        Ok(Ok(false)) => e,
        _ => {
            state.failed = true;
            null_mut()
        }
    }
}

pub fn run_capture(
    conn: quinn::Connection,
    out: Sender<Frame>,
    screen: Screen,
    config: ShareConfig,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    let size = CGDisplay::main().bounds().size;
    let mut state = Capture {
        conn,
        out,
        screen,
        edge: config.edge,
        width: size.width,
        height: size.height,
        receiving,
        remote: false,
        hidden: false,
        failed: false,
        held: 0,
        epoch: 0,
        source: Source::default(),
        period: Duration::from_secs_f64(1. / config.hz as f64),
        next: Instant::now(),
        dirty: false,
        rest: None,
    };
    let mask = [
        E::LeftMouseDown,
        E::LeftMouseUp,
        E::RightMouseDown,
        E::RightMouseUp,
        E::MouseMoved,
        E::LeftMouseDragged,
        E::RightMouseDragged,
        E::ScrollWheel,
        E::OtherMouseDown,
        E::OtherMouseUp,
        E::OtherMouseDragged,
    ]
    .iter()
    .fold(0u64, |m, e| m | (1 << (*e as u32)));
    // SAFETY: session tap, head insert, active filtering. No keyboard events.
    let raw = unsafe { CGEventTapCreate(1, 0, 0, mask, callback, (&raw mut state).cast()) };
    if raw.is_null() {
        return Err("无法创建鼠标事件拦截器，请检查系统设置中的辅助功能权限后重试。".into());
    }
    let port = unsafe { CFMachPort::wrap_under_create_rule(raw) };
    let source = port
        .create_runloop_source(0)
        .map_err(|_| "run loop unavailable")?;
    let current = CFRunLoop::get_current();
    let mode = unsafe { kCFRunLoopDefaultMode };
    current.add_source(&source, mode);
    unsafe { CGEventTapEnable(raw, true) };
    let mut check = Instant::now();
    let result = loop {
        let now = Instant::now();
        if state.failed {
            break Err("mouse tap or transport stopped".into());
        }
        if stop.is_stopped() {
            if state.remote {
                let _ = state.ordered(EXIT, 0);
            }
            break Ok(());
        }
        if now >= check {
            if state.conn.close_reason().is_some()
                || unsafe { CGEventSourceKeyState(0, KeyCode::ESCAPE) }
            {
                if state.remote {
                    let _ = state.ordered(EXIT, 0);
                }
                break Ok(());
            }
            if !unsafe { CGEventTapIsEnabled(raw) } {
                break Err("mouse tap disabled".into());
            }
            check = now + Duration::from_millis(10);
        }
        if let Err(err) = state.flush(now) {
            break Err(err);
        }
        let deadline = if state.dirty {
            state.next.min(check)
        } else {
            check
        };
        CFRunLoop::run_in_mode(mode, deadline.saturating_duration_since(now), true);
    };
    unsafe {
        CGEventTapEnable(raw, false);
        CFMachPortInvalidate(raw)
    };
    current.remove_source(&source, mode);
    result
}

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_SCROLL_UNIT_PIXEL: u32 = 0;
const K_CG_SCROLL_UNIT_LINE: u32 = 1;

fn post_tagged(event: Event) -> Result<()> {
    if event.is_null() {
        return Err("failed to create CGEvent".into());
    }
    // SAFETY: `event` is a freshly created, non-null CGEventRef owned here.
    unsafe {
        CGEventSetIntegerValueField(event, Field::EVENT_SOURCE_USER_DATA, INJECTED_TAG as i64);
        CGEventPost(K_CG_HID_EVENT_TAP, event);
        CFRelease(event.cast());
    }
    Ok(())
}

struct MacMouse {
    held: [bool; 3],
    last: CGPoint,
}

impl MacMouse {
    fn new() -> Self {
        Self {
            held: [false; 3],
            last: CGPoint::new(0., 0.),
        }
    }

    fn move_event_type(&self) -> (u32, u32) {
        if self.held[0] {
            (E::LeftMouseDragged as u32, 0)
        } else if self.held[1] {
            (E::RightMouseDragged as u32, 1)
        } else if self.held[2] {
            (E::OtherMouseDragged as u32, 2)
        } else {
            (E::MouseMoved as u32, 0)
        }
    }

    fn inject(&mut self, f: Frame) -> Result<()> {
        let pos = CGPoint::new(f.at.motion.x as f64, f.at.motion.y as f64);
        self.last = pos;
        let (move_type, move_btn) = self.move_event_type();
        // SAFETY: creating a standalone CoreGraphics mouse event.
        let mv = unsafe { CGEventCreateMouseEvent(null_mut(), move_type, pos, move_btn) };
        post_tagged(mv)?;

        match f.kind {
            DOWN | UP => {
                let i = f.value as usize;
                let down = f.kind == DOWN;
                if self.held[i] == down {
                    return Err("unexpected button state".into());
                }
                let kind = match (i, down) {
                    (0, true) => E::LeftMouseDown as u32,
                    (0, false) => E::LeftMouseUp as u32,
                    (1, true) => E::RightMouseDown as u32,
                    (1, false) => E::RightMouseUp as u32,
                    (_, true) => E::OtherMouseDown as u32,
                    (_, false) => E::OtherMouseUp as u32,
                };
                // SAFETY: creating a standalone CoreGraphics button event.
                let ev = unsafe { CGEventCreateMouseEvent(null_mut(), kind, pos, i as u32) };
                post_tagged(ev)?;
                self.held[i] = down;
            }
            WHEEL => {
                let (unit, delta) = if f.value.abs() >= 120 {
                    (K_CG_SCROLL_UNIT_LINE, f.value / 120)
                } else {
                    (K_CG_SCROLL_UNIT_PIXEL, f.value / 4)
                };
                if delta != 0 {
                    // SAFETY: creating a single-axis vertical scroll wheel event.
                    let ev = unsafe { CGEventCreateScrollWheelEvent(null_mut(), unit, 1, delta) };
                    post_tagged(ev)?;
                }
            }
            _ => {}
        }
        Ok(())
    }
}

impl Drop for MacMouse {
    fn drop(&mut self) {
        for (i, held) in self.held.iter().enumerate() {
            if *held {
                let kind = match i {
                    0 => E::LeftMouseUp as u32,
                    1 => E::RightMouseUp as u32,
                    _ => E::OtherMouseUp as u32,
                };
                // SAFETY: releasing a held mouse button during cleanup.
                let ev = unsafe { CGEventCreateMouseEvent(null_mut(), kind, self.last, i as u32) };
                let _ = post_tagged(ev);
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

    let mut mouse = MacMouse::new();
    let mut gate = Gate::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = tick.tick() => {
                // SAFETY: reading local Esc state as an emergency stop.
                if unsafe { CGEventSourceKeyState(0, KeyCode::ESCAPE) } {
                    return Ok(());
                }
                continue;
            }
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
