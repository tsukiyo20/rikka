//! Tagged CoreGraphics mouse and keyboard events.
use super::*;

use crate::inject::{KeySink, MouseSink};
const K_CG_SCROLL_UNIT_PIXEL: u32 = 0;
const K_CG_SCROLL_UNIT_LINE: u32 = 1;
const K_IOPM_USER_ACTIVE_LOCAL: u32 = 0;
const DOUBLE_CLICK_WINDOW: Duration = Duration::from_millis(500);
const DOUBLE_CLICK_RADIUS: f64 = 5.0;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionDeclareUserActivity(
        assertion_name: core_foundation::string::CFStringRef,
        user_type: u32,
        assertion_id: *mut u32,
    ) -> i32;
}

/// Wake a sleeping macOS display when a remote pointer enters this desktop.
fn post_key_chord(keycode: u16, flags: u64) -> Result<()> {
    // SAFETY: creating synthetic keydown/keyup CGEvents with explicit modifier flags.
    let down = unsafe { CGEventCreateKeyboardEvent(null_mut(), keycode, true) };
    if !down.is_null() {
        // SAFETY: `down` is non-null and owned by this function until `post_tagged`.
        unsafe { CGEventSetFlags(down, flags) };
    }
    post_tagged(down)?;
    // SAFETY: Creating a standalone synthetic keyup CGEvent with a null source.
    let up = unsafe { CGEventCreateKeyboardEvent(null_mut(), keycode, false) };
    if !up.is_null() {
        // SAFETY: `up` is non-null and owned by this function until `post_tagged`.
        unsafe { CGEventSetFlags(up, flags) };
    }
    post_tagged(up)?;
    Ok(())
}

fn inject_gesture(gesture: i32) -> Result<()> {
    const CMD: u64 = 1 << 20; // kCGEventFlagMaskCommand
    const CTRL: u64 = 1 << 18; // kCGEventFlagMaskControl
    match gesture {
        GESTURE_PINCH_OUT => post_key_chord(0x18, CMD), // Cmd + '='
        GESTURE_PINCH_IN => post_key_chord(0x1B, CMD),  // Cmd + '-'
        GESTURE_SWIPE_LEFT => post_key_chord(0x7C, CTRL), // Ctrl + Right
        GESTURE_SWIPE_RIGHT => post_key_chord(0x7B, CTRL), // Ctrl + Left
        GESTURE_SWIPE_UP => post_key_chord(0x7E, CTRL), // Ctrl + Up (Mission Control)
        GESTURE_SWIPE_DOWN => post_key_chord(0x7D, CTRL), // Ctrl + Down (App Expose)
        GESTURE_SMART_ZOOM => post_key_chord(0x1D, CMD), // Cmd + '0'
        _ => Ok(()),
    }
}

