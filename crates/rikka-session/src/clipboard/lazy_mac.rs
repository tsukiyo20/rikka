//! macOS delayed-rendering pasteboard (`NSPasteboardItemDataProvider`).
//!
//! Registers `NSPasteboardTypeFileURL` (`public.file-url`) items backed by a
//! lazy data provider on `[NSPasteboard generalPasteboard]`. Finder right-click
//! "Paste Item" and `Cmd+V` light up immediately with zero bytes transferred;
//! file bytes are pulled only when macOS invokes `provideDataForType:`.

use super::ClipPromise;
use crate::Result;
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send,
    rc::Retained,
    runtime::{NSObject, NSObjectProtocol, ProtocolObject},
};
use objc2_app_kit::{
    NSPasteboard, NSPasteboardItem, NSPasteboardItemDataProvider, NSPasteboardType,
    NSPasteboardTypeFileURL,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use std::cell::Cell;
use std::sync::{
    Arc,
    atomic::{AtomicIsize, Ordering},
};

struct ProviderIvars {
    promise: ClipPromise,
    index: Cell<usize>,
    change_count: Arc<AtomicIsize>,
}

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "RikkaLazyFilePasteboardProvider"]
    #[ivars = ProviderIvars]
    struct LazyProvider;

    unsafe impl NSObjectProtocol for LazyProvider {}

    unsafe impl NSPasteboardItemDataProvider for LazyProvider {
        #[unsafe(method(pasteboard:item:provideDataForType:))]
        fn provide_data(
            &self,
            _pasteboard: Option<&NSPasteboard>,
            item: &NSPasteboardItem,
            r#type: &NSPasteboardType,
        ) {
            let ivars = self.ivars();
            let idx = ivars.index.get();
            if let Some(paths) = ivars.promise.materialize()
                && let Some(path) = paths.get(idx)
                && let Some(path_str) = path.to_str()
            {
                let ns_path = NSString::from_str(path_str);
                let url = NSURL::fileURLWithPath(&ns_path);
                let data = url.dataRepresentation();
                if !item.setData_forType(&data, r#type) {
                    tracing::warn!(index = idx, "NSPasteboardItem::setData_forType failed");
                }
            }
        }

        #[unsafe(method(pasteboardFinishedWithDataProvider:))]
        fn finished(&self, pasteboard: &NSPasteboard) {
            // Only cancel the shared promise when the user actually replaced
            // the pasteboard contents — NOT when AppKit finishes item 0 of a
            // multi-file paste or after a transient >2s fetch timeout.
            let expected = self.ivars().change_count.load(Ordering::Acquire);
            if expected != 0 && pasteboard.changeCount() != expected {
                self.ivars().promise.cancel();
            }
        }
    }
);

impl LazyProvider {
    fn new(promise: ClipPromise, index: usize, change_count: Arc<AtomicIsize>) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ProviderIvars {
            promise,
            index: Cell::new(index),
            change_count,
        });
        // SAFETY: `this` is freshly allocated with initialized ivars and
        // `NSObject`'s `-init` returns a retained instance of `Self`.
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn install(promise: ClipPromise) -> Result<u64> {
    objc2::rc::autoreleasepool(|_| {
        match objc2::exception::catch(std::panic::AssertUnwindSafe(|| install_inner(promise))) {
            Ok(res) => res,
            Err(exc) => {
                let detail = exc
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "unknown Objective-C exception".into());
                tracing::error!(
                    exception = %detail,
                    "caught Objective-C exception in macOS lazy clipboard install"
                );
                Err(format!("macOS lazy clipboard Objective-C exception: {detail}").into())
            }
        }
    })
}

fn install_inner(promise: ClipPromise) -> Result<u64> {
    let count = promise.count();
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();

    // SAFETY: `NSPasteboardTypeFileURL` is an immutable AppKit constant.
    let file_url_type = unsafe { NSPasteboardTypeFileURL };
    let types = NSArray::from_slice(&[file_url_type]);
    let change_count = Arc::new(AtomicIsize::new(0));

    let mut items: Vec<Retained<NSPasteboardItem>> = Vec::with_capacity(count);
    for idx in 0..count {
        let item = NSPasteboardItem::new();
        let provider = LazyProvider::new(promise.clone(), idx, change_count.clone());
        let proto = ProtocolObject::from_ref(&*provider);
        if !item.setDataProvider_forTypes(proto, &types) {
            tracing::warn!(
                index = idx,
                "NSPasteboardItem::setDataProvider_forTypes failed"
            );
        }
        items.push(item);
    }

    let writing: Vec<&ProtocolObject<dyn objc2_app_kit::NSPasteboardWriting>> = items
        .iter()
        .map(|it| ProtocolObject::from_ref(&**it))
        .collect();
    let array = NSArray::from_slice(&writing);
    if !pasteboard.writeObjects(&array) {
        return Err("NSPasteboard writeObjects failed for lazy file offer".into());
    }
    let cc = pasteboard.changeCount();
    change_count.store(cc, Ordering::Release);
    Ok(cc as u64)
}
