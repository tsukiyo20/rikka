//! Platform power-management hooks: keep background LAN sessions responsive
//! across display sleep (without blocking idle system sleep) and trigger an
//! immediate LAN rescan when the machine wakes up.
use rikka_session::Client;

#[cfg(target_os = "macos")]
pub(crate) mod activity {
    use objc2::{
        rc::Retained,
        runtime::{NSObjectProtocol, ProtocolObject},
    };
    use objc2_foundation::{NSActivityOptions, NSProcessInfo, ns_string};
    use rikka_session::{FilePhase, Snapshot, State, SwitchStatus};

    pub struct Assertion(Retained<ProtocolObject<dyn NSObjectProtocol>>);

    impl Drop for Assertion {
        fn drop(&mut self) {
            // SAFETY: this token came from beginActivity and is ended once.
            unsafe { NSProcessInfo::processInfo().endActivity(&self.0) };
        }
    }

    pub fn needed(s: &Snapshot) -> bool {
        s.switch_status == SwitchStatus::Pending
            || s.transfers.values().any(|t| {
                matches!(
                    t.phase,
                    FilePhase::Preparing
                        | FilePhase::Sending
                        | FilePhase::Receiving
                        | FilePhase::Verifying
                )
            })
            || (!s.options.all_paused
                && !s.service_stopped
                && s.share_enabled
                && s.devices.iter().any(|d| d.state == State::Connected))
    }

    pub fn update(token: &mut Option<Assertion>, needed: bool) {
        if !needed {
            *token = None;
        } else if token.is_none() {
            *token = Some(Assertion(
                NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                    NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                    ns_string!("Keep Rikka input, display switching and transfers responsive"),
                ),
            ));
        }
    }

    #[test]
    fn release_idle_assertion_but_keep_active_work_responsive() {
        let mut s = Snapshot::default();
        assert!(!needed(&s));
        s.switch_status = SwitchStatus::Pending;
        assert!(needed(&s));
        s.switch_status = SwitchStatus::Idle;
        s.transfers.insert("peer".into(), Default::default());
        assert!(needed(&s));
        s.transfers.values_mut().next().unwrap().phase = FilePhase::Done;
        assert!(!needed(&s));
    }
}

#[cfg(target_os = "macos")]
pub fn init(client: &Client) {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        use block2::RcBlock;
        use objc2_app_kit::{
            NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification,
            NSWorkspaceWillSleepNotification,
        };
        use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, ns_string};
        use rikka_session::Command;
        use std::ptr::NonNull;

        let center = NSWorkspace::sharedWorkspace().notificationCenter();
        // SAFETY: notifications are delivered on the workspace notification center;
        // the cloned `Client` handle is `Send + Sync` and `Command::Scan` is non-blocking.
        for name in unsafe {
            [
                NSWorkspaceDidWakeNotification,
                NSWorkspaceScreensDidWakeNotification,
            ]
        } {
            let wake_client = client.clone();
            let block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
                tracing::info!("macOS workspace wake notification received; triggering LAN rescan");
                wake_client.send(Command::Scan);
            });
            let observer = unsafe {
                center.addObserverForName_object_queue_usingBlock(Some(name), None, None, &block)
            };
            std::mem::forget(observer);
        }
        let sleep_client = client.clone();
        let sleep_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            tracing::info!("macOS workspace will-sleep notification received; releasing focus");
            sleep_client.send(Command::ReleaseFocus);
        });
        let sleep_observer = unsafe {
            center.addObserverForName_object_queue_usingBlock(
                Some(NSWorkspaceWillSleepNotification),
                None,
                None,
                &sleep_block,
            )
        };
        std::mem::forget(sleep_observer);

        let lock_client = client.clone();
        let lock_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            tracing::info!("macOS screen-locked notification received");
            lock_client.send(Command::LocalScreenLocked);
        });
        let dist_center = NSDistributedNotificationCenter::defaultCenter();
        // SAFETY: `com.apple.screenIsLocked` is macOS's standard distributed lock notification.
        let lock_observer = unsafe {
            dist_center.addObserverForName_object_queue_usingBlock(
                Some(ns_string!("com.apple.screenIsLocked")),
                None,
                None,
                &lock_block,
            )
        };
        std::mem::forget(lock_observer);
        let unlock_client = client.clone();
        let unlock_block = RcBlock::new(move |_notif: NonNull<NSNotification>| {
            unlock_client.send(Command::LocalScreenUnlocked)
        });
        // SAFETY: the distributed center retains the observer for the process lifetime.
        let observer = unsafe {
            dist_center.addObserverForName_object_queue_usingBlock(
                Some(ns_string!("com.apple.screenIsUnlocked")),
                None,
                None,
                &unlock_block,
            )
        };
        std::mem::forget(observer);
    });
}