fn wake_display() {
    use core_foundation::string::CFString;
    let reason = CFString::from_static_string("rikka remote pointer entered");
    let mut id: u32 = 0;
    // SAFETY: `reason` is a valid CFStringRef and `id` is a valid out-pointer.
    unsafe {
        let _ = IOPMAssertionDeclareUserActivity(
            reason.as_concrete_TypeRef(),
            K_IOPM_USER_ACTIVE_LOCAL,
            &raw mut id,
        );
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

#[derive(Default)]
struct ClickTracker {
    last_button: Option<usize>,
    last_down_at: Option<Instant>,
    last_down_pos: CGPoint,
    count: i64,
}

impl ClickTracker {
    fn on_down(&mut self, button: usize, pos: CGPoint, now: Instant) -> i64 {
        let same_spot = (pos.x - self.last_down_pos.x).abs() <= DOUBLE_CLICK_RADIUS
            && (pos.y - self.last_down_pos.y).abs() <= DOUBLE_CLICK_RADIUS;
        let within_window = self
            .last_down_at
            .is_some_and(|t| now.saturating_duration_since(t) <= DOUBLE_CLICK_WINDOW);
        if self.last_button == Some(button) && same_spot && within_window {
            self.count = self.count.saturating_add(1);
        } else {
            self.count = 1;
        }
        self.last_button = Some(button);
        self.last_down_at = Some(now);
        self.last_down_pos = pos;
        self.count
    }

    fn on_up(&self, button: usize) -> i64 {
        if self.last_button == Some(button) && self.count > 0 {
            self.count
        } else {
            1
        }
    }

    fn reset(&mut self) {
        self.last_button = None;
        self.last_down_at = None;
        self.count = 0;
    }
}

fn needs_correction(stop: &StopHandle, target: CGPoint, actual: Option<(f64, f64)>) -> bool {
    actual != Some((target.x, target.y))
        && !stop.is_stopped()
        && !stop.block_receive.load(Ordering::Acquire)
        && stop.reclaim.load(Ordering::Acquire) == 0
        && stop.focus.parked_by(stop)
}

// A CoreGraphics snapshot before the warp, not proof of what was scanned out.
pub(super) fn cursor_snapshot() -> Option<(f64, f64)> {
    // SAFETY: a null source requests the current event state. The create rule
    // gives us one reference; read its location before releasing that reference.
    unsafe {
        let event = CGEventCreate(null_mut());
        if event.is_null() {
            return None;
        }
        let pos = CGEventGetLocation(event);
        CFRelease(event.cast());
        Some((pos.x, pos.y))
    }
}

struct MacMouse {
    origin: (i32, i32),
    game: bool,
    held: [bool; 5],
    last: CGPoint,
    last_motion: Option<(u64, Instant)>,
    clicks: ClickTracker,
    stop: StopHandle,
}

impl MacMouse {
    fn new(origin: (i32, i32), stop: StopHandle) -> Self {
        Self {
            origin,
            game: false,
            held: [false; 5],
            last: CGPoint::new(0., 0.),
            last_motion: None,
            clicks: ClickTracker::default(),
            stop,
        }
    }

    // A repeated REST or button at the same sample does not refresh its age.
    fn trace_post(&mut self, seq: u64, enabled: bool) {
        if !enabled || self.game {
            self.last_motion = None;
        } else if self.last_motion.is_none_or(|(previous, _)| previous != seq) {
            self.last_motion = Some((seq, Instant::now()));
        }
    }

    // The sender has already mapped the overshoot to its own desktop.
    // Never infer a seam from the virtual desktop's bounding box.
    fn exit_target(&self, f: Frame) -> Option<CGPoint> {
        if self.game || self.held.iter().any(|v| *v) {
            return None;
        }
        let x = i32::try_from(f.at.motion.x)
            .ok()?
            .checked_add(self.origin.0)?;
        let y = i32::try_from(f.at.motion.y)
            .ok()?
            .checked_add(self.origin.1)?;
        let target = CGPoint::new(x.into(), y.into());

        let routes = self.stop.routes.try_read().ok()?;
        let routes = routes.as_ref()?;
        if routes.origin != self.origin {
            return None;
        }
        routes
            .local
            .iter()
            .any(|r| {
                (r.x..r.right()).contains(&x)
                    && (r.y..r.bottom()).contains(&y)
                    && (x == r.x || x == r.right() - 1 || y == r.y || y == r.bottom() - 1)
            })
            .then_some(target)
    }

    fn button_event(kind: u32, pos: CGPoint, button: u32, click_state: i64) -> Event {
        // SAFETY: creating a standalone CoreGraphics button event.
        let ev = unsafe { CGEventCreateMouseEvent(null_mut(), kind, pos, button) };
        if !ev.is_null() {
            // SAFETY: `ev` is non-null and owned by this function.
            unsafe {
                CGEventSetIntegerValueField(ev, Field::MOUSE_EVENT_CLICK_STATE, click_state);
            }
        }
        ev
    }

    fn move_event_type(&self) -> (u32, u32) {
        if self.held[0] || crate::remote_drag_active() {
            (E::LeftMouseDragged as u32, 0)
        } else if self.held[1] {
            (E::RightMouseDragged as u32, 1)
        } else if let Some(btn) = (2..self.held.len()).find(|&i| self.held[i]) {
            (E::OtherMouseDragged as u32, btn as u32)
        } else {
            (E::MouseMoved as u32, 0)
        }
    }

    fn motion_event(&self, pos: CGPoint, f: Frame) -> Event {
        let (move_type, move_btn) = self.move_event_type();
        // SAFETY: creating a standalone CoreGraphics mouse event.
        let mv = unsafe { CGEventCreateMouseEvent(null_mut(), move_type, pos, move_btn) };
        if f.kind == REL_MOVE && !mv.is_null() {
            // SAFETY: `mv` is non-null and owned by this function; sets delta fields
            // so clients reading CGEvent deltas keep the cursor anchored.
            unsafe {
                CGEventSetIntegerValueField(mv, Field::MOUSE_EVENT_DELTA_X, f.at.motion.x);
                CGEventSetIntegerValueField(mv, Field::MOUSE_EVENT_DELTA_Y, f.at.motion.y);
            }
        }
        mv
    }
}
impl MouseSink for MacMouse {
    fn inject(&mut self, f: Frame) -> Result<()> {
        // Drain CoreGraphics/SkyLight autoreleased objects (such as CGEvent CFData buffers)
        // on tokio worker threads, which do not have a Cocoa run-loop autorelease pool.
        objc2::rc::autoreleasepool(|_| {
            if f.kind == ENTER || f.kind == GAME {
                self.last_motion = None;
            }
            if f.kind == ENTER {
                self.game = false;
                self.clicks.reset();
                wake_display();
                if crate::verbose_diagnostics() {
                    tracing::info!(
                        handoff_epoch = f.at.motion.epoch,
                        x = f.at.motion.x,
                        y = f.at.motion.y,
                        origin_x = self.origin.0,
                        origin_y = self.origin.1,
                        "verbose mac inject ENTER"
                    );
                }
            }
            if f.kind == GAME {
                self.game = f.value == 1;
                if crate::verbose_diagnostics() {
                    tracing::info!(game = self.game, "verbose mac inject GAME");
                }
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
                self.trace_post(f.at.motion.seq, crate::verbose_diagnostics());
                // Allow dragging files to the screen edge even when controlled by a remote mouse.
                if self.held[0] {
                    self.stop
                        .drag_point(Some((pos.x.round() as i32, pos.y.round() as i32)));
                }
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
                    let click_state = if down {
                        self.clicks.on_down(i, pos, Instant::now())
                    } else {
                        self.clicks.on_up(i)
                    };
                    let ev = Self::button_event(kind, pos, i as u32, click_state);
                    post_tagged(ev)?;
                    self.held[i] = down;
                    if i == 0 && !down {
                        // Clear the edge drop target once the OS processes the mouse-up.
                        let stop = self.stop.clone();
                        std::thread::spawn(move || {
                            std::thread::sleep(Duration::from_millis(350));
                            stop.drag_point(None);
                        });
                    }
                }
                WHEEL => {
                    let (unit, delta) = if f.value.abs() >= 120 {
                        (K_CG_SCROLL_UNIT_LINE, f.value / 120)
                    } else {
                        (K_CG_SCROLL_UNIT_PIXEL, f.value / 4)
                    };
                    if delta != 0 {
                        // SAFETY: creating a single-axis vertical scroll wheel event.
                        let ev =
                            unsafe { CGEventCreateScrollWheelEvent(null_mut(), unit, 1, delta) };
                        post_tagged(ev)?;
                    }
                }
                HWHEEL => {
                    let (unit, delta) = if f.value.abs() >= 120 {
                        (K_CG_SCROLL_UNIT_LINE, f.value / 120)
                    } else {
                        (K_CG_SCROLL_UNIT_PIXEL, f.value / 4)
                    };
                    if delta != 0 {
                        // Wire convention is positive = right; macOS axis 2 expects positive = left.
                        // SAFETY: creating a two-axis scroll wheel event with horizontal delta.
                        let ev = unsafe {
                            CGEventCreateScrollWheelEvent(null_mut(), unit, 2, 0, -delta)
                        };
                        post_tagged(ev)?;
                    }
                }
                GESTURE => inject_gesture(f.value)?,
                _ => {}
            }
            Ok(())
        })
    }
    fn dragging(&self) -> bool {
        self.held.iter().any(|v| *v)
    }

    fn finish_exit(&mut self, f: Frame, received: Option<Instant>) {
        let target = self.exit_target(f);
        let start = received.map(|_| Instant::now());
        // A posted MOVE may still be waiting in WindowServer. Sample only
        // on EXIT, never on the motion path, and reuse the probe for tracing.
        let actual = (target.is_some() || received.is_some())
            .then(cursor_snapshot)
            .flatten();
        let mut sample = received
            .zip(start)
            .map(|(received, start)| crate::handoff::EdgeSample {
                epoch: f.at.motion.epoch,
                exit_seq: f.at.motion.seq,
                last: self.last_motion,
                received,
                injected: (self.last.x, self.last.y),
                actual,
                target: (
                    f.at.motion.x as f64 + self.origin.0 as f64,
                    f.at.motion.y as f64 + self.origin.1 as f64,
                ),
                probe_us: start.elapsed().as_micros() as u64,
                warp: None,
                game: self.game,
                dragging: self.held.iter().any(|v| *v),
            });
        if let Some(target) = target {
            if let Ok(mut slot) = self.stop.exit_target.try_lock() {
                *slot = Some((target.x, target.y));
            }
            if needs_correction(&self.stop, target, actual) {
                // Never wait for presentation or retry a failed correction.
                let start = sample.as_ref().map(|_| Instant::now());
                let success = CGDisplay::warp_mouse_cursor_position(target).is_ok();
                if let (Some(trace), Some(start)) = (&mut sample, start) {
                    trace.warp = Some((success, start.elapsed().as_micros() as u64));
                }
            }
        }
        if let Some(sample) = sample {
            crate::handoff::record(crate::handoff::Event::Edge(sample));
        }
    }
    fn release_buttons(&mut self) {
        objc2::rc::autoreleasepool(|_| {
            for (i, held) in self.held.iter().enumerate() {
                if *held {
                    let kind = match i {
                        0 => E::LeftMouseUp as u32,
                        1 => E::RightMouseUp as u32,
                        _ => E::OtherMouseUp as u32,
                    };
                    // SAFETY: releasing a held mouse button during cleanup.
                    let ev =
                        unsafe { CGEventCreateMouseEvent(null_mut(), kind, self.last, i as u32) };
                    let _ = post_tagged(ev);
                }
            }
        });
        self.held = [false; 5];
        self.clicks.reset();
        crate::set_remote_drag_active(false);
    }
}
impl Drop for MacMouse {
    fn drop(&mut self) {
        self.release_buttons();
    }
}

pub async fn run_inject(
    conn: &quinn::Connection,
    rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    let bounds = desktop_bounds()?;
    let mouse = MacMouse::new((bounds.x, bounds.y), stop.clone());
    crate::inject::run(
        conn,
        rx,
        screen,
        receiving,
        stop,
        mouse,
        Keyboard::default(),
    )
    .await
}

#[derive(Default)]
struct Keyboard {
    held: crate::keys::Held,
    flags: u64,
}
const CAPS_LOCK_FLAG: u64 = 1 << 16;

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceFlagsState(state_id: i32) -> u64;
}

