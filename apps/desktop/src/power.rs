//! Platform power-management hooks: keep background LAN sessions responsive
//! across display sleep (without blocking idle system sleep) and trigger an
//! immediate LAN rescan when the machine wakes up.
use rikka_session::Client;

#[cfg(target_os = "macos")]
pub fn init(client: &Client) {
    static INIT: std::sync::Once = std::sync::Once::new();
    INIT.call_once(|| {
        use block2::RcBlock;
        use objc2_app_kit::{
            NSWorkspace, NSWorkspaceDidWakeNotification, NSWorkspaceScreensDidWakeNotification,
            NSWorkspaceWillSleepNotification,
        };
        use objc2_foundation::{NSActivityOptions, NSNotification, NSProcessInfo, ns_string};
        use rikka_session::Command;
        use std::ptr::NonNull;

        // Disable App Nap throttling while still allowing macOS idle system sleep.
        let process = NSProcessInfo::processInfo();
        let activity = process.beginActivityWithOptions_reason(
            NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
            ns_string!("Keep Rikka LAN input and clipboard sessions responsive"),
        );
        // Intentionally leaked for the lifetime of the process so App Nap stays off.
        std::mem::forget(activity);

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
                    TranslateMessage, WINDOW_EX_STYLE, WM_POWERBROADCAST, WNDCLASSW, WS_OVERLAPPED,
                },
            };
            use windows::core::w;

            unsafe extern "system" fn wnd_proc(
                hwnd: HWND,
                msg: u32,
                wparam: WPARAM,
                lparam: LPARAM,
            ) -> LRESULT {
                if msg == WM_POWERBROADCAST
                    && let Some(client) = CLIENT.get()
                {
                    match wparam.0 as u32 {
                        PBT_APMRESUMEAUTOMATIC | PBT_APMRESUMESUSPEND => {
                            tracing::info!(
                                event = wparam.0,
                                "Windows power resume broadcast received; triggering LAN rescan"
                            );
                            client.send(rikka_session::Command::Scan);
                        }
                        PBT_APMSUSPEND => {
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
                let Ok(hwnd) = CreateWindowExW(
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
                ) else {
                    return;
                };
                let _ = hwnd;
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
