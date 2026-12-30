//! A file promise is a pasteboard writer, not a URL to an empty placeholder.
use objc2::{
    AnyThread, DefinedClass, define_class, msg_send, rc::Retained, runtime::ProtocolObject,
};
use objc2_app_kit::{NSDraggingItem, NSFilePromiseProvider, NSFilePromiseProviderDelegate};
use objc2_foundation::{NSError, NSObject, NSObjectProtocol, NSOperationQueue, NSString, NSURL};
use rikka_session::FilePromise;

define_class!(
    #[unsafe(super(NSObject))]
    #[name = "RikkaFileWriter"]
    #[ivars=FilePromise]
    struct Writer;
    unsafe impl NSObjectProtocol for Writer {}
    unsafe impl NSFilePromiseProviderDelegate for Writer {
        #[unsafe(method_id(filePromiseProvider:fileNameForType:))]
        fn name(&self, _provider: &NSFilePromiseProvider, _kind: &NSString) -> Retained<NSString> {
            NSString::from_str(self.ivars().name())
        }
        #[unsafe(method_id(operationQueueForFilePromiseProvider:))]
        fn queue(&self, _provider: &NSFilePromiseProvider) -> Retained<NSOperationQueue> {
            NSOperationQueue::new()
        }
        #[unsafe(method(filePromiseProvider:writePromiseToURL:completionHandler:))]
        fn write(
            &self,
            _provider: &NSFilePromiseProvider,
            url: &NSURL,
            completion: &block2::DynBlock<dyn Fn(*mut NSError)>,
        ) {
            let success = url.isFileURL() && url.path().is_some_and(|path| {
                match self
                    .ivars()
                    .write_to(std::path::Path::new(&path.to_string()))
                {
                    Ok(()) => true,
                    Err(err) => {
                        tracing::warn!(error = %err, "macOS NSFilePromiseProvider write_to failed");
                        false
                    }
                }
            });
            if success {
                completion.call((std::ptr::null_mut(),));
            } else {
                // SAFETY: `userInfo` is `None`, so no untrusted Objective-C
                // dictionary values are passed to `NSError`.
                let error = unsafe {
                    NSError::errorWithDomain_code_userInfo(
                        &NSString::from_str("dev.rikka.transfer"),
                        1,
                        None,
                    )
                };
                completion.call((Retained::as_ptr(&error).cast_mut(),));
            }
        }
    }
);

pub(super) fn uti_for_filename(name: &str) -> &'static str {
    let ext = std::path::Path::new(name)
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    match ext.as_deref() {
        Some("png") => "public.png",
        Some("jpg" | "jpeg") => "public.jpeg",
        Some("gif") => "com.compuserve.gif",
        Some("webp") => "org.webmproject.webp",
        Some("heic" | "heif") => "public.heic",
        Some("svg") => "public.svg-image",
        Some("pdf") => "com.adobe.pdf",
        Some("txt" | "log" | "md" | "csv") => "public.plain-text",
        Some("json") => "public.json",
        Some("zip") => "public.zip-archive",
        Some("mp4") => "public.mpeg-4",
        Some("mov") => "com.apple.quicktime-movie",
        Some("mp3") => "public.mp3",
        Some("wav") => "com.microsoft.waveform-audio",
        _ => "public.data",
    }
}

pub(super) fn item(file: &FilePromise) -> Retained<NSDraggingItem> {
    let writer = Writer::alloc().set_ivars(file.clone());
    // SAFETY: `writer` has initialized ivars and `NSObject`'s `-init` returns a
    // retained `Writer` instance.
    let writer: Retained<Writer> = unsafe { msg_send![super(writer), init] };
    let uti = uti_for_filename(file.name());
    let provider = NSFilePromiseProvider::initWithFileType_delegate(
        NSFilePromiseProvider::alloc(),
        &NSString::from_str(uti),
        ProtocolObject::from_ref(&*writer),
    );
    // SAFETY: `NSFilePromiseProvider::delegate` is weak, so storing `writer`
    // in `userInfo` retains the delegate for the provider's lifetime.
    unsafe {
        provider.setUserInfo(Some(&writer));
    }
    NSDraggingItem::initWithPasteboardWriter(
        NSDraggingItem::alloc(),
        ProtocolObject::from_ref(&*provider),
    )
}
