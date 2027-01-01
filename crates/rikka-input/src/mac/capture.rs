//! CoreGraphics event tap and cursor ownership.
use super::*;

// Choose a parking point where the macOS arrow cursor body falls off-screen
// (rightmost pixel of the rightmost visible display, centered vertically away from hot corners).
fn park_point(routes: &Routes) -> Option<(i32, i32)> {
    if let Some(tile) = routes.excluded.first() {
        let point = (tile.x + tile.width / 2, tile.y + tile.height / 2);
        if routes.blocked(point) {
            return Some(point);
        }
    }
    routes
        .local
        .iter()
        .max_by_key(|r| r.right())
        .map(|r| (r.right().saturating_sub(1), r.y + r.height / 2))
}

/// Only real hardware HID events (`EVENT_SOURCE_UNIX_PROCESS_ID == 0`) with
/// actual activity should reclaim incoming focus or unpark the cursor. Software-
/// synthesized events from other accessibility/computer-use apps (PID != 0) are
/// ignored, matching Windows's `LLMHF_INJECTED` guard.
fn is_physical_reclaim_event(event_type: u32, dx: i32, dy: i32, source_pid: i32) -> bool {
    source_pid == 0 && (event_type != 5 || dx != 0 || dy != 0)
}

fn edge_modifier_held_mac(modifier: crate::EdgeModifier, flags: u64) -> bool {
    match modifier {
        crate::EdgeModifier::None => true,
        crate::EdgeModifier::Shift => flags & (1 << 17) != 0,
        crate::EdgeModifier::Ctrl => flags & (1 << 18) != 0,
        crate::EdgeModifier::Alt => flags & (1 << 19) != 0,
        crate::EdgeModifier::Meta => flags & (1 << 20) != 0,
    }
}

