//! Only reachable in the loopback test build from experiments/split.py.
use super::*;
use std::time::Duration;
fn enabled() -> bool {
    option_env!("RIKKA_P0").is_some()
        && option_env!("RIKKA_MAC_PROFILE") == Some("test")
        && std::env::var("P1_SMOKE").as_deref() == Ok("1")
}
pub(super) static RESTART: AtomicBool = AtomicBool::new(false);
pub(super) fn slow_ack() -> bool {
    enabled() && std::env::var_os("P3_SLOW_ACK").is_some()
}
pub(super) fn core() {
    if !enabled() {
        return;
    }
    thread::spawn(|| {
        use std::io::BufRead;
        for line in std::io::stdin().lock().lines().map_while(Result::ok) {
            match line.as_str() {
                "open" => shell::show(shell::Page::Open),
                "files" => shell::show(shell::Page::Files),
                "island" => shell::receive(shell::Action::Island),
                "windows" => dispatch2::DispatchQueue::main().exec_async(|| {
                    use objc2_app_kit::{NSApplication, NSApplicationActivationPolicy};
                    let app =
                        NSApplication::sharedApplication(objc2::MainThreadMarker::new().unwrap());
                    let count = app
                        .windows()
                        .iter()
                        .filter(|w| w.isVisible() && w.frame().size.width > 250.)
                        .count();
                    eprintln!(
                        "P2_WINDOWS {} {} {}",
                        UI_PID.load(Ordering::Acquire),
                        count,
                        app.activationPolicy() == NSApplicationActivationPolicy::Accessory
                    );
                }),
                "restart" => {
                    RESTART.store(true, Ordering::Release);
                    dispatch2::DispatchQueue::main().exec_async(open_or_log);
                }
                "change" => {
                    let c = CORE.get().unwrap();
                    let value = !c.snapshot().hide_offline;
                    c.send(rikka_session::Command::SetHideOffline(value));
                    for _ in 0..100 {
                        if c.snapshot().hide_offline == value {
                            eprintln!("P1_CHANGED {value}");
                            break;
                        }
                        thread::sleep(Duration::from_millis(10));
                    }
                }
                "status" => {
                    let s = CORE.get().unwrap().snapshot();
                    assert!(
                        s.ready
                            && s.discovery_running
                            && !s.service_stopped
                            && s.devices.is_empty()
                    );
                    eprintln!(
                        "P1_STATUS {} {} {}",
                        UI_PID.load(Ordering::Acquire),
                        s.hide_offline,
                        s.local_displays.len()
                    );
                }
                "quit" => quit(),
                _ => break,
            }
        }
    });
}
pub(super) fn ui() {
    if !enabled() {
        return;
    }
    thread::spawn(|| {
        let client = crate::CLIENT.get().unwrap();
        if std::env::var_os("P1_RESTART").is_some() {
            client.stop_before_restart().unwrap();
            eprintln!("P1_RESTART_READY");
            process::exit(0)
        }
        let value = !client.snapshot().hide_offline;
        client.send(rikka_session::Command::SetHideOffline(value));
        for _ in 0..100 {
            let s = client.snapshot();
            if s.ready && s.hide_offline == value && !s.local_displays.is_empty() {
                eprintln!("P1_CONNECTED {} {}", process::id(), value);
                break;
            }
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(if slow_ack() {
            Duration::from_millis(450)
        } else {
            Duration::from_secs(3)
        });
        dispatch2::DispatchQueue::main().exec_async(|| {
            let app = objc2_app_kit::NSApplication::sharedApplication(
                objc2::MainThreadMarker::new().unwrap(),
            );
            let win = app
                .windows()
                .iter()
                .find(|w| w.isVisible() && w.frame().size.width > 400.)
                .expect("main window");
            eprintln!("P1_CLOSE");
            win.performClose(None);
        });
    });
}

pub(super) fn login() -> bool {
    enabled() && std::env::var_os("P2_LOGIN").is_some()
}