#[cfg(windows)]
pub fn init(client: &Client) {
    static INIT: std::sync::Once = std::sync::Once::new();
    let wake_client = client.clone();
    INIT.call_once(|| {
        static CLIENT: std::sync::OnceLock<Client> = std::sync::OnceLock::new();
        let _ = CLIENT.set(wake_client);
        std::thread::spawn(|| {
            use windows::Win32::{
                Foundation::{HWND, LPARAM, LRESULT, WPARAM},
                UI::WindowsAndMessaging::{
                    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG,
                    PBT_APMRESUMEAUTOMATIC, PBT_APMRESUMESUSPEND, PBT_APMSUSPEND, RegisterClassW,
                    TranslateMessage, WINDOW_EX_STYLE, WM_POWERBROADCAST, WM_WTSSESSION_CHANGE,
                    WNDCLASSW, WS_OVERLAPPED,
                },
            };
            use windows::core::w;
            use windows_sys::Win32::System::RemoteDesktop::{
                NOTIFY_FOR_THIS_SESSION, WTSRegisterSessionNotification,
            };
            const WTS_SESSION_LOCK: u32 = 0x7;
            const WTS_SESSION_UNLOCK: u32 = 0x8;

            unsafe extern "system" fn wnd_proc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if let Some(client) = CLIENT.get() {
                    match (msg, wparam.0 as u32) {
                        (WM_WTSSESSION_CHANGE, WTS_SESSION_LOCK) => {
                            tracing::info!("Windows WTS_SESSION_LOCK received");
                            client.send(rikka_session::Command::LocalScreenLocked);
                        }
                        (WM_WTSSESSION_CHANGE, WTS_SESSION_UNLOCK) => {
                            client.send(rikka_session::Command::LocalScreenUnlocked);
                        }
                        (WM_POWERBROADCAST, PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND) => {
                            tracing::info!(
                                event = wparam.0,
                                "Windows power resume broadcast received; triggering LAN rescan"
                            );
                            client.send(rikka_session::Command::Scan);
                        }
                        (WM_POWERBROADCAST, PBT_APMSUSPEND) => {
                            tracing::info!(
                                "Windows power suspend broadcast received; releasing focus"
                            );
                            client.send(rikka_session::Command::ReleaseFocus);
                        }
                        _ => {}
                    }
                }
                // SAFETY: default Win32 message processing for hidden power-listener window.
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }

            // SAFETY: top-level hidden window on its own dedicated thread to receive
            // WM_POWERBROADCAST on Modern Standby (S0ix) and S3 sleep resume.
            unsafe {
                let class = w!("RikkaPowerListener");
                let wc = WNDCLASSW {
                    lpfnWndProc: Some(wnd_proc),
                    lpszClassName: class,
                    ..Default::default()
                };
                RegisterClassW(&wc);
                let hwnd = match CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    class,
                    w!(""),
                    WS_OVERLAPPED,
                    0,
                    0,
                    0,
                    0,
                    None,
                    None,
                    None,
                    None,
                ) {
                    Ok(hwnd) => hwnd,
                    Err(err) => {
                        tracing::warn!(error = %err, "Windows power listener CreateWindowExW failed");
                        return;
                    }
                };
                if WTSRegisterSessionNotification(hwnd.0, NOTIFY_FOR_THIS_SESSION) == 0 {
                    let err = std::io::Error::last_os_error();
                    tracing::warn!(error = %err, "Windows WTSRegisterSessionNotification failed");
                }
                let mut msg = MSG::default();
                while GetMessageW(&raw mut msg, None, 0, 0).as_bool() {
                    let _ = TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
        });
    });
}

#[cfg(not(any(target_os = "macos", windows)))]
pub fn init(_client: &Client) {}