impl Capture {
    pub(crate) fn idle_cursor(&mut self, parked: bool) {
        self.cursor
            .update(parked, self.remote, Instant::now(), &self.control);
    }
    fn enter(&mut self, p: (i32, i32), delta: (i32, i32), flags: u64) -> Result<bool> {
        if !self.control.can_send() {
            self.edge_gate.reset();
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
        let clamp_hidden = || {
            if routes.guard
                && routes.blocked(p)
                && !self.control.focus.any_peer_enters(&self.control, p, delta)
            {
                let (x, y) = routes.visible_point(p);
                let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x.into(), y.into()));
                return true;
            }
            false
        };
        let Some(((x, y), back)) = routes.enter(p, delta).filter(|_| !locked) else {
            self.edge_gate.leave(p, locked || self.dragging);
            return Ok(clamp_hidden());
        };
        if self.dragging {
            self.edge_gate.reset();
        } else if !self
            .edge_gate
            .allows(&self.control, routes, back, (x, y), |m| {
                edge_modifier_held_mac(m, flags)
            })
        {
            return Ok(clamp_hidden());
        }
        let Some(lease) = self.control.focus.acquire_for(&self.control) else {
            return Ok(false);
        };
        self.motion = crate::routing::Motion::start(routes, back);
        self.routes = routes.clone();
        drop(current);
        self.lease = Some(lease);
        self.back = back;
        if !self.begin((x, y))? {
            return Ok(false);
        }
        self.native = true;
        // Detach and park off the visible area first, then hide across all displays so
        // WindowServer does not re-show the cursor during association/warp changes.
        self.detached = CGDisplay::associate_mouse_and_mouse_cursor_position(false).is_ok();
        if !self.dragging
            && let Some(point) = park_point(&self.routes)
        {
            let _ =
                CGDisplay::warp_mouse_cursor_position(CGPoint::new(point.0.into(), point.1.into()));
        }
        self.idle_cursor(true);
        Ok(true)
    }
    pub(crate) fn enter_forced(&mut self) -> Result<bool> {
        if self.remote || !self.control.can_send() {
            return Ok(false);
        }
        let current = self
            .control
            .routes
            .read()
            .map_err(|_| "routing unavailable")?;
        let routes = current.as_ref().unwrap_or(&self.routes);
        let Some(r) = routes.remote.first().copied() else {
            return Ok(false);
        };
        let entry = (r.x + r.width / 2, r.y + r.height / 2);
        let back = routes
            .local
            .first()
            .map(|l| (l.x + l.width / 2, l.y + l.height / 2))
            .unwrap_or((0, 0));
        let Some(lease) = self.control.focus.acquire_for(&self.control) else {
            return Ok(false);
        };
        self.motion = crate::routing::Motion::start(routes, back);
        self.routes = routes.clone();
        drop(current);
        self.lease = Some(lease);
        self.back = back;
        self.edge_gate.reset();
        if !self.begin(entry)? {
            return Ok(false);
        }
        self.native = true;
        self.detached = CGDisplay::associate_mouse_and_mouse_cursor_position(false).is_ok();
        if !self.dragging
            && let Some(point) = park_point(&self.routes)
        {
            let _ =
                CGDisplay::warp_mouse_cursor_position(CGPoint::new(point.0.into(), point.1.into()));
        }
        self.idle_cursor(true);
        Ok(true)
    }
    pub(crate) fn resume_anchor(&mut self) {
        if let Some(point) = park_point(&self.routes) {
            let _ =
                CGDisplay::warp_mouse_cursor_position(CGPoint::new(point.0.into(), point.1.into()));
        }
        self.idle_cursor(true);
    }
    pub(crate) fn restore(&mut self) {
        self.restore_target();
        // Recheck parking against the home session after a multi-device hop.
        self.idle_cursor(false);
    }

    pub(crate) fn restore_on_shutdown(&mut self) {
        self.restore_target();
        // Never re-hide on behalf of a retiring session.
        self.cursor.release(Instant::now(), &self.control);
    }

    fn restore_target(&mut self) {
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
            if std::mem::take(&mut self.native) {
                let (x, y) = self.back;
                let _ = CGDisplay::warp_mouse_cursor_position(CGPoint::new(x.into(), y.into()));
            }
            if crate::verbose_diagnostics() {
                tracing::info!(
                    back_x = self.back.0,
                    back_y = self.back.1,
                    "verbose mac capture restore"
                );
            }
        }

        self.reset_target();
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
        // SAFETY: `e` is a valid non-null CGEventRef borrowed for this callback.
        let field = |id| unsafe { CGEventGetIntegerValueField(e, id) } as i32;
        let source_pid = field(Field::EVENT_SOURCE_UNIX_PROCESS_ID);
        if source_pid == 0 {
            if t == 1 {
                crate::set_physical_left_button(true);
            } else if t == 2 {
                crate::set_physical_left_button(false);
            }
        }
        if !self.remote
            && self.control.focus.parked_by(&self.control)
            && is_physical_reclaim_event(
                t,
                field(Field::MOUSE_EVENT_DELTA_X),
                field(Field::MOUSE_EVENT_DELTA_Y),
                source_pid,
            )
        {
            self.control.focus.unpark();
            self.idle_cursor(false);
        }
        if self.receiving.load(Ordering::Acquire) {
            if is_physical_reclaim_event(
                t,
                field(Field::MOUSE_EVENT_DELTA_X),
                field(Field::MOUSE_EVENT_DELTA_Y),
                source_pid,
            ) {
                if crate::verbose_diagnostics() {
                    tracing::info!(
                        event_type = t,
                        source_pid,
                        "verbose mac physical input take_back"
                    );
                }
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
                let remapped = self
                    .control
                    .key_remaps
                    .read()
                    .ok()
                    .map_or(scan, |r| crate::keys::apply_remaps(scan, &r));
                self.ordered(KEY_DOWN, remapped)?;
                self.ordered(KEY_UP, remapped)?;
                return Ok(true);
            }
            if scan == crate::keys::FN && !self.control.peer_mac {
                // Arrows also carry the secondary Fn flag. Only key 63 tracks physical Fn.
                self.captured.function_down = if t == 12 {
                    // SAFETY: `e` is a valid non-null CGEventRef borrowed for this callback.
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
                // SAFETY: `e` is a valid non-null CGEventRef borrowed for this callback.
                unsafe { CGEventGetFlags(e) & bit != 0 }
            } else {
                t == 10
            };
            if down
                && self
                    .control
                    .kvm_chord
                    .read()
                    .ok()
                    .and_then(|g| *g)
                    .is_some_and(|c| self.captured.matches_switch(scan, true, c))
            {
                for held in self.captured.drain_pressed() {
                    let _ = self.ordered(KEY_UP, held);
                }
                self.control.trigger_kvm();
                return Ok(true);
            }
            if down
                && self
                    .control
                    .switch_chord
                    .read()
                    .ok()
                    .and_then(|g| *g)
                    .is_some_and(|c| self.captured.matches_switch(scan, true, c))
            {
                for held in self.captured.drain_pressed() {
                    let _ = self.ordered(KEY_UP, held);
                }
                let _ = self.ordered(EXIT, 0);
                self.restore();
                return Ok(true);
            }
            if down
                && let Some(target) = self.control.peer_chords.read().ok().and_then(|g| {
                    g.iter()
                        .find(|(_, c)| self.captured.matches_switch(scan, true, *c))
                        .map(|(target, _)| target.clone())
                })
            {
                for held in self.captured.drain_pressed() {
                    let _ = self.ordered(KEY_UP, held);
                }
                let _ = self.ordered(EXIT, 0);
                self.restore();
                if let Some(peer_id) = target {
                    self.control.trigger_peer_switch(peer_id);
                }
                return Ok(true);
            }
            let remap =
                !self.control.peer_mac && self.control.mac_shortcuts.load(Ordering::Acquire);
            let Some(scan) = self.captured.mac_key(
                scan,
                down,
                t == 10 && field(Field::KEYBOARD_EVENT_AUTOREPEAT) != 0,
                remap,
            ) else {
                return Ok(false);
            };
            let scan = self
                .captured
                .navigation(scan, down, self.captured.function_down);
            let scan = self
                .control
                .key_remaps
                .read()
                .ok()
                .map_or(scan, |r| self.captured.apply_custom_remap(scan, down, &r));
            self.ordered(if down { KEY_DOWN } else { KEY_UP }, scan)?;
            return Ok(true);
        }
        let dx = field(Field::MOUSE_EVENT_DELTA_X);
        let dy = field(Field::MOUSE_EVENT_DELTA_Y);
        if matches!(t, 29..=32) {
            if !self.remote
                || !self.control.extended_gestures
                || !self.control.forward_gestures.load(Ordering::Acquire)
            {
                return Ok(false);
            }
            return self.handle_gesture(t, e);
        }
        if t == 2 && self.release_drag() {
            return Ok(false);
        }
        if !self.remote {
            if matches!(t, 6 | 7 | 27) {
                // SAFETY: `e` is a valid non-null CGEventRef borrowed for this callback.
                let (p, flags) = unsafe { (CGEventGetLocation(e), CGEventGetFlags(e)) };
                let at = (p.x.round() as i32, p.y.round() as i32);
                if t == 6 && self.drag_at(at) {
                    self.dragging = true;
                    let captured = self.enter(at, (dx, dy), flags)?;
                    self.dragging = self.remote;
                    return Ok(captured);
                }
                return self.enter(at, (0, 0), flags);
            }
            if t == E::MouseMoved as u32 {
                // SAFETY: `e` is a valid non-null CGEventRef borrowed for this callback.
                let (p, flags) = unsafe { (CGEventGetLocation(e), CGEventGetFlags(e)) };
                return self.enter((p.x.round() as i32, p.y.round() as i32), (dx, dy), flags);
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
                self.absolute(dx, dy)?;
            }
            1..=4 | 25 | 26 => {
                let i = field(Field::MOUSE_EVENT_BUTTON_NUMBER);
                let max_btn = if self.control.extended_mouse { 4 } else { 2 };
                if (0..=max_btn).contains(&i) {
                    let down = matches!(t, 1 | 3 | 25);
                    if down != (self.held & (1 << i) != 0) {
                        self.held ^= 1 << i;
                        self.ordered(if down { DOWN } else { UP }, i)?;
                    } else if t == 2 {
                        // Never swallow an unmatched local LeftMouseUp (e.g. an active
                        // Finder drag that started locally on macOS).
                        return Ok(false);
                    }
                }
            }
            22 => {
                let lines = field(Field::SCROLL_WHEEL_EVENT_DELTA_AXIS_1);
                let mut amount = if lines != 0 {
                    lines.saturating_mul(120)
                } else {
                    field(Field::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_1).saturating_mul(4)
                };
                if amount != 0 {
                    if self.control.invert_scroll.load(Ordering::Acquire) {
                        amount = amount.saturating_neg();
                    }
                    self.ordered(WHEEL, amount.clamp(-12000, 12000))?;
                }
                if self.control.extended_mouse {
                    let hlines = field(Field::SCROLL_WHEEL_EVENT_DELTA_AXIS_2);
                    let hamount = if hlines != 0 {
                        hlines.saturating_mul(120)
                    } else {
                        field(Field::SCROLL_WHEEL_EVENT_POINT_DELTA_AXIS_2).saturating_mul(4)
                    };
                    // macOS axis 2 uses positive = left; normalize to positive = right on the wire.
                    if hamount != 0 {
                        self.ordered(HWHEEL, hamount.saturating_neg().clamp(-12000, 12000))?;
                    }
                }
            }
            _ => {}
        }
        Ok(true)
    }

    fn handle_gesture(&mut self, t: u32, e: Event) -> Result<bool> {
        objc2::rc::autoreleasepool(|_| {
            // SAFETY: `e` is a valid non-null `CGEventRef` delivered to our tap callback.
            let ns = unsafe { objc2_app_kit::NSEvent::eventWithCGEvent(&*e.cast()) };
            match t {
                30 => {
                    // NSEventTypeMagnify: accumulate pinch deltas into discrete steps.
                    if let Some(ev) = ns {
                        self.pinch_accum += ev.magnification();
                        const STEP: f64 = 0.08;
                        while self.pinch_accum >= STEP {
                            self.pinch_accum -= STEP;
                            self.ordered(GESTURE, GESTURE_PINCH_OUT)?;
                        }
                        while self.pinch_accum <= -STEP {
                            self.pinch_accum += STEP;
                            self.ordered(GESTURE, GESTURE_PINCH_IN)?;
                        }
                    }
                    Ok(true)
                }
                31 => {
                    // NSEventTypeSwipe: discrete 3/4-finger swipe with debounce.
                    if let Some(ev) = ns {
                        let now = Instant::now();
                        let ready = self.last_swipe.is_none_or(|prev| {
                            now.duration_since(prev) >= Duration::from_millis(250)
                        });
                        if ready {
                            let dx = ev.deltaX();
                            let dy = ev.deltaY();
                            let code = if dx.abs() >= dy.abs() {
                                if dx < -0.1 {
                                    Some(GESTURE_SWIPE_LEFT)
                                } else if dx > 0.1 {
                                    Some(GESTURE_SWIPE_RIGHT)
                                } else {
                                    None
                                }
                            } else if dy > 0.1 {
                                Some(GESTURE_SWIPE_UP)
                            } else if dy < -0.1 {
                                Some(GESTURE_SWIPE_DOWN)
                            } else {
                                None
                            };
                            if let Some(g) = code {
                                self.last_swipe = Some(now);
                                self.ordered(GESTURE, g)?;
                            }
                        }
                    }
                    Ok(true)
                }
                32 => {
                    // NSEventTypeSmartMagnify: two-finger double tap.
                    self.ordered(GESTURE, GESTURE_SMART_ZOOM)?;
                    Ok(true)
                }
                _ => {
                    // NSEventTypeGesture (29): suppress local fluid gesture while on remote screen
                    // and reset pinch accumulator cleanly between gestures.
                    self.pinch_accum = 0.0;
                    Ok(true)
                }
            }
        })
    }
}

