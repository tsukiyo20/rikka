use crate::routing::{Lease, Routes, Step};
use crate::{
    Result,
    config::{INJECTED_TAG, ShareConfig, StopHandle},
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

fn desktop_bounds() -> Result<orvyn_core::topology::Rect> {
    CGDisplay::active_displays()
        .map_err(|_| "display enumeration failed")?
        .into_iter()
        .map(|id| {
            let b = CGDisplay::new(id).bounds();
            orvyn_core::topology::Rect::new(
                b.origin.x.round() as i32,
                b.origin.y.round() as i32,
                b.size.width.round() as i32,
                b.size.height.round() as i32,
            )
        })
        .reduce(orvyn_core::topology::Rect::union)
        .ok_or_else(|| "no display".into())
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
struct Capture {
    conn: quinn::Connection,
    out: Sender<Frame>,
    control: StopHandle,
    routes: Routes,
    lease: Option<Lease>,
    back: (i32, i32),
    receiving: Arc<AtomicBool>,
    remote: bool,
    hidden: bool,
    failed: bool,
    held: u8,
    epoch: u64,
    source: Source,
    hz: u32,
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
        if self.remote && self.held == 0 {
            let current = self
                .control
                .routes
                .read()
                .map_err(|_| "routing unavailable")?;
            if let Some(routes) = current.as_ref().filter(|r| *r != &self.routes) {
                self.back = routes.visible_point(self.back);
                drop(current);
                self.ordered(EXIT, 0)?;
                self.dirty = false;
                self.rest = None;
                self.restore();
                return Ok(());
            }
        }
        if self.rest.is_some_and(|at| now >= at) {
            self.ordered(REST, 0)?;
        }
        if self.dirty && now >= self.next {
            let b = self.frame(MOVE, 0).bytes();
            self.conn.send_datagram(b.to_vec().into())?;
            self.next = now + self.control.period(self.hz);
            self.dirty = false;
        }
        Ok(())
    }

    fn enter(&mut self, p: (i32, i32), delta: (i32, i32)) -> Result<bool> {
        if self.control.is_stopped() {
            return Ok(false);
        }
        let current = self
            .control
            .routes
            .read()
            .map_err(|_| "routing unavailable")?;
        let routes = current.as_ref().unwrap_or(&self.routes);
        let Some(((x, y), back)) = routes.enter(p, delta) else {
            if routes.guard && routes.blocked(p) {
                let (x, y) = routes.visible_point(p);
                let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x.into(), y.into()));
                return Ok(true);
            }
            return Ok(false);
        };
        let Some(lease) = self.control.focus.acquire() else {
            return Ok(false);
        };
        self.routes = routes.clone();
        drop(current);
        self.lease = Some(lease);
        self.back = back;
        // Keep epochs distinct across pause/resume on a reused datagram channel.
        static EPOCH: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        self.epoch = EPOCH.fetch_add(1, Ordering::Relaxed);
        self.source = Source::new(self.epoch);
        self.source.sample(x, y).ok_or("invalid entry")?;
        self.ordered(ENTER, 0)?;
        self.remote = true;
        self.control.engaged.store(true, Ordering::Release);
        self.hidden = CGDisplay::main().hide_cursor().is_ok();
        Ok(true)
    }
    fn restore(&mut self) {
        if self.remote {
            self.remote = false;
            self.control.engaged.store(false, Ordering::Release);
            let (x, y) = self.back;
            let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x.into(), y.into()));
        }
        self.lease = None;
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
            if matches!(t, 6 | 7 | 27) {
                // Local drags cannot transfer; clip the drag to visible screens.
                let p = unsafe { CGEventGetLocation(e) };
                return self.enter((p.x.round() as i32, p.y.round() as i32), (0, 0));
            }
            if t == E::MouseMoved as u32 {
                let p = unsafe { CGEventGetLocation(e) };
                return self.enter((p.x.round() as i32, p.y.round() as i32), (dx, dy));
            }
            return Ok(false);
        }
        match t {
            5 | 6 | 7 | 27 => {
                let m = self.source.snapshot().motion;
                let at = (m.x as i32, m.y as i32);

                let step = self.routes.step(at, (dx, dy), self.held != 0);
                if let Step::Move((x, y)) = step {
                    if (x, y) != at {
                        self.source
                            .sample(x - at.0, y - at.1)
                            .ok_or("motion overflow")?;
                        let now = Instant::now();
                        self.dirty = true;
                        self.rest = Some(now + Duration::from_millis(18));
                        self.flush(now)?;
                    }
                } else if let Step::Return(back) = step {
                    self.back = back;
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
    let mut state = Capture {
        conn,
        out,
        routes: Routes::single(self::screen()?, screen, config.edge),
        control: stop.clone(),
        lease: None,
        back: (0, 0),
        receiving,
        remote: false,
        hidden: false,
        failed: false,
        held: 0,
        epoch: 0,
        source: Source::default(),
        hz: config.hz,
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
            let escape = unsafe { CGEventSourceKeyState(0, KeyCode::ESCAPE) };
            if escape {
                stop.emergency.store(true, Ordering::Release);
            }
            if state.conn.close_reason().is_some() || escape {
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
    origin: (i32, i32),
    held: [bool; 3],
    last: CGPoint,
}

impl MacMouse {
    fn new(origin: (i32, i32)) -> Self {
        Self {
            origin,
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
        let pos = CGPoint::new(
            f.at.motion.x as f64 + self.origin.0 as f64,
            f.at.motion.y as f64 + self.origin.1 as f64,
        );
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

    let bounds = desktop_bounds()?;
    let mut mouse = MacMouse::new((bounds.x, bounds.y));
    let mut lease = None;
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
                if unsafe { CGEventSourceKeyState(0, KeyCode::ESCAPE) } {stop.emergency.store(true,Ordering::Release);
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
        if f.kind == ENTER {
            lease = Some(stop.focus.acquire().ok_or("another pointer is active")?);
            stop.engaged.store(true, Ordering::Release);
        }
        gate.apply(f, |event| {
            stop.validate_target(&event)?;
            mouse.inject(event)
        })?;
        if !gate.is_active() && lease.take().is_some() {
            stop.engaged.store(false, Ordering::Release);
        }
        receiving.store(gate.is_active(), Ordering::SeqCst);
    }
}