impl Keyboard {
    fn sync_caps(flags: u64, system_flags: u64) -> u64 {
        (flags & !CAPS_LOCK_FLAG) | (system_flags & CAPS_LOCK_FLAG)
    }

    fn next_flags(mut next: u64, key: u16, down: bool, repeat: bool) -> Option<u64> {
        if key == 57 {
            if !down || repeat {
                return None;
            }
            next ^= CAPS_LOCK_FLAG;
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
        // Keep the CapsLock bit aligned with macOS's live HID state so locally
        // toggled CapsLock is never clobbered by a stale tracked flag.
        // SAFETY: `CGEventSourceFlagsState(kCGEventSourceStateHIDSystemState=1)`
        // is a stateless CoreGraphics query.
        let live_caps = unsafe { CGEventSourceFlagsState(1) };
        let synced = Self::sync_caps(*flags, live_caps);
        let Some(next) = Self::next_flags(synced, key, down, repeat) else {
            return Ok(());
        };
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: own the created event until post_tagged consumes it.
            unsafe {
                let e = CGEventCreateKeyboardEvent(null_mut(), key, down);
                if !e.is_null() {
                    if matches!(scan, crate::keys::CAPS | crate::keys::FN) {
                        CGEventSetType(e, 12);
                    }
                    CGEventSetFlags(e, next);
                }
                post_tagged(e)
            }
        })?;
        *flags = next;
        Ok(())
    }
}
impl KeySink for Keyboard {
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
    assert_eq!(
        Keyboard::sync_caps(1 << 23, CAPS_LOCK_FLAG),
        (1 << 23) | CAPS_LOCK_FLAG
    );
    assert_eq!(Keyboard::sync_caps(CAPS_LOCK_FLAG | (1 << 23), 0), 1 << 23);
    assert_eq!(Keyboard::next_flags(both, 63, false, false), Some(caps));
    assert_eq!(Keyboard::next_flags(caps, 57, true, false), Some(0));
}

