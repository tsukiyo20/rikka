//! Local pan or a verified, epoch-bound remote gesture. No clipboard writes
//! and no simulated clicks into whatever app happens to be frontmost.
use rikka_session::{DragState, DragTicket};
use std::path::PathBuf;

pub(super) fn track(ticket: DragTicket, paths: Vec<PathBuf>) {
    #[cfg(target_os = "macos")]
    dispatch2::DispatchQueue::main().exec_async(move || {
        if let Some(mtm) = objc2::MainThreadMarker::new() {
            let fallback = ticket.clone();
            if let Err(exc) = objc2::exception::catch(std::panic::AssertUnwindSafe(move || {
                mac::remote(mtm, ticket, &paths);
            })) {
                let detail = exc
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown Objective-C exception".into());
                tracing::error!(
                    exception = %detail,
                    "caught Objective-C exception in macOS remote native drag"
                );
                rikka_session::set_remote_drag_active(false);
                fallback.cancel();
            }
        }
    });
    #[cfg(windows)]
    std::thread::spawn(move || {
        if let Err(error) = win::begin(&paths, Some(ticket.clone())) {
            tracing::warn!(error = %error, "Windows continuous shell drag failed");
            ticket.cancel();
        }
    });
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        let _ = paths;
        ticket.cancel();
    }
}

#[cfg(target_os = "macos")]
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGEventSourceButtonState(state_id: i32, button: u32) -> bool;
}

#[cfg(target_os = "macos")]
fn mac_hid_left_button_held() -> bool {
    // SAFETY: `CGEventSourceButtonState(kCGEventSourceStateHIDSystemState=1,
    // kCGMouseButtonLeft=0)` is a stateless CoreGraphics query.
    // Reads hardware HID state directly because CGEventTap swallowed LeftMouseDown
    // while controlling a remote peer, leaving NSEvent::pressedMouseButtons() == 0.
    unsafe { CGEventSourceButtonState(1, 0) }
}

pub(super) fn is_left_button_held() -> bool {
    if rikka_session::physical_left_button_down() {
        return true;
    }
    #[cfg(windows)]
    {
        use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
        // SAFETY: `GetAsyncKeyState` is a stateless Win32 query for `VK_LBUTTON`.
        unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON.0)) < 0 }
    }
    #[cfg(target_os = "macos")]
    {
        mac_hid_left_button_held()
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    {
        false
    }
}

pub(super) fn handoff(paths: Vec<PathBuf>) {
    #[cfg(windows)]
    start(paths);
    #[cfg(target_os = "macos")]
    {
        if paths.is_empty()
            || paths.iter().any(|p| {
                !p.is_absolute()
                    || !p
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() || m.is_dir())
            })
        {
            return;
        }
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new()
                && let Err(exc) = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
                    mac::handoff(mtm, &paths);
                }))
            {
                let detail = exc
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown Objective-C exception".into());
                tracing::error!(
                    exception = %detail,
                    "caught Objective-C exception in macOS handoff native drag"
                );
            }
        });
    }
    #[cfg(not(any(windows, target_os = "macos")))]
    let _ = paths;
}

pub(super) fn start(paths: Vec<PathBuf>) {
    if paths.is_empty()
        || paths.iter().any(|p| {
            !p.is_absolute()
                || !p
                    .symlink_metadata()
                    .is_ok_and(|m| m.is_file() || m.is_dir())
        })
    {
        return;
    }
    #[cfg(target_os = "macos")]
    if let Some(mtm) = objc2::MainThreadMarker::new() {
        if let Err(exc) = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
            mac::begin(mtm, &paths);
        })) {
            let detail = exc
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown Objective-C exception".into());
            tracing::error!(
                exception = %detail,
                "caught Objective-C exception in macOS local native drag"
            );
        }
    } else {
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new()
                && let Err(exc) = objc2::exception::catch(std::panic::AssertUnwindSafe(|| {
                    mac::begin(mtm, &paths);
                }))
            {
                let detail = exc
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown Objective-C exception".into());
                tracing::error!(
                    exception = %detail,
                    "caught Objective-C exception in macOS local native drag"
                );
            }
        });
    }
    #[cfg(windows)]
    {
        // SAFETY: `ReleaseCapture` takes no arguments and safely releases any
        // mouse capture held by the current thread's window.
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        // OLE runs a nested message loop. Give it a dedicated STA so the
        // UI and input forwarding can keep running until mouse-up.
        std::thread::spawn(move || {
            if let Err(error) = win::begin(&paths, None) {
                tracing::warn!(error = %error, "Shell drag failed");
            }
        });
    }
}

