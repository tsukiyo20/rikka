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
    event::{CGEventType as E, EventField as Field},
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
pub(super) type Event = *mut c_void;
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
    fn CGEventCreateKeyboardEvent(source: *mut c_void, key: u16, down: bool) -> Event;
    fn CGEventGetFlags(event: Event) -> u64;
    fn CGEventSetType(event: Event, kind: u32);
    fn CGEventSetFlags(event: Event, flags: u64);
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
    motion: crate::routing::Motion,
    routes: Routes,
    lease: Option<Lease>,
    back: (i32, i32),
    receiving: Arc<AtomicBool>,
    remote: bool,
    detached: bool,
    hidden: bool,
    failed: bool,
    captured: crate::keys::Captured,
    held: u8,
    epoch: u64,
    source: Source,
    relative: Relative,
    hz: u32,
    next: Instant,
    dirty: bool,
    rest: Option<Instant>,
}

impl Capture {
    fn frame(&self, kind: u8, value: i32) -> Frame {
        self.relative.frame(Frame {
            at: self.source.snapshot(),
            kind,
            value,
        })
    }

    fn key_monitor(&self) -> bool {
        self.key_active()
            || (self.control.handoff
                && self.receiving.load(Ordering::Acquire)
                && self.control.keyboard.load(Ordering::Acquire))
    }
    fn key_active(&self) -> bool {
        self.remote
            && !self.failed
            && !self.control.is_stopped()
            && self.control.keyboard.load(Ordering::Acquire)
    }
    fn ordered(&mut self, kind: u8, value: i32) -> Result<()> {
        if matches!(kind, KEY_DOWN | KEY_UP)
            && let Some(toggle) = self.captured.game_key(
                value,
                kind == KEY_DOWN,
                self.control.game.load(Ordering::Acquire) && self.held == 0,
            )
        {
            if toggle {
                self.set_game(!self.relative.active())?;
            }
            return Ok(());
        }
        if kind != REST
            && (self.relative.active() || matches!(kind, GAME | KEY_DOWN | KEY_UP))
            && (self.dirty || self.rest.is_some())
        {
            self.out.try_send(self.frame(REST, 0))?;
        }
        let frame = self.frame(kind, value);
        if matches!(kind, GAME | DOWN | UP | WHEEL | KEY_DOWN | KEY_UP) {
            self.source
                .button(Button {
                    usage: if kind == WHEEL { 3 } else { value as u16 },
                    down: matches!(kind, DOWN | KEY_DOWN),
                })
                .ok_or("button overflow")?;
        }
        self.dirty = false;
        self.rest = None;
        self.out.try_send(frame)?;
        Ok(())
    }