#[test]
fn relative_event_exposes_signed_deltas_without_moving_the_anchor() {
    let mouse = MacMouse::new((0, 0), StopHandle::new());
    let mut f = Frame::reclaim(1);
    f.kind = REL_MOVE;
    f.at.motion.x = -251;
    f.at.motion.y = 379;
    let anchor = CGPoint::new(100., 150.);
    let event = mouse.motion_event(anchor, f);
    assert!(!event.is_null());
    // SAFETY: `event` was asserted non-null above and is released at the end of
    // this block without being posted to the user's session.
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

#[test]
fn click_tracker_increments_and_sets_click_state_on_cgevent() {
    let mut tracker = ClickTracker::default();
    let t0 = Instant::now();
    let p = CGPoint::new(200., 300.);

    assert_eq!(tracker.on_down(0, p, t0), 1);
    assert_eq!(tracker.on_up(0), 1);

    let t1 = t0 + Duration::from_millis(180);
    assert_eq!(tracker.on_down(0, CGPoint::new(202., 298.), t1), 2);
    assert_eq!(tracker.on_up(0), 2);

    let t2 = t1 + Duration::from_millis(150);
    assert_eq!(tracker.on_down(0, p, t2), 3);
    assert_eq!(tracker.on_up(0), 3);

    // Moving outside tolerance resets to single click.
    let t3 = t2 + Duration::from_millis(100);
    assert_eq!(tracker.on_down(0, CGPoint::new(220., 300.), t3), 1);

    // Waiting past the double-click window resets to single click.
    let t4 = t3 + Duration::from_millis(600);
    assert_eq!(tracker.on_down(0, CGPoint::new(220., 300.), t4), 1);

    // Switching buttons resets to single click.
    let t5 = t4 + Duration::from_millis(100);
    assert_eq!(tracker.on_down(1, CGPoint::new(220., 300.), t5), 1);

    // Verify CGEvent carries MOUSE_EVENT_CLICK_STATE = 2.
    let ev = MacMouse::button_event(E::LeftMouseDown as u32, p, 0, 2);
    assert!(!ev.is_null());
    // SAFETY: `ev` was asserted non-null above and is released once below.
    unsafe {
        assert_eq!(
            CGEventGetIntegerValueField(ev, Field::MOUSE_EVENT_CLICK_STATE),
            2
        );
        CFRelease(ev.cast());
    }
}

#[test]
fn exit_target_uses_actual_display_edges_and_skips_drag_or_game() {
    use rikka_core::{pointer::Source, topology::Rect};
    let stop = StopHandle::new();
    *stop.routes.write().unwrap() = Some(Routes {
        origin: (-1920, 0),
        local: vec![Rect::new(0, 0, 1080, 1920)],
        ..Default::default()
    });
    let mut mouse = MacMouse::new((-1920, 0), stop);
    mouse.last = CGPoint::new(1052., 600.);
    let exit = |x, y| Frame {
        kind: EXIT,
        at: Source::new(1).sample(x, y).unwrap(),
        value: 0,
    };
    let edge = exit(2999, 600);
    assert_eq!(
        mouse.exit_target(edge).map(|p| (p.x, p.y)),
        Some((1079., 600.))
    );
    assert!(mouse.exit_target(exit(1919, 600)).is_none());
    assert!(mouse.exit_target(exit(2990, 600)).is_none());
    {
        let mut routes = mouse.stop.routes.write().unwrap();
        assert!(mouse.exit_target(edge).is_none());
        routes.as_mut().unwrap().origin = (0, 0);
    }
    assert!(mouse.exit_target(edge).is_none());
    mouse.stop.routes.write().unwrap().as_mut().unwrap().origin = mouse.origin;
    mouse.game = true;
    assert!(mouse.exit_target(edge).is_none());
    mouse.game = false;
    mouse.held[0] = true;
    let while_held = mouse.exit_target(edge);
    mouse.held[0] = false;
    assert!(while_held.is_none());
    mouse.last = CGPoint::new(1079., 600.);
    let target = mouse.exit_target(edge).unwrap();
    let stop = &mouse.stop;
    stop.focus.park(stop);
    assert!(needs_correction(stop, target, Some((1038., 598.))));
    assert!(!needs_correction(stop, target, Some((1079., 600.))));
    assert!(needs_correction(stop, target, None));
    stop.block_receive.store(true, Ordering::Release);
    assert!(!needs_correction(stop, target, None));
    stop.block_receive.store(false, Ordering::Release);
    stop.focus.unpark();
    assert!(!needs_correction(stop, target, None));
}

#[test]
fn repeated_positions_preserve_the_move_time_and_disabled_tracing_forgets_it() {
    let mut mouse = MacMouse::new((0, 0), StopHandle::new());
    let old = Instant::now() - Duration::from_millis(50);
    mouse.last_motion = Some((9, old));
    mouse.trace_post(9, true);
    assert_eq!(mouse.last_motion, Some((9, old)));
    mouse.trace_post(10, true);
    assert!(matches!(mouse.last_motion, Some((10, t)) if t > old));
    mouse.trace_post(11, false);
    assert!(mouse.last_motion.is_none());
    mouse.game = true;
    mouse.trace_post(12, true);
    assert!(mouse.last_motion.is_none());
}
