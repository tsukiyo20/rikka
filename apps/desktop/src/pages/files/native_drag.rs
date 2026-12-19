//! Only start from a local pan on a verified transfer. No clipboard writes
//! and no simulated clicks into whatever app happens to be frontmost.
use std::path::PathBuf;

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
        mac::begin(mtm, &paths);
    } else {
        dispatch2::DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = objc2::MainThreadMarker::new() {
                mac::begin(mtm, &paths);
            }
        });
    }
    #[cfg(windows)]
    {
        // Hand off the pointer capture held by the NSH source window.
        let _ = unsafe { windows::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture() };
        // OLE runs a nested message loop. Give it a dedicated STA so the
        // UI and input forwarding can keep running until mouse-up.
        std::thread::spawn(move || {
            if let Err(error) = win::begin(&paths) {
                eprintln!("Shell drag failed: {error}");
            }
        });
    }
}

#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use objc2::{
        AnyThread, MainThreadMarker, MainThreadOnly, define_class, msg_send, rc::Retained,
        runtime::ProtocolObject,
    };
    use objc2_app_kit::*;
    use objc2_foundation::{NSArray, NSObject, NSObjectProtocol, NSRect, NSSize, NSString, NSURL};

    define_class!(
        #[unsafe(super(NSObject))]
        #[thread_kind = MainThreadOnly]
        #[name = "OrvynDragSource"]
        struct Source;
        unsafe impl NSObjectProtocol for Source {}
        unsafe impl NSDraggingSource for Source {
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
        let Some(view) = event.window(mtm).and_then(|w| w.contentView()) else {
            return;
        };
        let mut point = view.convertPoint_fromView(event.locationInWindow(), None);
        point.x -= 16.;
        point.y -= 16.;
        let mut items = Vec::new();
        for path in paths {
            let Some(path) = path.to_str() else { return };
            let name = NSString::from_str(path);
            let url = NSURL::fileURLWithPath(&name);
            let item = NSDraggingItem::initWithPasteboardWriter(
                NSDraggingItem::alloc(),
                ProtocolObject::from_ref(&*url),
            );
            let icon = NSWorkspace::sharedWorkspace().iconForFile(&name);
            // NSImage is accepted as the dragging item's retained contents.
            unsafe {
                item.setDraggingFrame_contents(
                    NSRect::new(point, NSSize::new(32., 32.)),
                    Some(&icon),
                );
            }
            items.push(item);
        }
        thread_local! {static SOURCE: std::cell::OnceCell<Retained<Source>> = const { std::cell::OnceCell::new() };}
        SOURCE.with(|cell| {
            let source = cell.get_or_init(|| unsafe { msg_send![Source::alloc(mtm), init] });
            view.beginDraggingSessionWithItems_event_source(
                &NSArray::from_retained_slice(&items),
                &event,
                ProtocolObject::from_ref(&**source),
            );
        });
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        Win32::{
            System::{
                Com::IDataObject,
                Ole::{DROPEFFECT_COPY, IDropSource, OleInitialize, OleUninitialize},
            },
            UI::{
                Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON},
                Shell::*,
            },
        },
        core::{HSTRING, Result},
    };
    struct Apartment;
    impl Drop for Apartment {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    struct Ids(Vec<*const Common::ITEMIDLIST>);
    impl Drop for Ids {
        fn drop(&mut self) {
            for &id in &self.0 {
                unsafe { ILFree(Some(id)) }
            }
        }
    }
    pub(super) fn begin(paths: &[PathBuf]) -> Result<()> {
        // Initialize and tear down COM on this thread. Keep every PIDL and
        // the data object alive until the shell finishes or cancels the drag.
        unsafe {
            OleInitialize(None)?;
            let _apt = Apartment;
            let mut ids = Ids(Vec::new());
            for path in paths {
                let mut id = std::ptr::null_mut();
                SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut id, 0, None)?;
                ids.0.push(id);
            }
            let array = SHCreateShellItemArrayFromIDLists(&ids.0)?;
            let object: IDataObject = array.BindToHandler(None, &BHID_DataObject)?;
            if GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0 {
                SHDoDragDrop(None, &object, None::<&IDropSource>, DROPEFFECT_COPY)?;
            }
            Ok(())
        }
    }
}
