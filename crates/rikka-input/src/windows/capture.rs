//! Low-level input hooks and cursor ownership.
use super::*;

thread_local! {
    static HOOK_STATE: Cell<*mut WinCapture> = const { Cell::new(null_mut()) };
    static LAST_LOCAL_HOOK_MOVE: Cell<Option<Instant>> = const { Cell::new(None) };
}

fn edge_modifier_held_win(modifier: crate::EdgeModifier) -> bool {
    // SAFETY: `GetAsyncKeyState` is a stateless Win32 query safe inside WH_MOUSE_LL.
    unsafe {
        match modifier {
            crate::EdgeModifier::None => true,
            crate::EdgeModifier::Ctrl => GetAsyncKeyState(0x11) < 0,
            crate::EdgeModifier::Alt => GetAsyncKeyState(0x12) < 0,
            crate::EdgeModifier::Shift => GetAsyncKeyState(0x10) < 0,
            crate::EdgeModifier::Meta => GetAsyncKeyState(0x5B) < 0 || GetAsyncKeyState(0x5C) < 0,
        }
    }
}

impl WinCapture {
    pub(crate) fn idle_cursor(&mut self, parked: bool) {
        if parked {
            self.defer_reveal_until = None;
            self.cursor.hide(None);
        } else if self
            .defer_reveal_until
            .is_none_or(|deadline| Instant::now() >= deadline)
        {
            self.defer_reveal_until = None;
            self.cursor.show();
        }
    }
    fn enter(&mut self, p: (i32, i32), delta: (i32, i32)) -> Result<bool> {
        if !self.control.can_send() {
            self.edge_gate.reset();
            return Ok(false);
        }
        // Never block inside WH_MOUSE_LL: fall back to cached routes if the
        // session thread is mid-update so we cannot trip LowLevelHooksTimeout.
        let current = self.control.routes.try_read().ok();
        let routes = current
            .as_deref()
            .and_then(|r| r.as_ref())
            .unwrap_or(&self.routes);
        let locked = !routes.local.is_empty()
            && self.control.fullscreen.load(Ordering::Relaxed)
            && self.control.locked.load(Ordering::Relaxed);
        let clamp_hidden = |last_local: &mut Option<(i32, i32)>| {
            if routes.guard
                && routes.blocked(p)
                && !self.control.focus.any_peer_enters(&self.control, p, delta)
            {
                let (x, y) = routes.visible_point(p);
                *last_local = Some((x, y));
                // SAFETY: Clamps the system cursor back onto a visible local point.
                unsafe {
                    SetCursorPos(x, y);
                }
                return true;
            }
            false
        };
        let Some(((x, y), back)) = routes.enter(p, delta).filter(|_| !locked) else {
            self.edge_gate.leave(p, locked || self.dragging);
            return Ok(clamp_hidden(&mut self.last_local));
        };
        if self.dragging {
            self.edge_gate.reset();
        } else if !self.edge_gate.allows(
            &self.control,
            routes,
            back,
            (x, y),
            edge_modifier_held_win,
        ) {
            return Ok(clamp_hidden(&mut self.last_local));
        }
        let Some(lease) = self.control.focus.acquire_for(&self.control) else {
            return Ok(false);
        };
        if !routes.local.is_empty() {
            let r = routes
                .local
                .iter()
                .find(|r| {
                    r.x <= back.0 && r.right() > back.0 && r.y <= back.1 && r.bottom() > back.1
                })
                .or_else(|| routes.local.first())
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
        // A 1px nudge inside the 16x16 anchor guarantees Windows dispatches WM_SETCURSOR
        // Place the tiny 16x16 cover at the departure edge without warping inside
        // WH_MOUSE_LL; `poll_cursor_warp()` warps only after WH_MOUSE_LL returns
        // and `GetCursorInfo` confirms the global cursor is hidden.
        unsafe {
            if !self.dragging {
                self.settle_until = Some(Instant::now() + Duration::from_millis(50));
                self.cursor.begin_hide_at_edge(self.anchor);
            }
            // Wake GetMessage immediately to process WM_SETCURSOR and arm keyboard hook.
            PostMessageW(null_mut(), WM_NULL, 0, 0);
        }
        Ok(true)
    }
    pub(crate) fn enter_forced(&mut self) -> Result<bool> {
        if self.remote || !self.control.can_send() {
            return Ok(false);
        }
        let current = self.control.routes.try_read().ok();
        let routes = current
            .as_deref()
            .and_then(|r| r.as_ref())
            .unwrap_or(&self.routes);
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
        if let Some(l) = routes.local.first() {
            self.anchor = (l.x + l.width / 2, l.y + l.height / 2);
        }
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
        // SAFETY: Posts `WM_NULL` to our own capture thread's message queue to
        // wake `GetMessageW` immediately for `WM_SETCURSOR` and keyboard hook arming.
        unsafe {
            if !self.dragging {
                self.settle_until = Some(Instant::now() + Duration::from_millis(50));
                self.cursor.begin_hide_at_edge(self.anchor);
            }
            PostMessageW(null_mut(), WM_NULL, 0, 0);
        }
        Ok(true)
    }
    pub(crate) fn resume_anchor(&mut self) {
        self.settle_until = Some(Instant::now() + Duration::from_millis(50));
        self.cursor.begin_hide_at_edge(self.anchor);
        // SAFETY: Posts `WM_NULL` to wake our own capture thread's message queue.
        unsafe {
            PostMessageW(null_mut(), WM_NULL, 0, 0);
        }
    }
    pub(crate) fn poll_cursor_warp(&mut self) {
        if !self.remote || self.dragging || self.close_drop.is_some() {
            return;
        }
        match self.cursor.poll_warp() {
            super::cursor::WarpPoll::Warped => {
                self.settle_until = Some(Instant::now() + Duration::from_millis(50));
            }
            super::cursor::WarpPoll::BlockedByUipi => {
                self.settle_until = Some(Instant::now() + Duration::from_millis(50));
                tracing::warn!(
                    "Windows SetCursorPos blocked by UIPI; using live cursor position as anchor"
                );
            }
            super::cursor::WarpPoll::Idle
            | super::cursor::WarpPoll::Waiting
            | super::cursor::WarpPoll::TimedOut => {}
        }
    }
    pub(crate) fn restore(&mut self) {
        let mut moved_back = true;
        if self.remote {
            self.captured = Default::default();
            self.relative.set(false, 0);
            self.control.in_game.store(false, Ordering::Release);
            self.remote = false;
            self.control.engaged.store(false, Ordering::Release);
            if std::mem::take(&mut self.native) {
                let (x, y) = self.back;
                // SAFETY: return to the selected monitor in desktop coordinates.
                moved_back = unsafe { SetCursorPos(x, y) != 0 };
            }
        }
        // Only reveal the cursor immediately when SetCursorPos succeeded; if UIPI
        // blocked it over an elevated window, keep the center hider active until
        // the SYSTEM worker moves the cursor back to `self.back`.
        if moved_back {
            self.defer_reveal_until = None;
            self.cursor.show();
        } else if self.cursor.is_hidden() {
            self.defer_reveal_until = Some(Instant::now() + Duration::from_millis(30));
        }
        if crate::verbose_diagnostics() {
            let mut cur = windows_sys::Win32::Foundation::POINT::default();
            // SAFETY: `cur` is a valid stack `POINT` out-parameter.
            let cur_ok = unsafe { GetCursorPos(&raw mut cur) != 0 };
            tracing::info!(
                handoff_epoch = self.epoch,
                back_x = self.back.0,
                back_y = self.back.1,
                anchor_x = self.anchor.0,
                anchor_y = self.anchor.1,
                moved_back,
                cur_ok,
                cur_x = cur.x,
                cur_y = cur.y,
                hidden = self.cursor.is_hidden(),
                "beta restore finished"
            );
        }
        self.reset_target();
        self.last_local = None;
        // Guard against stale in-flight WM_MOUSEMOVE packets anchored at the
        // old center position immediately after SetCursorPos(back).
        self.settle_until = Some(Instant::now() + Duration::from_millis(50));
    }
    fn handle_event(&mut self, msg: u32, info: &MSLLHOOKSTRUCT) -> Result<bool> {
        if info.dwExtraInfo == INJECTED_TAG as usize || info.flags & LLMHF_INJECTED != 0 {
            return Ok(false);
        }
        if msg == WM_LBUTTONDOWN {
            crate::set_physical_left_button(true);
        } else if msg == WM_LBUTTONUP {
            crate::set_physical_left_button(false);
        }
        if !self.remote && self.control.focus.parked_by(&self.control) {
            self.control.focus.unpark();
            self.cursor.show();
            self.last_local = Some((info.pt.x, info.pt.y));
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
                // Compare the unclipped WH_MOUSE_LL candidate against the OS-clamped
                // current cursor so pushing outward from a resting edge still yields
                // a non-zero outward delta.
                let mut cur = windows_sys::Win32::Foundation::POINT::default();
                // SAFETY: `cur` is a valid stack `POINT` out-parameter.
                let origin = if unsafe { GetCursorPos(&mut cur) } != 0 {
                    (cur.x, cur.y)
                } else {
                    self.last_local.unwrap_or(at)
                };
                // Swallow stale in-flight WM_MOUSEMOVE packets computed from
                // the old center anchor just before SetCursorPos(back) landed.
                if let Some(deadline) = self.settle_until {
                    if Instant::now() < deadline {
                        let pt_near_anchor = (at.0 - self.anchor.0).abs() <= 250
                            && (at.1 - self.anchor.1).abs() <= 250;
                        let cur_left_anchor = (origin.0 - self.anchor.0).abs() > 250
                            || (origin.1 - self.anchor.1).abs() > 250;
                        if pt_near_anchor && cur_left_anchor {
                            return Ok(true);
                        }
                    } else {
                        self.settle_until = None;
                    }
                }
                let prev = self.last_local.unwrap_or(origin);
                self.last_local = Some(at);
                // In SYSTEM proxy mode, Windows has already updated GetCursorPos to `at`
                // for in-bounds motion, so fall back to `at - prev` when `at == origin`
                // while still using `at - origin` for resting outward pushes past the edge.
                let delta = (
                    if at.0 != origin.0 {
                        at.0 - origin.0
                    } else {
                        at.0 - prev.0
                    },
                    if at.1 != origin.1 {
                        at.1 - origin.1
                    } else {
                        at.1 - prev.1
                    },
                );
                // SAFETY: `GetAsyncKeyState` is a stateless Win32 query for `VK_LBUTTON`.
                if unsafe { GetAsyncKeyState(VK_LBUTTON.into()) } < 0 {
                    if self.drag_at(at) {
                        self.dragging = true;
                        let captured = self.enter(at, delta)?;
                        self.dragging = self.remote;
                        return Ok(captured);
                    }
                    return self.enter(at, (0, 0));
                }
                // Other drags must stay local.
                if [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
                    .iter()
                    // SAFETY: `GetAsyncKeyState` is a stateless Win32 query.
                    .any(|&key| unsafe { GetAsyncKeyState(key.into()) } < 0)
                {
                    self.last_local = None;
                    return self.enter(at, (0, 0));
                }
                return self.enter(at, delta);
            }
            return Ok(false);
        }

        match msg {
            WM_MOUSEMOVE => {
                // During the brief (~2-5ms) deferred hide-before-warp window,
                // hold deltas so pre-warp edge coordinates and post-warp center
                // coordinates can never mix into a huge jump on the remote screen.
                if self.cursor.is_warp_pending() {
                    return Ok(true);
                }
                // Always read live GetCursorPos when available: if SetCursorPos succeeded
                // this equals self.anchor; if UIPI blocked SetCursorPos over an elevated
                // foreground window, this prevents massive runaway deltas from the edge.
                let mut pt = windows_sys::Win32::Foundation::POINT::default();
                // SAFETY: `pt` is a valid stack `POINT` out-parameter.
                let anchor = if unsafe { GetCursorPos(&mut pt) } != 0 {
                    (pt.x, pt.y)
                } else if self.dragging || self.close_drop.is_some() {
                    return Ok(true);
                } else {
                    self.anchor
                };
                let dx = info.pt.x - anchor.0;
                let dy = info.pt.y - anchor.1;
                if let Some(deadline) = self.settle_until {
                    if Instant::now() < deadline {
                        if dx.abs() > 250 || dy.abs() > 250 {
                            if crate::verbose_diagnostics() {
                                tracing::info!(
                                    pt_x = info.pt.x,
                                    pt_y = info.pt.y,
                                    anchor_x = anchor.0,
                                    anchor_y = anchor.1,
                                    dx,
                                    dy,
                                    "beta dropped stale post-warp jump"
                                );
                            }
                            return Ok(true);
                        }
                    } else {
                        self.settle_until = None;
                    }
                }
                if crate::verbose_diagnostics() && (dx.abs() > 250 || dy.abs() > 250) {
                    tracing::info!(
                        pt_x = info.pt.x,
                        pt_y = info.pt.y,
                        anchor_x = anchor.0,
                        anchor_y = anchor.1,
                        dx,
                        dy,
                        "beta large remote mouse delta passed"
                    );
                }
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
                } else if !down {
                    // Never swallow an unmatched mouse-button release that originated
                    // locally on Windows (e.g. an active Explorer OLE drag); swallowing
                    // it can wedge Windows Explorer drag-and-drop until Esc/reboot.
                    return Ok(false);
                }
            }
            WM_XBUTTONDOWN | WM_XBUTTONUP if self.control.extended_mouse => {
                let xbtn = (info.mouseData >> 16) as u16;
                let idx = match xbtn {
                    1 => 3,
                    2 => 4,
                    _ => return Ok(true),
                };
                let down = msg == WM_XBUTTONDOWN;
                if down != (self.held & (1 << idx) != 0) {
                    self.held ^= 1 << idx;
                    self.ordered(if down { DOWN } else { UP }, idx)?;
                } else if !down {
                    // Never swallow an unmatched mouse-button release that originated
                    // locally on Windows (e.g. an active Explorer OLE drag); swallowing
                    // it can wedge Windows Explorer drag-and-drop until Esc/reboot.
                    return Ok(false);
                }
            }
            WM_MOUSEWHEEL => {
                let mut delta = ((info.mouseData >> 16) as u16 as i16) as i32;
                if delta != 0 {
                    if self.control.invert_scroll.load(Ordering::Acquire) {
                        delta = delta.saturating_neg();
                    }
                    self.ordered(WHEEL, delta.clamp(-12000, 12000))?;
                }
            }
            WM_MOUSEHWHEEL if self.control.extended_mouse => {
                let delta = ((info.mouseData >> 16) as u16 as i16) as i32;
                if delta != 0 {
                    self.ordered(HWHEEL, delta.clamp(-12000, 12000))?;
                }
            }
            _ => {}
        }
        Ok(true)
    }

