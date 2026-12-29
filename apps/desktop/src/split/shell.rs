use super::{CORE, displays, open_or_log, quit};
use objc2::{
    MainThreadMarker, MainThreadOnly, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, ProtocolObject},
    sel,
};
use objc2_app_kit::{
    NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate, NSMenu, NSMenuItem,
    NSStatusBar,
};
use objc2_foundation::{NSLocale, NSNotification, NSObject, NSObjectProtocol, NSString, ns_string};

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "RikkaCoreDelegate"]
    struct Delegate;
    unsafe impl NSObjectProtocol for Delegate {}
    unsafe impl NSApplicationDelegate for Delegate {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn launched(&self, _note: &NSNotification) {
            displays::refresh(self.mtm());
            if !crate::dock::launched_at_login() || CORE.get().unwrap().snapshot().recovery {
                open_or_log()
            }
        }
        #[unsafe(method(applicationDidChangeScreenParameters:))]
        fn changed(&self, _note: &NSNotification) { displays::refresh(self.mtm()) }
        #[unsafe(method(application:shouldHandleReopen:))]
        fn reopen(&self, _app: &NSApplication, _visible: bool) -> bool {
            open_or_log();
            false
        }
        #[unsafe(method(applicationWillTerminate:))]
        fn terminating(&self, _note: &NSNotification){ quit() }
    }
    impl Delegate {
        #[unsafe(method(showUI:))]
        fn show(&self, _sender: &AnyObject){ open_or_log() }
        #[unsafe(method(exitCore:))]
        fn exit_core(&self, _sender: &AnyObject){ quit() }
    }
);

pub(super) fn run() {
    let mtm = MainThreadMarker::new().unwrap();
    let app = NSApplication::sharedApplication(mtm);
    app.setActivationPolicy(NSApplicationActivationPolicy::Accessory);
    let delegate: Retained<Delegate> = unsafe { msg_send![Delegate::alloc(mtm), init] };
    app.setDelegate(Some(ProtocolObject::from_ref(&*delegate)));
    let item = NSStatusBar::systemStatusBar().statusItemWithLength(-1.);
    #[allow(deprecated)]
    item.setTitle(Some(ns_string!("Rikka")));
    let menu = NSMenu::new(mtm);
    let locale = NSLocale::preferredLanguages()
        .firstObject()
        .and_then(|id| nsh_core::platform::Locale::parse(&id.to_string()))
        .unwrap_or(nsh_core::platform::Locale::EN_US);
    let t = crate::i18n::strings(crate::i18n::resolve(
        CORE.get().unwrap().snapshot().language,
        locale,
    ));
    for (title, action) in [(t.tray_open, sel!(showUI:)), (t.tray_quit, sel!(exitCore:))] {
        // Selectors are implemented above and the delegate outlives the menu.
        let entry = unsafe {
            NSMenuItem::initWithTitle_action_keyEquivalent(
                NSMenuItem::alloc(mtm),
                &NSString::from_str(title),
                Some(action),
                ns_string!(""),
            )
        };
        unsafe { entry.setTarget(Some(&delegate)) };
        menu.addItem(&entry);
    }
    item.setMenu(Some(&menu));
    app.run()
}