    fn set_game(&mut self, enabled: bool) -> Result<()> {
        self.ordered(GAME, i32::from(enabled))?;
        self.relative.set(enabled, self.epoch);
        self.control.in_game.store(enabled, Ordering::Release);
        Ok(())
    }
    fn flush(&mut self, now: Instant) -> Result<()> {
        if self.relative.active()
            && (!self.control.game.load(Ordering::Acquire) || !self.key_active())
        {
            self.set_game(false)?;
        }
        if self.remote && self.control.returning.swap(0, Ordering::AcqRel) == self.epoch {
            self.ordered(EXIT, 0)?;
            self.held = 0;
            self.restore();
            return Ok(());
        }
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
        let locked = !routes.local.is_empty()
            && self.control.fullscreen.load(Ordering::Relaxed)
            && self.control.locked.load(Ordering::Relaxed);
        let Some(((x, y), back)) = routes.enter(p, delta).filter(|_| !locked) else {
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
        self.motion = crate::routing::Motion::start(routes, back);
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
        self.detached = CGDisplay::associate_mouse_and_mouse_cursor_position(false).is_ok();
        if let Some(tile) = self.routes.excluded.first() {
            // On a shared physical panel park the cursor outside visible outputs.
            let point = (tile.x + tile.width / 2, tile.y + tile.height / 2);
            if self.routes.blocked(point) {
                let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(
                    point.0.into(),
                    point.1.into(),
                ));
            }
        }
        Ok(true)
    }
    fn restore(&mut self) {
        if self.remote {
            self.captured = Default::default();
            self.relative.set(false, 0);
            self.control.in_game.store(false, Ordering::Release);
            self.remote = false;
            self.control.engaged.store(false, Ordering::Release);
            if self.detached {
                let _ = CGDisplay::associate_mouse_and_mouse_cursor_position(true);
                self.detached = false;
            }
            let (x, y) = self.back;
            let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x.into(), y.into()));
        }

        if self.hidden {
            let _ = CGDisplay::main().show_cursor();
            self.hidden = false;
        }
        self.lease = None;
    }

    fn event(&mut self, t: u32, e: Event) -> Result<bool> {
        // SAFETY: Core Graphics owns this non-null event for this callback.
        let user_data = unsafe { CGEventGetIntegerValueField(e, Field::EVENT_SOURCE_USER_DATA) };
        if user_data as u64 == INJECTED_TAG {
            return Ok(false);
        }
        let media = if t == 14 {
            if !self.control.extended_keys {
                return Ok(false);
            }
            let Some(key) = crate::media::read(e) else {
                return Ok(false);
            };
            Some(key)
        } else {
            None
        };
        let field = |id| unsafe { CGEventGetIntegerValueField(e, id) } as i32;
        if self.receiving.load(Ordering::Acquire) {
            if t != 5
                || field(Field::MOUSE_EVENT_DELTA_X) != 0
                || field(Field::MOUSE_EVENT_DELTA_Y) != 0
            {
                self.control.take_back(&self.out)?;
            }
            return Ok(false);
        }
        if let Some((scan, down, repeat)) = media {
            if !self.key_active() || !self.captured.forward(scan, down, repeat) {
                return Ok(false);
            }
            self.ordered(if down { KEY_DOWN } else { KEY_UP }, scan)?;
            return Ok(true);
        }
        if matches!(t, 10..=12) {
            if !self.key_active() {
                return Ok(false);
            }
            let code = field(Field::KEYBOARD_EVENT_KEYCODE) as u16;
            let Some(scan) = crate::keys::mac_scan(code, self.control.extended_keys) else {
                return Ok(false);
            };
            // Caps Lock emits a flags change per toggle, not a physical up/down pair.
            if t == 12 && scan == crate::keys::CAPS {
                self.ordered(KEY_DOWN, scan)?;
                self.ordered(KEY_UP, scan)?;
                return Ok(true);
            }
            if scan == crate::keys::FN && !self.control.peer_mac {
                // Arrows also carry the secondary Fn flag. Only key 63 tracks physical Fn.
                self.captured.function_down = if t == 12 {
                    unsafe { CGEventGetFlags(e) & (1 << 23) != 0 }
                } else {
                    t == 10
                };
                return Ok(true);
            }
            let down = if t == 12 {
                let Some((bit, _)) = modifier(code) else {
                    return Ok(false);
                };
                unsafe { CGEventGetFlags(e) & bit != 0 }
            } else {
                t == 10
            };
            if !self.captured.forward(
                scan,
                down,
                t == 10 && field(Field::KEYBOARD_EVENT_AUTOREPEAT) != 0,
            ) {
                return Ok(false);
            }
            let scan = self
                .captured
                .navigation(scan, down, self.captured.function_down);
            self.ordered(if down { KEY_DOWN } else { KEY_UP }, scan)?;
            return Ok(true);
        }
        let dx = field(Field::MOUSE_EVENT_DELTA_X);
        let dy = field(Field::MOUSE_EVENT_DELTA_Y);
        if !self.remote {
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
                let m = self.source.snapshot().motion;
                let at = (m.x as i32, m.y as i32);

                let step = self.routes.step(
                    at,
                    self.motion.scale(&self.routes, at, (dx, dy)),
                    self.held != 0,
                );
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
    allow_background_cursor();
    let mut state = Capture {
        conn,
        out,
        motion: Default::default(),
        routes: Routes::single(self::screen()?, screen, config.edge),
        control: stop.clone(),
        lease: None,
        back: (0, 0),
        receiving,
        remote: false,
        detached: false,
        hidden: false,
        failed: false,
        captured: Default::default(),
        held: 0,
        epoch: 0,
        source: Source::default(),
        relative: Default::default(),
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
    // Keep keyboard interception scoped to a negotiated remote focus.
    let mut keyboard = None;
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
            if state.conn.close_reason().is_some() {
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
        if state.key_monitor() && keyboard.is_none() {
            let tap = unsafe {
                CGEventTapCreate(
                    1,
                    0,
                    0,
                    (1 << 10) | (1 << 11) | (1 << 12) | (1 << 14),
                    callback,
                    (&raw mut state).cast(),
                )
            };
            if tap.is_null() {
                break Err("keyboard tap unavailable".into());
            }
            let port = unsafe { CFMachPort::wrap_under_create_rule(tap) };
            let Ok(src) = port.create_runloop_source(0) else {
                break Err("keyboard run loop unavailable".into());
            };
            current.add_source(&src, mode);
            state.captured = Default::default();
            keyboard = Some((port, src));
        } else if !state.key_monitor()
            && let Some((port, src)) = keyboard.take()
        {
            unsafe { CFMachPortInvalidate(port.as_concrete_TypeRef()) };
            current.remove_source(&src, mode);
        }
        let deadline = if state.dirty {
            state.next.min(check)
        } else {
            check
        };
        CFRunLoop::run_in_mode(mode, deadline.saturating_duration_since(now), true);
    };
    unsafe {
        if let Some((port, src)) = keyboard.take() {
            CFMachPortInvalidate(port.as_concrete_TypeRef());
            current.remove_source(&src, mode);
        }
        CGEventTapEnable(raw, false);
        CFMachPortInvalidate(raw)
    };
    current.remove_source(&source, mode);
    result
}

const K_CG_HID_EVENT_TAP: u32 = 0;
const K_CG_SCROLL_UNIT_PIXEL: u32 = 0;
const K_CG_SCROLL_UNIT_LINE: u32 = 1;

pub(super) fn post_borrowed(event: Event) {
    // SAFETY: the caller retains the event until posting completes.
    unsafe {
        CGEventSetIntegerValueField(event, Field::EVENT_SOURCE_USER_DATA, INJECTED_TAG as i64);
        CGEventPost(K_CG_HID_EVENT_TAP, event);
    }
}

fn post_tagged(event: Event) -> Result<()> {
    if event.is_null() {
        return Err("failed to create CGEvent".into());
    }
    // SAFETY: `event` is a freshly created, non-null CGEventRef owned here.
    unsafe {
        post_borrowed(event);
        CFRelease(event.cast());
    }
    Ok(())
}

struct MacMouse {
    origin: (i32, i32),
    game: bool,
    held: [bool; 3],
    last: CGPoint,
}

impl MacMouse {
    fn new(origin: (i32, i32)) -> Self {
        Self {
            origin,
            game: false,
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

    fn motion_event(&self, pos: CGPoint, f: Frame) -> Event {
        let (move_type, move_btn) = self.move_event_type();
        // SAFETY: creating a standalone CoreGraphics mouse event.
        let mv = unsafe { CGEventCreateMouseEvent(null_mut(), move_type, pos, move_btn) };
        if f.kind == REL_MOVE && !mv.is_null() {
            // Keep the cursor anchored for clients reading CGEvent deltas.
            unsafe {
                CGEventSetIntegerValueField(mv, Field::MOUSE_EVENT_DELTA_X, f.at.motion.x);
                CGEventSetIntegerValueField(mv, Field::MOUSE_EVENT_DELTA_Y, f.at.motion.y);
            }
        }
        mv
    }

    fn inject(&mut self, f: Frame) -> Result<()> {
        if f.kind == ENTER {
            self.game = false;
        }
        if f.kind == GAME {
            self.game = f.value == 1;
        }
        let pos = CGPoint::new(
            f.at.motion.x as f64 + self.origin.0 as f64,
            f.at.motion.y as f64 + self.origin.1 as f64,
        );
        let pos = if self.game { self.last } else { pos };
        self.last = pos;
        if !self.game || f.kind == REL_MOVE {
            let mv = self.motion_event(pos, f);
            post_tagged(mv)?;
        }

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
        self.release_buttons();
    }
}
impl MacMouse {
    fn release_buttons(&mut self) {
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

    let bounds = desktop_bounds()?;
    let mut mouse = MacMouse::new((bounds.x, bounds.y));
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
                if stop.reclaim.load(Ordering::Acquire)!=0{
                    mouse.release_buttons();keys.release()?;
                }else if !stop.keyboard.load(Ordering::Acquire){keys.release()?;}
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
        if f.kind == RECLAIM {
            if stop.handoff {
                stop.returning
                    .fetch_max(f.at.motion.epoch, Ordering::AcqRel);
            }
            continue;
        }
        if stop.reclaim.load(Ordering::Acquire) != 0 {
            mouse.release_buttons();
            keys.release()?;
        }
        if f.kind == EXIT && mouse.held.contains(&true) {
            return Err("exit during drag".into());
        }
        if f.kind == ENTER {
            stop.incoming.store(f.at.motion.epoch, Ordering::Release);
            lease = Some(stop.focus.acquire().ok_or("another pointer is active")?);
            stop.engaged.store(true, Ordering::Release);
        }
        gate.apply(f, |event| {
            if stop.reclaim.load(Ordering::Acquire) != 0 {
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
            lease = None;
            stop.engaged.store(false, Ordering::Release);
        }
        receiving.store(gate.is_active(), Ordering::SeqCst);
    }
}

// The public cursor APIs may be ignored for background apps. Resolve
// WindowServer's optional per-connection property without a hard dependency.
fn allow_background_cursor() {
    use core_foundation::{boolean::CFBoolean, string::CFString};
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }
    type Connection = unsafe extern "C" fn() -> i32;
    type Set = unsafe extern "C" fn(i32, i32, *const c_void, *const c_void) -> i32;
    // SAFETY: Darwin RTLD_DEFAULT, checked pointers and the CGS C ABI.
    unsafe {
        let handle = (-2isize) as *mut c_void;
        let get = dlsym(handle, c"_CGSDefaultConnection".as_ptr());
        let set = dlsym(handle, c"CGSSetConnectionProperty".as_ptr());
        if get.is_null() || set.is_null() {
            return;
        }
        let id = std::mem::transmute::<*mut c_void, Connection>(get)();
        let property = CFString::new("SetsCursorInBackground");
        let value = CFBoolean::true_value();
        std::mem::transmute::<*mut c_void, Set>(set)(
            id,
            id,
            property.as_CFTypeRef(),
            value.as_CFTypeRef(),
        );
    }
}

// NX device masks distinguish left/right even if both are pressed.
fn modifier(code: u16) -> Option<(u64, u64)> {
    Some(match code {
        56 => (2, 1 << 17),
        60 => (4, 1 << 17),
        59 => (1, 1 << 18),
        62 => (0x2000, 1 << 18),
        58 => (0x20, 1 << 19),
        61 => (0x40, 1 << 19),
        55 => (8, 1 << 20),
        54 => (16, 1 << 20),
        63 => (1 << 23, 1 << 23),
        _ => return None,
    })
}

#[derive(Default)]
struct Keyboard {
    held: crate::keys::Held,
    flags: u64,
}
impl Keyboard {
    fn next_flags(mut next: u64, key: u16, down: bool, repeat: bool) -> Option<u64> {
        if key == 57 {
            if !down || repeat {
                return None;
            }
            next ^= 1 << 16;
        }
        if let Some((bit, group)) = modifier(key) {
            if down {
                next |= bit | group;
            } else {
                next &= !bit;
                if !(54..=62)
                    .filter_map(modifier)
                    .any(|(b, g)| g == group && next & b != 0)
                {
                    next &= !group;
                }
            }
        }
        Some(next)
    }
    fn send(flags: &mut u64, scan: i32, down: bool, repeat: bool) -> Result<()> {
        if let Some(&(_, _, nx)) = crate::keys::MEDIA.iter().find(|m| m.0 == scan) {
            return crate::media::send(nx, down, repeat);
        }
        let Some(key) = crate::keys::apple(scan) else {
            return Ok(());
        };
        let Some(next) = Self::next_flags(*flags, key, down, repeat) else {
            return Ok(());
        };
        // SAFETY: own the created event until post_tagged consumes it.
        unsafe {
            let e = CGEventCreateKeyboardEvent(null_mut(), key, down);
            if !e.is_null() {
                if matches!(scan, crate::keys::CAPS | crate::keys::FN) {
                    CGEventSetType(e, 12);
                }
                CGEventSetFlags(e, next);
            }
            post_tagged(e)?;
        }
        *flags = next;
        Ok(())
    }
    fn apply(&mut self, f: Frame) -> Result<()> {
        let repeat = f.kind == KEY_DOWN && self.held.contains(f.value);
        self.held.transition(f.kind, f.value, |k, d| {
            Self::send(&mut self.flags, k, d, repeat)
        })
    }
    fn release(&mut self) -> Result<()> {
        self.held
            .release(|k, d| Self::send(&mut self.flags, k, d, false))
    }
}
impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = self.release();
    }
}

#[test]
fn caps_is_a_toggle_and_fn_is_momentary() {
    let caps = Keyboard::next_flags(0, 57, true, false).unwrap();
    assert_eq!(caps, 1 << 16);
    assert_eq!(Keyboard::next_flags(caps, 57, true, true), None);
    assert_eq!(Keyboard::next_flags(caps, 57, false, false), None);
    let both = Keyboard::next_flags(caps, 63, true, false).unwrap();
    assert_eq!(both, caps | (1 << 23));
    assert_eq!(Keyboard::next_flags(both, 63, false, false), Some(caps));
    assert_eq!(Keyboard::next_flags(caps, 57, true, false), Some(0));
}

#[test]
fn relative_event_exposes_signed_deltas_without_moving_the_anchor() {
    let mouse = MacMouse::new((0, 0));
    let mut f = Frame::reclaim(1);
    f.kind = REL_MOVE;
    f.at.motion.x = -251;
    f.at.motion.y = 379;
    let anchor = CGPoint::new(100., 150.);
    let event = mouse.motion_event(anchor, f);
    assert!(!event.is_null());
    // Read the constructed event without posting it into the user's session.
    unsafe {
        assert_eq!(
            CGEventGetIntegerValueField(event, Field::MOUSE_EVENT_DELTA_X),
            -251
        );
        assert_eq!(
            CGEventGetIntegerValueField(event, Field::MOUSE_EVENT_DELTA_Y),
            379
        );
        let point = CGEventGetLocation(event);
        assert_eq!((point.x, point.y), (anchor.x, anchor.y));
        CFRelease(event.cast());
    }
}