    fn handle_key_raw(&mut self, scan_code: u32, vk_code: u32, flags: u32, down: bool) -> bool {
        if self.receiving.load(Ordering::Acquire)
            && flags & LLKHF_INJECTED == 0
            && self.control.take_back(&self.out).is_err()
        {
            self.failed = true;
        }
        if self.key_active() && flags & LLKHF_INJECTED == 0 {
            let scan = if scan_code > 0xff {
                0
            } else {
                scan_code as i32 | if flags & LLKHF_EXTENDED != 0 { 256 } else { 0 }
            };
            if let Some(scan) = crate::keys::windows_scan(
                scan,
                vk_code as u16,
                self.control.peer_mac,
                self.control.extended_keys,
            ) {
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
                    return true;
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
                    return true;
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
                    return true;
                }
                if let Some(scan) = self.captured.windows_key(
                    scan,
                    down,
                    self.control.mac_shortcuts.load(Ordering::Acquire),
                ) {
                    let scan = self
                        .control
                        .key_remaps
                        .read()
                        .ok()
                        .map_or(scan, |r| self.captured.apply_custom_remap(scan, down, &r));
                    let kind = if down { KEY_DOWN } else { KEY_UP };
                    if !matches!(
                        std::panic::catch_unwind(std::panic::AssertUnwindSafe(
                            || self.ordered(kind, scan)
                        )),
                        Ok(Ok(()))
                    ) {
                        self.failed = true;
                    }
                    return true;
                }
            }
        }
        false
    }

    fn handle_proxy_event(&mut self, ev: crate::windows_ipc::CaptureEvent) {
        use crate::windows_ipc::CaptureEvent;
        match ev {
            CaptureEvent::MouseMove { x, y, .. } => {
                let info = MSLLHOOKSTRUCT {
                    pt: windows_sys::Win32::Foundation::POINT { x, y },
                    mouseData: 0,
                    flags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                };
                match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    self.handle_event(WM_MOUSEMOVE, &info)
                })) {
                    Ok(Ok(_)) => {}
                    Ok(Err(err)) => {
                        tracing::warn!(error = %err, "Windows capture proxy MouseMove failed");
                        self.failed = true;
                    }
                    Err(_) => {
                        tracing::error!("Windows capture proxy MouseMove panicked");
                        self.failed = true;
                    }
                }
            }
            CaptureEvent::MouseButton { button, down } => {
                let (msg, mouse_data) = match (button, down) {
                    (0, true) => (WM_LBUTTONDOWN, 0),
                    (0, false) => (WM_LBUTTONUP, 0),
                    (1, true) => (WM_RBUTTONDOWN, 0),
                    (1, false) => (WM_RBUTTONUP, 0),
                    (2, true) => (WM_MBUTTONDOWN, 0),
                    (2, false) => (WM_MBUTTONUP, 0),
                    (3, true) => (WM_XBUTTONDOWN, 1u32 << 16),
                    (3, false) => (WM_XBUTTONUP, 1u32 << 16),
                    (4, true) => (WM_XBUTTONDOWN, 2u32 << 16),
                    (4, false) => (WM_XBUTTONUP, 2u32 << 16),
                    _ => return,
                };
                let info = MSLLHOOKSTRUCT {
                    pt: windows_sys::Win32::Foundation::POINT::default(),
                    mouseData: mouse_data,
                    flags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                };
                if !matches!(
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.handle_event(msg, &info)
                    })),
                    Ok(Ok(_))
                ) {
                    self.failed = true;
                }
            }
            CaptureEvent::MouseWheel { horizontal, delta } => {
                let msg = if horizontal {
                    WM_MOUSEHWHEEL
                } else {
                    WM_MOUSEWHEEL
                };
                let mouse_data = u32::from(delta as i16 as u16) << 16;
                let info = MSLLHOOKSTRUCT {
                    pt: windows_sys::Win32::Foundation::POINT::default(),
                    mouseData: mouse_data,
                    flags: 0,
                    time: 0,
                    dwExtraInfo: 0,
                };
                if !matches!(
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        self.handle_event(msg, &info)
                    })),
                    Ok(Ok(_))
                ) {
                    self.failed = true;
                }
            }
            CaptureEvent::Key {
                scan,
                vk,
                flags,
                down,
            } => {
                let _ = self.handle_key_raw(u32::from(scan), u32::from(vk), flags, down);
            }
        }
    }
}

