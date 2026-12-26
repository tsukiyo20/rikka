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

struct ProviderIvars {
    promise: ClipPromise,
    index: Cell<usize>,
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
        fn finished(&self, _pasteboard: &NSPasteboard) {
            self.ivars().promise.cancel();
        }
    }
);

impl LazyProvider {
    fn new(promise: ClipPromise, index: usize) -> Retained<Self> {
        let this = Self::alloc().set_ivars(ProviderIvars {
            promise,
            index: Cell::new(index),
        });
        unsafe { msg_send![super(this), init] }
    }
}

pub(super) fn install(promise: ClipPromise) -> Result<u64> {
    let count = promise.count();
    let pasteboard = NSPasteboard::generalPasteboard();
    pasteboard.clearContents();

    // SAFETY: `NSPasteboardTypeFileURL` is an immutable AppKit constant.
    let file_url_type = unsafe { NSPasteboardTypeFileURL };
    let types = NSArray::from_slice(&[file_url_type]);

    let mut items: Vec<Retained<NSPasteboardItem>> = Vec::with_capacity(count);
    for idx in 0..count {
        let item = NSPasteboardItem::new();
        let provider = LazyProvider::new(promise.clone(), idx);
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
    Ok(pasteboard.changeCount() as u64)
}
