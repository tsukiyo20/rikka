//! Tagged CoreGraphics mouse and keyboard events.
use super::*;

use crate::inject::{KeySink, MouseSink};
const K_CG_SCROLL_UNIT_PIXEL: u32 = 0;
const K_CG_SCROLL_UNIT_LINE: u32 = 1;
const K_IOPM_USER_ACTIVE_LOCAL: u32 = 0;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOPMAssertionDeclareUserActivity(
        assertion_name: core_foundation::string::CFStringRef,
        user_type: u32,
        assertion_id: *mut u32,
    ) -> i32;
}

/// Wake a sleeping macOS display when a remote pointer enters this desktop.
fn wake_display() {
    use core_foundation::string::CFString;
    let reason = CFString::from_static_string("Rikka remote pointer entered");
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

struct MacMouse {
    origin: (i32, i32),
    game: bool,
    held: [bool; 5],
    last: CGPoint,
}

impl MacMouse {
    fn new(origin: (i32, i32)) -> Self {
        Self {
            origin,
            game: false,
            held: [false; 5],
            last: CGPoint::new(0., 0.),
        }
    }

    fn move_event_type(&self) -> (u32, u32) {
        if self.held[0] {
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
            // Keep the cursor anchored for clients reading CGEvent deltas.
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
            if f.kind == ENTER {
                self.game = false;
                wake_display();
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
                _ => {}
            }
            Ok(())
        })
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
    let mouse = MacMouse::new((bounds.x, bounds.y));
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