unsafe extern "system" fn mouse_hook_proc(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        if wparam as u32 == WM_MOUSEMOVE {
            LAST_LOCAL_HOOK_MOVE.with(|c| c.set(Some(Instant::now())));
        }
        let ptr = HOOK_STATE.with(Cell::get);
        if !ptr.is_null() {
            // SAFETY: `run_capture` owns `WinCapture` for the full lifetime of this hook.
            let state = unsafe { &mut *ptr };
            // SAFETY: Windows passes a valid `MSLLHOOKSTRUCT` pointer in `lparam`
            // for `WH_MOUSE_LL` when `code >= 0`.
            let info = unsafe { &*(lparam as *const MSLLHOOKSTRUCT) };
            match std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                state.handle_event(wparam as u32, info)
            })) {
                Ok(Ok(true)) => return 1,
                Ok(Ok(false)) => {}
                Ok(Err(err)) => {
                    tracing::warn!(msg = wparam as u32, error = %err, "Windows WH_MOUSE_LL handler failed");
                    state.failed = true;
                    return 1;
                }
                Err(_) => {
                    tracing::error!(msg = wparam as u32, "Windows WH_MOUSE_LL handler panicked");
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
    state.cursor.prepare()?;
    // SAFETY: `GetSystemMetrics` is a stateless Win32 query for primary display size.
    state.anchor = unsafe {
        (
            GetSystemMetrics(SM_CXSCREEN) / 2,
            GetSystemMetrics(SM_CYSCREEN) / 2,
        )
    };

    // Prefer the SYSTEM capture proxy when RikkaInputService is running so the
    // desktop GUI stays at standard (Medium) integrity while still crossing
    // elevated windows, UAC prompts, and the Lock Screen seamlessly.
    {
        // SAFETY: `MSG` is a plain Win32 C struct where all-zero is valid.
        let mut init_msg: MSG = unsafe { std::mem::zeroed() };
        // SAFETY: ensures this thread's Win32 message queue exists before the
        // proxy reader thread can call PostThreadMessageW.
        unsafe {
            let _ = PeekMessageW(&raw mut init_msg, null_mut(), 0, 0, PM_NOREMOVE);
        }
        // SAFETY: `GetCurrentThreadId` is a stateless Win32 query.
        let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
        if let Some(proxy) = super::capture_proxy::ProxySubscription::subscribe(move || {
            // SAFETY: `thread` owns an initialized message queue until `proxy` drops.
            unsafe {
                PostThreadMessageW(thread, WM_NULL, 0, 0);
            }
        }) {
            tracing::info!("Windows capture using SYSTEM proxy (RikkaInputService)");
            match run_proxy_loop(&mut state, &stop, proxy, thread) {
                ProxyExit::Done(res) => return res,
                ProxyExit::Fallback => {
                    tracing::warn!(
                        "Windows SYSTEM capture proxy disconnected; falling back to local hook"
                    );
                    if state.remote {
                        state.held = 0;
                        state.restore();
                    }
                }
            }
        }
    }

    run_local_hook_loop(state, stop)
}

enum ProxyExit {
    Done(Result<()>),
    Fallback,
}

fn run_proxy_loop(
    state: &mut WinCapture,
    stop: &StopHandle,
    mut proxy: super::capture_proxy::ProxySubscription,
    thread: u32,
) -> ProxyExit {
    use super::capture_proxy::PeerProxyState;
    let mut interval = state.poll_ms(true);
    // SAFETY: Creates a thread-owned timer cleaned up with `KillTimer` below.
    let mut timer = unsafe { SetTimer(null_mut(), 0, interval, None) };
    if timer == 0 {
        return ProxyExit::Fallback;
    }
    let _wake = stop.wake.register(move || {
        // SAFETY: `thread` owns a live message queue until `_wake` is dropped.
        unsafe {
            PostThreadMessageW(thread, WM_NULL, 0, 0);
        }
    });
    stop.mark_ready();
    // SAFETY: `MSG` is a plain Win32 C struct where all-zero is valid.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let mut was_remote = false;
    let mut was_pinned = false;
    let mut wait_epoch: Option<u32> = None;
    let mut reveal_deadline: Option<Instant> = None;
    let mut trace_local_after_return: u8 = 0;
    let exit = loop {
        // Clear wakeup latch before draining so any packet arriving after the
        // queue empties is guaranteed to post a fresh wake message.
        proxy.clear_wake();
        // Drain queued events from the SYSTEM capture worker.
        for _ in 0..512 {
            match proxy.rx.try_recv() {
                Ok(ev) => {
                    // Drop any pre-warp MouseMove packets stamped with an older
                    // state epoch so queued local-edge or center-anchor coordinates
                    // cannot compute a bogus delta across a mode transition.
                    if let Some(target) = wait_epoch
                        && let crate::windows_ipc::CaptureEvent::MouseMove { epoch, .. } = ev
                    {
                        if (epoch.wrapping_sub(target) as i32) < 0 {
                            continue;
                        }
                        wait_epoch = None;
                        if state.remote
                            && !state.dragging
                            && state.close_drop.is_none()
                            && !state.cursor.is_warp_pending()
                        {
                            state.settle_until = Some(Instant::now() + Duration::from_millis(50));
                            state.cursor.hide(Some(state.anchor));
                            state.cursor.flush_hide();
                        }
                    }
                    if !state.remote
                        && trace_local_after_return > 0
                        && crate::verbose_diagnostics()
                        && let crate::windows_ipc::CaptureEvent::MouseMove { x, y, epoch } = ev
                    {
                        trace_local_after_return -= 1;
                        let mut cur = windows_sys::Win32::Foundation::POINT::default();
                        // SAFETY: `cur` is a valid stack `POINT` out-parameter.
                        let cur_ok = unsafe { GetCursorPos(&raw mut cur) != 0 };
                        tracing::info!(
                            ev_x = x,
                            ev_y = y,
                            epoch,
                            cur_ok,
                            cur_x = cur.x,
                            cur_y = cur.y,
                            back_x = state.back.0,
                            back_y = state.back.1,
                            "beta proxy local move after return"
                        );
                    }
                    let before_remote = state.remote;
                    state.handle_proxy_event(ev);
                    if before_remote != state.remote {
                        // Immediately break to push the new `SetState` (and `SetCursorPos`
                        // on exit) to the SYSTEM worker before consuming more queued
                        // pipe packets, and re-wake immediately for any buffered clicks.
                        // SAFETY: Posts `WM_NULL` to our own thread's message queue.
                        unsafe {
                            PostThreadMessageW(thread, WM_NULL, 0, 0);
                        }
                        break;
                    }
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => break,
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    break;
                }
            }
            if state.failed {
                break;
            }
        }
        let now = Instant::now();
        if state.failed {
            break ProxyExit::Done(Err("capture proxy or transport stopped".into()));
        }
        if stop.is_stopped()
            || state
                .home
                .as_ref()
                .map_or(&state.conn, |h| &h.0)
                .close_reason()
                .is_some()
        {
            break ProxyExit::Done(Ok(()));
        }
        if !proxy.is_alive() {
            break ProxyExit::Done(Err("SYSTEM capture stopped; restarting input".into()));
        }
        if state.remote && state.home.is_some() && state.conn.close_reason().is_some() {
            state.held = 0;
            state.restore();
        }
        if let Err(err) = state.flush(now) {
            break ProxyExit::Done(Err(err));
        }
        state.poll_cursor_warp();
        if !state.remote
            && state.control.force_enter.swap(false, Ordering::AcqRel)
            && let Err(err) = state.enter_forced()
        {
            break ProxyExit::Done(Err(err));
        }

        if was_remote && !state.remote {
            // Move cursor back to the exit seam via SYSTEM privileges BEFORE
            // releasing interception so it cannot flash at the center anchor.
            if crate::verbose_diagnostics() {
                let mut cur = windows_sys::Win32::Foundation::POINT::default();
                // SAFETY: `cur` is a valid stack `POINT` out-parameter.
                let cur_ok = unsafe { GetCursorPos(&raw mut cur) != 0 };
                tracing::info!(
                    back_x = state.back.0,
                    back_y = state.back.1,
                    anchor_x = state.anchor.0,
                    anchor_y = state.anchor.1,
                    cur_ok,
                    cur_x = cur.x,
                    cur_y = cur.y,
                    was_pinned,
                    hidden = state.cursor.is_hidden(),
                    "beta proxy return set_cursor_pos"
                );
                trace_local_after_return = 3;
            }
            proxy.set_cursor_pos(state.back.0, state.back.1);
            if state.cursor.is_hidden() {
                reveal_deadline = Some(now + Duration::from_millis(30));
            }
        }
        // Sync interception state to the SYSTEM worker. Defer SYSTEM-side
        // `pin_cursor` warp until the 16x16 cover confirms the cursor is hidden.
        let pin_cursor = state.remote
            && !state.dragging
            && state.close_drop.is_none()
            && !state.cursor.is_warp_pending();
        let epoch = proxy.update_state(PeerProxyState {
            remote: state.remote,
            grab_keyboard: state.key_active(),
            pass_release: state.dragging || (state.held & 1 == 0),
            pin_cursor,
            watch_local_keys: !state.remote && state.receiving.load(Ordering::Acquire),
            anchor_x: state.anchor.0,
            anchor_y: state.anchor.1,
        });
        if state.remote && (!was_remote || (!was_pinned && pin_cursor)) {
            wait_epoch = Some(epoch);
            reveal_deadline = None;
        } else if was_remote && !state.remote {
            wait_epoch = Some(epoch);
        }
        if !state.remote && state.cursor.is_hidden() {
            let mut pt = windows_sys::Win32::Foundation::POINT::default();
            // SAFETY: `pt` is a valid stack `POINT` out-parameter.
            let cur_ok = unsafe { GetCursorPos(&mut pt) != 0 };
            let left_anchor = cur_ok
                && ((pt.x - state.anchor.0).abs() > 16 || (pt.y - state.anchor.1).abs() > 16);
            let timed_out = reveal_deadline.is_none_or(|d| now >= d);
            if left_anchor || timed_out {
                if crate::verbose_diagnostics() {
                    tracing::info!(
                        back_x = state.back.0,
                        back_y = state.back.1,
                        cur_ok,
                        cur_x = pt.x,
                        cur_y = pt.y,
                        left_anchor,
                        timed_out,
                        "beta proxy return cursor revealed"
                    );
                }
                state.defer_reveal_until = None;
                state.cursor.show();
                reveal_deadline = None;
            }
        }
        was_remote = state.remote;
        was_pinned = pin_cursor;

        let next = state.poll_ms(true);
        if next != interval {
            // SAFETY: Replaces this thread's existing timer with the updated interval.
            let replacement = unsafe { SetTimer(null_mut(), timer, next, None) };
            if replacement == 0 {
                break ProxyExit::Done(Err("cannot update input timer".into()));
            }
            timer = replacement;
            interval = next;
        }
        // SAFETY: Standard Win32 message loop for this capture thread.
        let status = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if status <= 0 {
            break ProxyExit::Done(Ok(()));
        }
        // SAFETY: Dispatches the valid `MSG` retrieved by `GetMessageW` above.
        unsafe {
            TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    };
    // SAFETY: Destroys this thread's timer before leaving `run_proxy_loop`.
    unsafe {
        if timer != 0 {
            KillTimer(null_mut(), timer);
        }
    }
    exit
}

fn run_local_hook_loop(mut state: WinCapture, stop: StopHandle) -> Result<()> {
    HOOK_STATE.with(|slot| slot.set(&raw mut state));
    struct ClearHook;
    impl Drop for ClearHook {
        fn drop(&mut self) {
            HOOK_STATE.with(|slot| slot.set(null_mut()));
        }
    }
    let _clear = ClearHook;

    // SAFETY: installs a thread-bound low-level mouse hook serviced by GetMessageW below.
    let mut hook = unsafe { SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), null_mut(), 0) };
    if hook.is_null() {
        let err = std::io::Error::last_os_error();
        tracing::warn!(error = %err, "Windows SetWindowsHookExW(WH_MOUSE_LL) failed");
        return Err("SetWindowsHookExW failed".into());
    }
    LAST_LOCAL_HOOK_MOVE.with(|c| c.set(Some(Instant::now())));
    let mut last_watch_pos = windows_sys::Win32::Foundation::POINT::default();
    // SAFETY: `last_watch_pos` is a valid stack `POINT` out-parameter.
    let _ = unsafe { GetCursorPos(&raw mut last_watch_pos) };
    let mut next_hook_watch = Instant::now() + Duration::from_secs(3);
    // enter() posts WM_NULL immediately on a local crossing.
    let mut interval = state.poll_ms(true);
    // SAFETY: Creates a thread-owned timer cleaned up with `KillTimer` below.
    let mut timer = unsafe { SetTimer(null_mut(), 0, interval, None) };

    if timer == 0 {
        // SAFETY: Unhooks `hook` installed above on timer creation failure.
        unsafe {
            UnhookWindowsHookEx(hook);
        }
        return Err("capture timer unavailable".into());
    }
    // SetTimer created the thread message queue. The registration is removed
    // before this thread exits, so its id cannot be reused while signalling.
    // SAFETY: `GetCurrentThreadId` is a stateless Win32 query.
    let thread = unsafe { windows_sys::Win32::System::Threading::GetCurrentThreadId() };
    let _wake = stop.wake.register(move || {
        // SAFETY: `thread` owns a live message queue until `_wake` is dropped.
        unsafe {
            PostThreadMessageW(thread, WM_NULL, 0, 0);
        }
    });
    stop.mark_ready();
    let mut keyboard: HHOOK = null_mut();
    // SAFETY: `MSG` is a plain Win32 C struct where all-zero is valid.
    let mut msg: MSG = unsafe { std::mem::zeroed() };
    let mut retry_proxy = Instant::now() + Duration::from_secs(3);
    let result = loop {
        let now = Instant::now();
        if now >= next_hook_watch && !state.remote && !state.control.focus.any_remote() {
            next_hook_watch = now + Duration::from_secs(3);
            let mut pt = windows_sys::Win32::Foundation::POINT::default();
            // SAFETY: `pt` is a valid stack `POINT` out-parameter.
            if unsafe { GetCursorPos(&raw mut pt) != 0 } {
                let moved =
                    (pt.x - last_watch_pos.x).abs() > 20 || (pt.y - last_watch_pos.y).abs() > 20;
                let stale = LAST_LOCAL_HOOK_MOVE
                    .with(Cell::get)
                    .is_some_and(|t| now.saturating_duration_since(t) > Duration::from_secs(2));
                if moved && stale {
                    tracing::warn!(
                        "Windows local WH_MOUSE_LL appears silently evicted; reinstalling hook"
                    );
                    // SAFETY: Replaces the thread-bound `WH_MOUSE_LL` hook on this capture thread.
                    unsafe {
                        let _ = UnhookWindowsHookEx(hook);
                        hook = SetWindowsHookExW(WH_MOUSE_LL, Some(mouse_hook_proc), null_mut(), 0);
                    }
                    if hook.is_null() {
                        break Err("WH_MOUSE_LL reinstall failed".into());
                    }
                    LAST_LOCAL_HOOK_MOVE.with(|c| c.set(Some(now)));
                }
                last_watch_pos = pt;
            }
        }
        if now >= retry_proxy
            && !state.remote
            && !state.receiving.load(Ordering::Acquire)
            && !state.dragging
        {
            retry_proxy = now + Duration::from_secs(3);
            if let Some(proxy) = super::capture_proxy::ProxySubscription::subscribe(move || {
                // SAFETY: the capture thread owns a message queue until the proxy drops.
                unsafe {
                    PostThreadMessageW(thread, WM_NULL, 0, 0);
                }
            }) {
                tracing::info!(
                    "Windows capture upgraded from local hook to SYSTEM proxy (RikkaInputService)"
                );
                // SAFETY: remove local hooks before consuming proxy events.
                unsafe {
                    if !keyboard.is_null() {
                        UnhookWindowsHookEx(keyboard);
                    }
                    UnhookWindowsHookEx(hook);
                    KillTimer(null_mut(), timer);
                }
                drop(_wake);
                return match run_proxy_loop(&mut state, &stop, proxy, thread) {
                    ProxyExit::Done(result) => result,
                    ProxyExit::Fallback => Err("cannot initialize capture proxy timer".into()),
                };
            }
        }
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
        // If a 3rd-device hop destination closed while focused, restore focus
        // cleanly instead of letting writes fail and tear down the home session.
        if state.remote && state.home.is_some() && state.conn.close_reason().is_some() {
            state.held = 0;
            state.restore();
        }
        if let Err(err) = state.flush(now) {
            break Err(err);
        }
        state.poll_cursor_warp();
        if !state.remote
            && state.control.force_enter.swap(false, Ordering::AcqRel)
            && let Err(err) = state.enter_forced()
        {
            break Err(err);
        }
        if state.key_monitor() && keyboard.is_null() {
            state.captured = Default::default();
            // SAFETY: Installs a thread-bound `WH_KEYBOARD_LL` hook unhooked before exit.
            keyboard =
                unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(keyboard_hook), null_mut(), 0) };
            if keyboard.is_null() {
                let err = std::io::Error::last_os_error();
                tracing::warn!(error = %err, "Windows SetWindowsHookExW(WH_KEYBOARD_LL) failed");
                break Err("keyboard hook unavailable".into());
            }
        } else if !state.key_monitor() && !keyboard.is_null() {
            // SAFETY: `keyboard` is a live `HHOOK` installed on this thread.
            unsafe {
                UnhookWindowsHookEx(keyboard);
            }
            keyboard = null_mut();
        }
        let next = state.poll_ms(true);
        if next != interval {
            // SAFETY: a thread timer with the same id replaces the previous timer.
            let replacement = unsafe { SetTimer(null_mut(), timer, next, None) };
            if replacement == 0 {
                break Err("cannot update input timer".into());
            }
            timer = replacement;
            interval = next;
        }
        // SAFETY: standard Win32 message loop for this capture thread.
        let status = unsafe { GetMessageW(&mut msg, null_mut(), 0, 0) };
        if status <= 0 {
            break Ok(());
        }
        // SAFETY: Dispatches the valid `MSG` retrieved by `GetMessageW` above.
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
        // SAFETY: Windows passes a valid `KBDLLHOOKSTRUCT` pointer in `l` when
        // `code == HC_ACTION`.
        let info = unsafe { &*(l as *const KBDLLHOOKSTRUCT) };
        let down = info.flags & LLKHF_UP == 0;
        if state.handle_key_raw(info.scanCode, info.vkCode, info.flags, down) {
            return 1;
        }
    }
    // SAFETY: Forwards unhandled keyboard events to the next hook in the chain.
    unsafe { CallNextHookEx(null_mut(), code, w, l) }
}
