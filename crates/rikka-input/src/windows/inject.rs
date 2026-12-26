//! Tagged SendInput mouse and keyboard events.
use super::*;

use crate::inject::{KeySink, MouseSink};
const PRESS: [(u32, i32); 5] = [
    (MOUSEEVENTF_LEFTDOWN, 0),
    (MOUSEEVENTF_RIGHTDOWN, 0),
    (MOUSEEVENTF_MIDDLEDOWN, 0),
    (MOUSEEVENTF_XDOWN, 1),
    (MOUSEEVENTF_XDOWN, 2),
];
const RELEASE: [(u32, i32); 5] = [
    (MOUSEEVENTF_LEFTUP, 0),
    (MOUSEEVENTF_RIGHTUP, 0),
    (MOUSEEVENTF_MIDDLEUP, 0),
    (MOUSEEVENTF_XUP, 1),
    (MOUSEEVENTF_XUP, 2),
];

const ERROR_ACCESS_DENIED: i32 = 5;

fn send(flags: u32, dx: i32, dy: i32, data: i32) -> Result<()> {
    if super::service::send_packet(crate::windows_ipc::HelperPacket::Mouse {
        flags,
        dx,
        dy,
        data,
    }) {
        return Ok(());
    }
    let input = INPUT {
        r#type: INPUT_MOUSE,
        Anonymous: INPUT_0 {
            mi: MOUSEINPUT {
                dx,
                dy,
                mouseData: data as u32,
                dwFlags: flags,
                time: 0,
                dwExtraInfo: INJECTED_TAG as usize,
            },
        },
    };
    // SAFETY: INPUT is initialized for INPUT_MOUSE and lives through this call.
    if unsafe { SendInput(1, &input, size_of::<INPUT>() as i32) } != 1 {
        let err = std::io::Error::last_os_error();
        if err.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
            // Transient UIPI / UAC / lock-screen secure desktop block: drop
            // this frame gracefully instead of tearing down the input session.
            return Ok(());
        }
        tracing::warn!(flags, error = %err, "Windows mouse SendInput failed");
        return Err("SendInput failed; sharing stopped".into());
    }
    Ok(())
}

struct Mouse {
    screen: Screen,
    game: bool,
    held: [bool; 5],
}

fn wake_display() {
    use windows_sys::Win32::System::Power::{ES_DISPLAY_REQUIRED, SetThreadExecutionState};
    let _ = super::service::send_packet(crate::windows_ipc::HelperPacket::WakeDisplay);
    // SAFETY: notifies Windows power management of remote user activity to wake the display.
    unsafe {
        SetThreadExecutionState(ES_DISPLAY_REQUIRED);
    }
}

impl MouseSink for Mouse {
    fn inject(&mut self, f: Frame) -> Result<()> {
        if f.kind == ENTER {
            self.game = false;
            wake_display();
        }
        if f.kind == GAME {
            self.game = f.value == 1;
        }
        let m = f.at.motion;
        if f.kind == REL_MOVE {
            return send(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_MOVE_NOCOALESCE,
                m.x as i32,
                m.y as i32,
                0,
            );
        }
        if !self.game {
            let scale = |v: i64, n: i32| ((2 * v + 1) * 32768 / i64::from(n)) as i32;
            send(
                MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE | MOUSEEVENTF_VIRTUALDESK,
                scale(m.x, self.screen.width),
                scale(m.y, self.screen.height),
                0,
            )?;
        }
        match f.kind {
            DOWN | UP => {
                let i = f.value as usize;
                let down = f.kind == DOWN;
                if self.held[i] == down {
                    return Err("unexpected button state".into());
                }
                let (flag, data) = if down { PRESS[i] } else { RELEASE[i] };
                send(flag, 0, 0, data)?;
                self.held[i] = down;
            }
            WHEEL => send(MOUSEEVENTF_WHEEL, 0, 0, f.value)?,
            HWHEEL => send(MOUSEEVENTF_HWHEEL, 0, 0, f.value)?,
            _ => {}
        }
        Ok(())
    }
    fn release_buttons(&mut self) {
        for (held, (flag, data)) in self.held.iter().zip(RELEASE) {
            if *held {
                let _ = send(flag, 0, 0, data);
            }
        }
        self.held = [false; 5];
    }
}
impl Drop for Mouse {
    fn drop(&mut self) {
        self.release_buttons();
    }
}

pub async fn run_inject(
    conn: &quinn::Connection,
    rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    let mouse = Mouse {
        screen,
        game: false,
        held: [false; 5],
    };
    crate::inject::run(
        conn,
        rx,
        screen,
        receiving,
        stop,
        mouse,
        Keyboard::default(),
    )
    .await
}

#[derive(Default)]
struct Keyboard(crate::keys::Held);
impl Keyboard {
    fn send(key: i32, down: bool) -> Result<()> {
        if key == crate::keys::FN {
            return Ok(());
        }
        let vk = crate::keys::windows_vk(key);
        let mut flags = if vk.is_some() { 0 } else { KEYEVENTF_SCANCODE };
        if key & 256 != 0 && key != 0x1fe {
            flags |= KEYEVENTF_EXTENDEDKEY;
        }
        if !down {
            flags |= KEYEVENTF_KEYUP;
        }
        let w_vk = vk.unwrap_or(0);
        let w_scan = if vk.is_some() { 0 } else { (key & 255) as u16 };
        if super::service::send_packet(crate::windows_ipc::HelperPacket::Keyboard {
            vk: w_vk,
            scan: w_scan,
            flags,
        }) {
            return Ok(());
        }
        let event = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: w_vk,
                    wScan: w_scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: INJECTED_TAG as usize,
                },
            },
        };
        // SAFETY: event contains the keyboard variant with the correct INPUT size.
        if unsafe { SendInput(1, &event, size_of::<INPUT>() as i32) } != 1 {
            let err = std::io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_ACCESS_DENIED) {
                return Ok(());
            }
            tracing::warn!(down, error = %err, "Windows keyboard SendInput failed");
            return Err("keyboard injection unavailable".into());
        }
        Ok(())
    }
}
impl KeySink for Keyboard {
    fn apply(&mut self, f: Frame) -> Result<()> {
        self.0.transition(f.kind, f.value, Self::send)
    }
    fn release(&mut self) -> Result<()> {
        self.0.release(Self::send)
    }
}
impl Drop for Keyboard {
    fn drop(&mut self) {
        let _ = self.release();
    }
}