#[cfg(target_os = "macos")]
mod apple;
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::{
        AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
        runtime::ProtocolObject,
    };
    use objc2_app_kit::*;
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSRect, NSSize, NSString, NSURL};

    use objc2_foundation::{NSPoint, NSProcessInfo, NSRunLoop, NSRunLoopCommonModes, NSTimer};
    struct ActiveDrag {
        seq: isize,
        ticket: Option<DragTicket>,
        helper: Option<Retained<NSWindow>>,
    }
    thread_local! {
        static ACTIVE: std::cell::RefCell<Option<ActiveDrag>> = const { std::cell::RefCell::new(None) };
    }
    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "RikkaDragSource"]
        struct Source;
        unsafe impl NSObjectProtocol for Source {}
        unsafe impl NSDraggingSource for Source {
            #[unsafe(method(draggingSession:endedAtPoint:operation:))]
            fn ended(&self, session: &NSDraggingSession, _point: NSPoint, op: NSDragOperation) {
                ACTIVE.with_borrow_mut(|slot| {
                    if slot
                        .as_ref()
                        .is_some_and(|a| a.seq == session.draggingSequenceNumber())
                        && let Some(active) = slot.take()
                    {
                        if let Some(w) = active.helper {
                            w.orderOut(None);
                        }
                        if active.ticket.is_some() {
                            rikka_session::set_remote_drag_active(false);
                        }
                        if op.is_empty()
                            && let Some(ticket) = active.ticket
                        {
                            ticket.cancel();
                        }
                    }
                });
            }
            #[unsafe(method(draggingSession:sourceOperationMaskForDraggingContext:))]
            fn mask(
                &self,
                _session: &NSDraggingSession,
                context: NSDraggingContext,
            ) -> NSDragOperation {
                if context == NSDraggingContext::WithinApplication {
                    return NSDragOperation::empty();
                }
                NSDragOperation::Copy
            }
        }
    );

    pub(super) fn begin(mtm: MainThreadMarker, paths: &[PathBuf]) {
        let Some(event) = NSApplication::sharedApplication(mtm).currentEvent() else {
            return;
        };
        if NSEvent::pressedMouseButtons() & 1 == 0
            || !matches!(
                event.r#type(),
                NSEventType::LeftMouseDragged | NSEventType::LeftMouseDown
            )
        {
            return;
        }
        launch(mtm, paths, event, None, None);
    }
    fn mouse(window: &NSWindow, kind: NSEventType) -> Option<Retained<NSEvent>> {
        NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
            kind,window.mouseLocationOutsideOfEventStream(),NSEventModifierFlags::empty(),
            NSProcessInfo::processInfo().systemUptime(),window.windowNumber(),None,0,1,0.)
    }
    struct CancelOnDrop(Option<DragTicket>);
    impl Drop for CancelOnDrop {
        fn drop(&mut self) {
            if let Some(ticket) = self.0.take() {
                ticket.cancel();
            }
        }
    }

    fn make_helper_window(mtm: MainThreadMarker) -> Retained<NSWindow> {
        let loc = NSEvent::mouseLocation();
        let rect = NSRect::new(
            NSPoint::new(loc.x - 16.0, loc.y - 16.0),
            NSSize::new(32.0, 32.0),
        );
        // SAFETY: borderless non-activating transparent host window on the main thread
        // so NSDraggingSession can start even when Rikka is minimized to the menu bar.
        let window = unsafe {
            NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                rect,
                NSWindowStyleMask::Borderless,
                NSBackingStoreType::Buffered,
                false,
            )
        };
        let content = NSView::initWithFrame(
            NSView::alloc(mtm),
            NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(32.0, 32.0)),
        );
        window.setContentView(Some(&content));
        window.setOpaque(false);
        window.setBackgroundColor(Some(&NSColor::clearColor()));
        window.setAlphaValue(1.0);
        window.setIgnoresMouseEvents(true);
        window.setLevel(NSFloatingWindowLevel);
        window.orderFrontRegardless();
        window
    }

    fn drag_preview_for_path(
        path: &std::path::Path,
        ns_path: &NSString,
    ) -> (Retained<NSImage>, NSSize) {
        let is_image = path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|ext| {
                matches!(
                    ext.to_ascii_lowercase().as_str(),
                    "png"
                        | "jpg"
                        | "jpeg"
                        | "webp"
                        | "gif"
                        | "heic"
                        | "heif"
                        | "bmp"
                        | "tiff"
                        | "tif"
                )
            });
        if is_image
            && path
                .metadata()
                .is_ok_and(|m| m.is_file() && m.len() <= 25 * 1024 * 1024)
            && let Some(img) = NSImage::initWithContentsOfFile(NSImage::alloc(), ns_path)
        {
            let raw = img.size();
            if raw.width > 0.0 && raw.height > 0.0 {
                let max_dim = 72.0_f64;
                let scale = (max_dim / raw.width.max(raw.height)).min(1.0);
                let w = (raw.width * scale).max(32.0);
                let h = (raw.height * scale).max(32.0);
                return (img, NSSize::new(w, h));
            }
        }
        let icon = NSWorkspace::sharedWorkspace().iconForFile(ns_path);
        (icon, NSSize::new(48.0, 48.0))
    }

    pub(super) fn handoff(mtm: MainThreadMarker, paths: &[PathBuf]) {
        if ACTIVE.with_borrow(Option::is_some) {
            tracing::warn!("macOS handoff drag skipped: session already active");
            return;
        }
        if !super::is_left_button_held() {
            return;
        }
        let helper = make_helper_window(mtm);
        let Some(event) = mouse(&helper, NSEventType::LeftMouseDragged) else {
            helper.orderOut(None);
            return;
        };
        tracing::info!(
            paths = paths.len(),
            "starting macOS handoff NSDraggingSession"
        );
        launch(mtm, paths, event, None, Some(helper));
    }

    pub(super) fn remote(mtm: MainThreadMarker, ticket: DragTicket, paths: &[PathBuf]) {
        let mut guard = CancelOnDrop(Some(ticket));
        if ACTIVE.with_borrow(Option::is_some) {
            tracing::warn!("macOS remote continuous drag skipped: session already active");
            return;
        }
        if NSEvent::pressedMouseButtons() != 0 {
            tracing::warn!(
                buttons = NSEvent::pressedMouseButtons(),
                "macOS remote continuous drag skipped: local mouse button pressed"
            );
            return;
        }
        let helper = make_helper_window(mtm);
        let Some(event) = mouse(&helper, NSEventType::LeftMouseDragged) else {
            helper.orderOut(None);
            tracing::warn!(
                "macOS remote continuous drag failed: synthetic mouse event unavailable"
            );
            return;
        };
        tracing::info!(
            paths = paths.len(),
            "starting macOS remote continuous NSDraggingSession"
        );
        launch(mtm, paths, event, guard.0.take(), Some(helper));
    }
    // Drive only Rikka's own tracking loop. Never send a click or key to
    // another app. Common modes keep ticking during AppKit event tracking.
    fn track_remote(
        mtm: MainThreadMarker,
        window: Retained<NSWindow>,
        ticket: Option<DragTicket>,
        seq: isize,
        helper: Option<Retained<NSWindow>>,
    ) {
        ACTIVE.with_borrow_mut(|s| {
            *s = Some(ActiveDrag {
                seq,
                ticket: ticket.clone(),
                helper,
            });
        });
        let last_loc = std::cell::Cell::new(None::<(f64, f64)>);
        let callback = block2::RcBlock::new(move |timer: std::ptr::NonNull<NSTimer>| {
            // SAFETY: `NSTimer` passes a valid non-null reference to itself for
            // the duration of this main-thread callback.
            let timer = unsafe { timer.as_ref() };
            if !ACTIVE.with_borrow(|s| s.as_ref().is_some_and(|a| a.seq == seq)) {
                timer.invalidate();
                return;
            }
            let loc = window.mouseLocationOutsideOfEventStream();
            let moved = last_loc
                .get()
                .is_none_or(|(lx, ly)| (loc.x - lx).abs() > 0.25 || (loc.y - ly).abs() > 0.25);
            let event = match ticket.as_ref().map(DragTicket::state) {
                Some(DragState::Held) => {
                    if !moved {
                        return;
                    }
                    last_loc.set(Some((loc.x, loc.y)));
                    mouse(&window, NSEventType::LeftMouseDragged)
                }
                Some(DragState::Released) => {
                    timer.invalidate();
                    rikka_session::set_remote_drag_active(false);
                    mouse(&window, NSEventType::LeftMouseUp)
                }
                Some(DragState::Cancelled) => {
                    timer.invalidate();
                    rikka_session::set_remote_drag_active(false);
                    let esc = NSString::from_str("\u{1b}");
                    NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                        NSEventType::KeyDown,loc,NSEventModifierFlags::empty(),NSProcessInfo::processInfo().systemUptime(),window.windowNumber(),None,&esc,&esc,false,53)
                }
                None => {
                    // Local handoff drag: track the hardware mouse button directly.
                    if super::is_left_button_held() {
                        if !moved {
                            return;
                        }
                        last_loc.set(Some((loc.x, loc.y)));
                        mouse(&window, NSEventType::LeftMouseDragged)
                    } else {
                        timer.invalidate();
                        mouse(&window, NSEventType::LeftMouseUp)
                    }
                }
            };
            if let Some(event) = event {
                NSApplication::sharedApplication(mtm).postEvent_atStart(&event, false);
            }
        });
        // SAFETY: `callback` is copied by `NSTimer` and runs exclusively on
        // the main run loop; `NSRunLoopCommonModes` is an immutable Foundation constant.
        unsafe {
            let timer = NSTimer::timerWithTimeInterval_repeats_block(1. / 120., true, &callback);
            NSRunLoop::mainRunLoop().addTimer_forMode(&timer, NSRunLoopCommonModes);
        }
    }
    fn launch(
        mtm: MainThreadMarker,
        paths: &[PathBuf],
        event: Retained<NSEvent>,
        ticket: Option<DragTicket>,
        helper: Option<Retained<NSWindow>>,
    ) {
        let mut guard = CancelOnDrop(ticket);
        let Some(view) = event.window(mtm).and_then(|w| w.contentView()) else {
            if let Some(w) = helper {
                w.orderOut(None);
            }
            return;
        };
        let cursor = view.convertPoint_fromView(event.locationInWindow(), None);
        let mut items = Vec::new();
        if let Some(file) = guard.0.as_ref().and_then(DragTicket::promise) {
            let item = super::apple::item(file);
            let ext = std::path::Path::new(file.name())
                .extension()
                .and_then(|e| e.to_str())
                .unwrap_or("public.data");
            #[allow(deprecated)]
            let icon = NSWorkspace::sharedWorkspace().iconForFileType(&NSString::from_str(ext));
            let preview_size = NSSize::new(48., 48.);
            let origin = NSPoint::new(
                cursor.x - preview_size.width * 0.5,
                cursor.y - preview_size.height * 0.5,
            );
            // SAFETY: `NSImage` is a valid retained dragging-item contents object
            // accepted by `setDraggingFrame:contents:`.
            unsafe {
                item.setDraggingFrame_contents(NSRect::new(origin, preview_size), Some(&icon));
            }
            items.push(item);
        }
        for path in paths {
            let Some(path_str) = path.to_str() else {
                return;
            };
            let name = NSString::from_str(path_str);
            let url = NSURL::fileURLWithPath(&name);
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let (preview, preview_size) = drag_preview_for_path(path, &name);
            let origin = NSPoint::new(
                cursor.x - preview_size.width * 0.5,
                cursor.y - preview_size.height * 0.5,
            );
            // SAFETY: `NSImage` is a valid retained dragging-item contents object.
            unsafe {
                item.setDraggingFrame_contents(NSRect::new(origin, preview_size), Some(&preview));
            }
            items.push(item);
        }
        if items.is_empty() {
            return;
        }
        thread_local! {static SOURCE: std::cell::OnceCell<Retained<Source>> = const { std::cell::OnceCell::new() };}
        SOURCE.with(|cell| {
            // SAFETY: `Source` inherits directly from `NSObject` on the main
            // thread and `init` returns a retained `Source` instance.
            let source = cell.get_or_init(|| unsafe { msg_send![Source::alloc(mtm), init] });
            if let Some(t) = &guard.0 {
                if !t.claim() {
                    return;
                }
                rikka_session::set_remote_drag_active(true);
            }
            let session = view.beginDraggingSessionWithItems_event_source(
                &NSArray::from_retained_slice(&items),
                &event,
                ProtocolObject::from_ref(&**source),
            );
            if let Some(window) = view.window() {
                let ticket = guard.0.take();
                if ticket.is_some() || helper.is_some() {
                    track_remote(
                        mtm,
                        window,
                        ticket,
                        session.draggingSequenceNumber(),
                        helper,
                    );
                }
            } else {
                rikka_session::set_remote_drag_active(false);
                if let Some(w) = helper {
                    w.orderOut(None);
                }
            }
        });
    }
}