const TAP_DISABLED_BY_TIMEOUT: u32 = 0xffff_fffe;
#[cfg(test)]
const TAP_DISABLED_BY_USER_INPUT: u32 = 0xffff_ffff;

#[link(name = "Carbon", kind = "framework")]
unsafe extern "C" {
    fn IsSecureEventInputEnabled() -> bool;
}

struct TapCtx {
    state: *mut Capture,
    port: CFMachPortRef,
}

fn should_reenable_tap(event_type: u32) -> bool {
    event_type == TAP_DISABLED_BY_TIMEOUT
}

unsafe extern "C" fn callback(_proxy: *mut c_void, t: u32, e: Event, info: *mut c_void) -> Event {
    // SAFETY: run_capture owns both `Capture` and `TapCtx` until the tap is invalidated.
    // Callbacks execute synchronously on this thread inside CFRunLoopRunInMode.
    let ctx = unsafe { &*info.cast::<TapCtx>() };
    // SAFETY: `ctx.state` points to `state` in `run_capture`, exclusively accessed
    // on this run-loop thread for the lifetime of the tap.
    let state = unsafe { &mut *ctx.state };
    if should_reenable_tap(t) && !ctx.port.is_null() {
        // macOS disables a CGEventTap transiently on wake or brief UI stalls;
        // re-enable it immediately instead of tearing down input.
        // SAFETY: `ctx.port` was checked non-null and is kept alive by `run_capture`.
        unsafe { CGEventTapEnable(ctx.port, true) };
        // SAFETY: `ctx.port` is a valid live CFMachPortRef.
        if unsafe { CGEventTapIsEnabled(ctx.port) } {
            tracing::info!("macOS CGEventTap timed out; re-enabled automatically");
            return e;
        }
        tracing::warn!("macOS CGEventTap timed out and could not be re-enabled");
        state.failed = true;
        return e;
    }
    if t >= TAP_DISABLED_BY_TIMEOUT || e.is_null() || state.failed {
        if !state.failed {
            tracing::warn!(
                event_type = t,
                null_event = e.is_null(),
                "macOS CGEventTap disabled or received invalid event"
            );
        }
        state.failed = true;
        return e;
    }
    match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| state.event(t, e))) {
        Ok(Ok(true)) => null_mut(),
        Ok(Ok(false)) => e,
        Ok(Err(err)) => {
            tracing::warn!(event_type = t, error = %err, "macOS CGEventTap handler failed");
            state.failed = true;
            null_mut()
        }
        Err(_) => {
            tracing::error!(event_type = t, "macOS CGEventTap handler panicked");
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
    let mut state = Capture::new(
        conn,
        out,
        stop.clone(),
        receiving,
        Routes::single(self::screen()?, screen, config.edge),
        config.hz,
    );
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
    .fold(0u64, |m, e| m | (1 << (*e as u32)))
        | (1u64 << 29)
        | (1u64 << 30)
        | (1u64 << 31)
        | (1u64 << 32);
    let mut mouse_ctx = Box::new(TapCtx {
        state: &raw mut state,
        port: null_mut(),
    });
    // SAFETY: session tap, head insert, active filtering. No keyboard events.
    let raw = unsafe { CGEventTapCreate(1, 0, 0, mask, callback, (&raw mut *mouse_ctx).cast()) };
    if raw.is_null() {
        tracing::warn!("macOS CGEventTapCreate returned null (Accessibility permission missing?)");
        return Err("无法创建鼠标事件拦截器，请检查系统设置中的辅助功能权限后重试。".into());
    }
    mouse_ctx.port = raw;
    // SAFETY: `raw` is a non-null newly created CFMachPortRef from `CGEventTapCreate`.
    let port = unsafe { CFMachPort::wrap_under_create_rule(raw) };
    let source = port
        .create_runloop_source(0)
        .map_err(|_| "run loop unavailable")?;
    let current = CFRunLoop::get_current();
    // SAFETY: `kCFRunLoopDefaultMode` is an immutable CoreFoundation constant.
    let mode = unsafe { kCFRunLoopDefaultMode };
    current.add_source(&source, mode);
    let wake = crate::wake::mac::Source::new(&current)
        .map(|source| stop.wake.register(move || source.signal()));
    // SAFETY: `raw` is owned by `port` for the duration of `run_capture`.
    unsafe { CGEventTapEnable(raw, true) };
    // SAFETY: `raw` is a valid live CFMachPortRef owned by `port`.
    state.failed = !unsafe { CGEventTapIsEnabled(raw) };
    if !state.failed {
        stop.mark_ready();
    }
    // Keep keyboard interception scoped to a negotiated remote focus.
    let mut keyboard: Option<(CFMachPort, _, Box<TapCtx>)> = None;
    let mut secure_input_active = false;
    let mut check = Instant::now();
    let result = loop {
        let now = Instant::now();
        if state.failed {
            break Err("mouse tap or transport stopped".into());
        }
        if stop.is_stopped() {
            break Ok(());
        }
        // Service an EXIT wake before tap health checks or keyboard reconfiguration.
        // Re-read ownership on every retry, including physical take-back and shutdown.
        if !state.remote || state.cursor.deadline().is_some() {
            let hide = state.remote || state.control.focus.parked_by(&state.control);
            state.cursor.update(hide, state.remote, now, &state.control);
        }
        // CFRunLoop also wakes immediately on local input.
        let poll = Duration::from_millis(state.poll_ms(wake.is_some()).into());
        check = check.min(now + poll);
        if now >= check {
            if state
                .home
                .as_ref()
                .map_or(&state.conn, |h| &h.0)
                .close_reason()
                .is_some()
            {
                break Ok(());
            }
            // If a 3rd-device hop destination closed while focused, restore focus
            // cleanly instead of letting writes fail and tear down the home session.
            if state.remote && state.home.is_some() && state.conn.close_reason().is_some() {
                state.held = 0;
                state.restore();
            }
            // SAFETY: `raw` is owned by `port` for the duration of `run_capture`.
            if !unsafe { CGEventTapIsEnabled(raw) } {
                // SAFETY: Re-enabling our live mouse tap port.
                unsafe { CGEventTapEnable(raw, true) };
                // SAFETY: Re-checking our live mouse tap port.
                if !unsafe { CGEventTapIsEnabled(raw) } {
                    tracing::warn!("macOS mouse CGEventTap became disabled");
                    break Err("mouse tap disabled".into());
                }
            }
            if let Some((port, _, _)) = &keyboard
                // SAFETY: `port` is a valid owned `CFMachPort`.
                && !unsafe { CGEventTapIsEnabled(port.as_concrete_TypeRef()) }
            {
                // SAFETY: Re-enabling our live keyboard tap port.
                unsafe { CGEventTapEnable(port.as_concrete_TypeRef(), true) };
                // SAFETY: Re-checking our live keyboard tap port.
                if !unsafe { CGEventTapIsEnabled(port.as_concrete_TypeRef()) } {
                    tracing::warn!("macOS keyboard CGEventTap became disabled");
                    break Err("keyboard tap disabled".into());
                }
            }
            // SAFETY: `IsSecureEventInputEnabled` is a stateless Carbon query.
            let secure = unsafe { IsSecureEventInputEnabled() };
            if secure && !secure_input_active && state.remote {
                // Release any held remote keys when macOS Secure Input (e.g. password field)
                // blocks further keyboard tap events so modifiers never stick on the peer.
                for scan in state.captured.drain_pressed() {
                    let _ = state.ordered(KEY_UP, scan);
                }
            }
            secure_input_active = secure;
            check = now + poll;
        }
        if let Err(err) = state.flush(now) {
            break Err(err);
        }
        if !state.remote
            && state.control.force_enter.swap(false, Ordering::AcqRel)
            && let Err(err) = state.enter_forced()
        {
            break Err(err);
        }
        if state.key_monitor() && keyboard.is_none() {
            let mut key_ctx = Box::new(TapCtx {
                state: &raw mut state,
                port: null_mut(),
            });
            // SAFETY: Session-level keyboard tap; `key_ctx` stays boxed and
            // pinned in `keyboard` until the port is invalidated below.
            let tap = unsafe {
                CGEventTapCreate(
                    1,
                    0,
                    0,
                    (1 << 10) | (1 << 11) | (1 << 12) | (1 << 14),
                    callback,
                    (&raw mut *key_ctx).cast(),
                )
            };
            if tap.is_null() {
                break Err("keyboard tap unavailable".into());
            }
            key_ctx.port = tap;
            // SAFETY: `tap` is a non-null newly created CFMachPortRef.
            let port = unsafe { CFMachPort::wrap_under_create_rule(tap) };
            let Ok(src) = port.create_runloop_source(0) else {
                break Err("keyboard run loop unavailable".into());
            };
            current.add_source(&src, mode);
            state.captured = Default::default();
            keyboard = Some((port, src, key_ctx));
        } else if !state.key_monitor()
            && let Some((port, src, _ctx)) = keyboard.take()
        {
            // SAFETY: Invalidating the keyboard tap port before dropping `_ctx`.
            unsafe { CFMachPortInvalidate(port.as_concrete_TypeRef()) };
            current.remove_source(&src, mode);
        }
        let deadline = if state.dirty {
            state.next.min(check)
        } else {
            check
        };
        // Only a pending transition needs another clock read; leave the active
        // motion loop's sampling cost unchanged.
        let wait = match state.cursor.deadline() {
            Some(cursor) => deadline
                .min(cursor)
                .saturating_duration_since(Instant::now()),
            None => deadline.saturating_duration_since(now),
        };
        // Drain CoreFoundation/ObjC autoreleased objects created during CGEventTap dispatch
        // on this dedicated Rust thread so CFData buffers do not accumulate unboundedly.
        objc2::rc::autoreleasepool(|_| {
            CFRunLoop::run_in_mode(mode, wait, true);
        });
    };
    // SAFETY: Invalidate both event tap ports before removing sources and
    // dropping `mouse_ctx` / `state`.
    unsafe {
        if let Some((port, src, _ctx)) = keyboard.take() {
            CFMachPortInvalidate(port.as_concrete_TypeRef());
            current.remove_source(&src, mode);
        }
        CGEventTapEnable(raw, false);
        CFMachPortInvalidate(raw)
    };
    current.remove_source(&source, mode);
    result
}

// The public cursor APIs may be ignored for background apps. Resolve
// WindowServer's optional per-connection property without a hard dependency.
pub(super) fn allow_background_cursor() {
    use core_foundation::{boolean::CFBoolean, string::CFString};
    unsafe extern "C" {
        fn dlsym(handle: *mut c_void, name: *const std::ffi::c_char) -> *mut c_void;
    }
    type Connection = unsafe extern "C" fn() -> i32;
    type Set = unsafe extern "C" fn(i32, i32, *const c_void, *const c_void) -> i32;
    // SAFETY: Darwin RTLD_DEFAULT, checked pointers and the CGS C ABI.
    unsafe {
        let handle = (-2isize) as *mut c_void;
        let mut get = dlsym(handle, c"CGSMainConnectionID".as_ptr());
        if get.is_null() {
            get = dlsym(handle, c"_CGSDefaultConnection".as_ptr());
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use rikka_core::topology::Rect;

    #[test]
    fn park_point_avoids_hot_corners_and_uses_rightmost_edge() {
        let routes = Routes {
            local: vec![Rect::new(0, 0, 1920, 1080), Rect::new(1920, 0, 1440, 2560)],
            ..Routes::default()
        };
        // Parks on the rightmost visible display's right edge, centered vertically (away from corners).
        assert_eq!(park_point(&routes), Some((3359, 1280)));
    }

    #[test]
    fn software_synthesized_events_never_trigger_reclaim() {
        // Real hardware keyboard/mouse events (source_pid == 0) reclaim focus.
        assert!(is_physical_reclaim_event(10, 0, 0, 0));
        assert!(is_physical_reclaim_event(12, 0, 0, 0));
        assert!(is_physical_reclaim_event(5, 3, 0, 0));
        // Zero-delta mouse move does not reclaim.
        assert!(!is_physical_reclaim_event(5, 0, 0, 0));
        // Software-synthesized events (source_pid != 0) never reclaim.
        assert!(!is_physical_reclaim_event(10, 0, 0, 4242));
        assert!(!is_physical_reclaim_event(12, 0, 0, 4242));
        assert!(!is_physical_reclaim_event(5, 10, 10, 4242));
    }

    #[test]
    fn only_timeout_disables_trigger_tap_reenable() {
        assert!(should_reenable_tap(TAP_DISABLED_BY_TIMEOUT));
        assert!(!should_reenable_tap(TAP_DISABLED_BY_USER_INPUT));
        assert!(!should_reenable_tap(5));
    }
}
