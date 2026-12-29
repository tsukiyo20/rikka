//! Wake the native hook loop on focus transitions, never on ordinary motion.
use std::sync::Mutex;

#[derive(Default)]
pub(crate) struct Wake(Mutex<Option<Box<dyn Fn() + Send>>>);

pub(crate) struct Registration<'a>(&'a Wake);

impl Wake {
    pub fn register(&self, f: impl Fn() + Send + 'static) -> Registration<'_> {
        *self.0.lock().unwrap() = Some(Box::new(f));
        Registration(self)
    }
    pub fn signal(&self) {
        if let Some(f) = self.0.lock().unwrap().as_ref() {
            f();
        }
    }
}
impl Drop for Registration<'_> {
    fn drop(&mut self) {
        self.0.0.lock().unwrap().take();
    }
}

#[cfg(target_os = "macos")]
pub(crate) mod mac {
    use core_foundation::{base::TCFType, runloop::*};

    // A signalled source remains pending even if the notification arrives
    // between checking focus and entering CFRunLoopRunInMode.
    pub struct Source(CFRunLoopSource, CFRunLoop);
    // SAFETY: this source has no context and only signals a thread-safe CF run loop.
    // Installation and removal occur on the owner thread, registration serializes signals.
    unsafe impl Send for Source {}
    impl Source {
        pub fn new(current: &CFRunLoop) -> Option<Self> {
            extern "C" fn perform(_: *const std::ffi::c_void) {
                #[cfg(test)]
                super::PERFORMED.set(Some(std::time::Instant::now()));
            }
            let mut ctx = CFRunLoopSourceContext {
                version: 0,
                info: std::ptr::null_mut(),
                retain: None,
                release: None,
                copyDescription: None,
                equal: None,
                hash: None,
                schedule: None,
                cancel: None,
                perform,
            };
            // SAFETY: CoreFoundation copies the context. No borrowed state is retained.
            unsafe {
                // Run focus changes before equal-mode, default-order sources.
                let raw = CFRunLoopSourceCreate(std::ptr::null(), -1, &mut ctx);
                if raw.is_null() {
                    return None;
                }
                let source = CFRunLoopSource::wrap_under_create_rule(raw);
                current.add_source(&source, kCFRunLoopDefaultMode);
                Some(Self(source, current.clone()))
            }
        }
        pub fn signal(&self) {
            // SAFETY: both objects are retained for the life of this registration.
            unsafe {
                CFRunLoopSourceSignal(self.0.as_concrete_TypeRef());
                CFRunLoopWakeUp(self.1.as_concrete_TypeRef());
            }
        }
    }
    impl Drop for Source {
        fn drop(&mut self) {
            self.1
                .remove_source(&self.0, unsafe { kCFRunLoopDefaultMode });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stop_signals_once_and_unregisters() {
        let stop = crate::StopHandle::new();
        let (tx, rx) = std::sync::mpsc::channel();
        let registration = stop.wake.register(move || tx.send(()).unwrap());
        stop.stop();
        stop.stop();
        assert_eq!(rx.try_iter().count(), 1);
        drop(registration);
        stop.wake.signal();
        assert!(rx.try_recv().is_err());
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn mac_loop_handles_a_signal_sent_before_it_sleeps() {
        use core_foundation::runloop::*;
        let wake = std::sync::Arc::new(Wake::default());
        let current = CFRunLoop::get_current();
        let source = mac::Source::new(&current).unwrap();
        let _registration = wake.register(move || source.signal());
        let sender = wake.clone();
        std::thread::spawn(move || sender.signal()).join().unwrap();
        let outcome = CFRunLoop::run_in_mode(
            unsafe { kCFRunLoopDefaultMode },
            std::time::Duration::from_secs(1),
            true,
        );
        assert_eq!(outcome, CFRunLoopRunResult::HandledSource);
    }

    #[cfg(windows)]
    #[test]
    fn windows_loop_handles_a_queued_handoff() {
        use windows_sys::Win32::{
            System::Threading::GetCurrentThreadId, UI::WindowsAndMessaging::*,
        };
        let mut msg = MSG::default();
        // SAFETY: create a queue on this test thread, then check only its own messages.
        unsafe {
            PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_NOREMOVE);
            let id = GetCurrentThreadId();
            let wake = Wake::default();
            let _registration = wake.register(move || {
                assert_ne!(PostThreadMessageW(id, WM_NULL, 0, 0), 0);
            });
            wake.signal();
            assert_ne!(
                PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, PM_REMOVE),
                0
            );
            assert_eq!(msg.message, WM_NULL);
        }
    }
}

#[cfg(all(test, target_os = "macos"))]
thread_local! {
    static PERFORMED: std::cell::Cell<Option<std::time::Instant>> = const { std::cell::Cell::new(None) };
}

#[cfg(all(test, target_os = "macos"))]
#[test]
#[ignore = "measures host scheduling latency, without posting mouse events"]
fn measure_mac_handoff_wake() {
    if std::env::var_os("RIKKA_WAKE_INTERACTIVE").is_some() {
        unsafe extern "C" {
            fn pthread_set_qos_class_self_np(class: u32, relative: i32) -> i32;
        }
        // SAFETY: macOS QOS_CLASS_USER_INTERACTIVE with no relative adjustment.
        // This opt-in probe only changes the disposable test thread.
        assert_eq!(unsafe { pthread_set_qos_class_self_np(0x21, 0) }, 0);
    }
    use core_foundation::runloop::*;
    use std::time::{Duration, Instant};
    let current = CFRunLoop::get_current();
    let source = mac::Source::new(&current).unwrap();
    let wake = std::sync::Arc::new(Wake::default());
    let _registration = wake.register(move || source.signal());
    let sender = wake.clone();
    let (ready, rx) = std::sync::mpsc::channel();
    let (tx, started) = std::sync::mpsc::channel();
    let thread = std::thread::spawn(move || {
        while rx.recv().is_ok() {
            std::thread::sleep(Duration::from_millis(2));
            let start = Instant::now();
            sender.signal();
            tx.send((start, Instant::now())).unwrap();
        }
    });
    let mut samples = vec![];
    for index in 0..500 {
        ready.send(()).unwrap();
        let result = CFRunLoop::run_in_mode(
            unsafe { kCFRunLoopDefaultMode },
            Duration::from_millis(500),
            true,
        );
        let now = Instant::now();
        assert_eq!(result, CFRunLoopRunResult::HandledSource);
        let performed = PERFORMED.take().expect("our source ran");
        let (sent, returned) = started.recv().unwrap();
        let total = now.duration_since(sent).as_micros();
        if total >= 1000 {
            eprintln!(
                "wake #{index} us from start: signal_return={} perform={} loop_return={total}",
                returned.duration_since(sent).as_micros(),
                performed.duration_since(sent).as_micros(),
            );
        }
        samples.push(total);
    }
    drop(ready);
    thread.join().unwrap();
    samples.sort_unstable();
    eprintln!(
        "500 wake samples in us: p50={} p95={} p99={} max={}",
        samples[249], samples[474], samples[494], samples[499]
    );
}