#[cfg(windows)]
mod shell;
#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        Win32::{
            System::{
                Com::IDataObject,
                Ole::{DROPEFFECT_COPY, IDropSource, OleInitialize, OleUninitialize},
            },
            UI::Shell::*,
        },
        core::{HSTRING, Result},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            // SAFETY: Balances the successful `OleInitialize(None)` call on this STA thread.
            unsafe { OleUninitialize() }
        }
    }
    struct Ids(Vec<*const Common::ITEMIDLIST>);
    impl Drop for Ids {
        fn drop(&mut self) {
            for &id in &self.0 {
                // SAFETY: Each PIDL in `self.0` was allocated by `SHParseDisplayName`
                // and is freed exactly once here.
                unsafe { ILFree(Some(id)) }
            }
        }
    }
    use windows::Win32::{
        Foundation::*,
        System::{Ole::IDropSource_Impl, SystemServices::MODIFIERKEYS_FLAGS},
    };
    #[windows::core::implement(IDropSource)]
    struct Remote(DragTicket);
    impl IDropSource_Impl for Remote_Impl {
        fn QueryContinueDrag(
            &self,
            escape: windows_core::BOOL,
            _: MODIFIERKEYS_FLAGS,
        ) -> windows_core::HRESULT {
            if escape.as_bool() {
                self.0.cancel();
            }
            match self.0.state() {
                DragState::Cancelled => DRAGDROP_S_CANCEL,
                DragState::Held => S_OK,
                DragState::Released => DRAGDROP_S_DROP,
            }
        }
        fn GiveFeedback(
            &self,
            _: windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows_core::HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    #[windows::core::implement(IDropSource)]
    struct AsyncLeftButton;
    impl IDropSource_Impl for AsyncLeftButton_Impl {
        fn QueryContinueDrag(
            &self,
            escape: windows_core::BOOL,
            _: MODIFIERKEYS_FLAGS,
        ) -> windows_core::HRESULT {
            if escape.as_bool() {
                return DRAGDROP_S_CANCEL;
            }
            // Check our low-level hook's hardware left-button state first: on
            // Windows, swallowing WM_LBUTTONDOWN inside WH_MOUSE_LL prevents
            // GetAsyncKeyState(VK_LBUTTON) from setting the pressed bit.
            if super::is_left_button_held() {
                S_OK
            } else {
                DRAGDROP_S_DROP
            }
        }
        fn GiveFeedback(
            &self,
            _: windows::Win32::System::Ole::DROPEFFECT,
        ) -> windows_core::HRESULT {
            DRAGDROP_S_USEDEFAULTCURSORS
        }
    }
    struct ForegroundAttach {
        cur: u32,
        fg: u32,
    }
    impl ForegroundAttach {
        unsafe fn acquire() -> Option<Self> {
            use windows::Win32::{
                System::Threading::{AttachThreadInput, GetCurrentThreadId},
                UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId},
            };
            // SAFETY: `GetForegroundWindow` is a stateless Win32 query.
            let fg_hwnd = unsafe { GetForegroundWindow() };
            if fg_hwnd.is_invalid() {
                return None;
            }
            // SAFETY: `fg_hwnd` is non-null; `GetWindowThreadProcessId` validates the handle.
            let fg = unsafe { GetWindowThreadProcessId(fg_hwnd, None) };
            // SAFETY: `GetCurrentThreadId` is a stateless Win32 query.
            let cur = unsafe { GetCurrentThreadId() };
            if fg == 0 || fg == cur {
                return None;
            }
            // SAFETY: `cur` and `fg` are distinct valid thread IDs; `Drop` detaches on exit.
            if unsafe { AttachThreadInput(cur, fg, true) }.as_bool() {
                Some(Self { cur, fg })
            } else {
                None
            }
        }
    }
    impl Drop for ForegroundAttach {
        fn drop(&mut self) {
            use windows::Win32::System::Threading::AttachThreadInput;
            // SAFETY: Detaches the thread input pair attached in `acquire`.
            unsafe {
                let _ = AttachThreadInput(self.cur, self.fg, false);
            }
        }
    }
    pub(super) fn begin(paths: &[PathBuf], ticket: Option<DragTicket>) -> Result<()> {
        // SAFETY: Initializes and tears down OLE on this dedicated STA thread;
        // RAII guards keep every PIDL and the data object alive until
        // `SHDoDragDrop` finishes or cancels.
        unsafe {
            OleInitialize(None)?;
            let _apt = Apartment;
            let _attach = ForegroundAttach::acquire();
            let mut ids = Ids(Vec::new());
            for path in paths {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut id, 0, None)?;
                ids.0.push(id);
            }
            let object: IDataObject =
                if let Some(file) = ticket.as_ref().and_then(DragTicket::promise) {
                    super::shell::object(file.clone())?
                } else {
                    let array = SHCreateShellItemArrayFromIDLists(&ids.0)?;
                    array.BindToHandler(None, &BHID_DataObject)?
                };
            if let Some(ticket) = ticket {
                use windows::Win32::{
                    System::Threading::GetCurrentThreadId,
                    UI::WindowsAndMessaging::{
                        GetCursorPos, PostThreadMessageW, WM_LBUTTONUP, WM_MOUSEMOVE,
                    },
                };
                if !ticket.claim() {
                    return Ok(());
                }
                let source: IDropSource = Remote(ticket.clone()).into();
                let thread = GetCurrentThreadId();
                let wake = ticket.clone();
                // No physical button transition occurs on this machine. Wake
                // only this worker thread (no HWND or global input). A button
                // transition makes OLE query the source even at rest.
                let (done, rx) = std::sync::mpsc::channel::<()>();
                std::thread::spawn(move || {
                    let mut nudged = false;
                    while matches!(
                        rx.recv_timeout(std::time::Duration::from_millis(8)),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    ) {
                        if !nudged {
                            nudged = true;
                            let mut p = POINT::default();
                            let _ = GetCursorPos(&mut p);
                            let _ = PostThreadMessageW(
                                thread,
                                WM_MOUSEMOVE,
                                WPARAM(1),
                                LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize),
                            );
                        }
                        if wake.state() != DragState::Held {
                            let mut p = POINT::default();
                            let _ = GetCursorPos(&mut p);
                            let _ = PostThreadMessageW(
                                thread,
                                WM_LBUTTONUP,
                                WPARAM(0),
                                LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize),
                            );
                        }
                    }
                });
                let result = SHDoDragDrop(None, &object, &source, DROPEFFECT_COPY);
                drop(done);
                let effect = result?;
                tracing::info!(
                    effect = effect.0,
                    "Windows remote continuous SHDoDragDrop completed"
                );
                if effect != DROPEFFECT_COPY {
                    ticket.cancel();
                }
            } else if super::is_left_button_held() {
                use windows::Win32::{
                    System::Threading::GetCurrentThreadId,
                    UI::WindowsAndMessaging::{
                        GetCursorPos, PostThreadMessageW, WM_LBUTTONUP, WM_MOUSEMOVE,
                    },
                };
                let source: IDropSource = AsyncLeftButton.into();
                let thread = GetCurrentThreadId();
                let (done, rx) = std::sync::mpsc::channel::<()>();
                std::thread::spawn(move || {
                    let mut nudged = false;
                    while matches!(
                        rx.recv_timeout(std::time::Duration::from_millis(8)),
                        Err(std::sync::mpsc::RecvTimeoutError::Timeout)
                    ) {
                        if !nudged {
                            nudged = true;
                            let mut p = POINT::default();
                            let _ = GetCursorPos(&mut p);
                            let _ = PostThreadMessageW(
                                thread,
                                WM_MOUSEMOVE,
                                WPARAM(1),
                                LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize),
                            );
                        }
                        if !super::is_left_button_held() {
                            let mut p = POINT::default();
                            let _ = GetCursorPos(&mut p);
                            let _ = PostThreadMessageW(
                                thread,
                                WM_LBUTTONUP,
                                WPARAM(0),
                                LPARAM(((p.y as u16 as isize) << 16) | p.x as u16 as isize),
                            );
                        }
                    }
                });
                let result = SHDoDragDrop(None, &object, &source, DROPEFFECT_COPY);
                drop(done);
                let effect = result?;
                tracing::info!(effect = effect.0, "Windows handoff SHDoDragDrop completed");
            }
            Ok(())
        }
    }
}
