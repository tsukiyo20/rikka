use crate::{
    Result,
    config::{INJECTED_TAG, StopHandle},
    protocol::*,
};
use std::{
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};
use windows_sys::Win32::UI::{
    HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
    Input::KeyboardAndMouse::*,
    WindowsAndMessaging::{GetSystemMetrics, SM_CXSCREEN, SM_CYSCREEN},
};

pub fn screen() -> Result<Screen> {
    // SAFETY: called before querying physical primary monitor dimensions.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let screen = Screen {
            width: GetSystemMetrics(SM_CXSCREEN),
            height: GetSystemMetrics(SM_CYSCREEN),
        };
        Screen::decode(screen.bytes())
    }
}

const PRESS: [u32; 3] = [
    MOUSEEVENTF_LEFTDOWN,
    MOUSEEVENTF_RIGHTDOWN,
    MOUSEEVENTF_MIDDLEDOWN,
];
const RELEASE: [u32; 3] = [
    MOUSEEVENTF_LEFTUP,
    MOUSEEVENTF_RIGHTUP,
    MOUSEEVENTF_MIDDLEUP,
];

fn send(flags: u32, dx: i32, dy: i32, data: i32) -> Result<()> {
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
        return Err("SendInput failed; sharing stopped".into());
    }
    Ok(())
}

struct Mouse {
    screen: Screen,
    held: [bool; 3],
}

impl Mouse {
    fn inject(&mut self, f: Frame) -> Result<()> {
        let m = f.at.motion;
        let scale = |v: i64, n: i32| ((2 * v + 1) * 32768 / i64::from(n)) as i32;
        send(
            MOUSEEVENTF_MOVE | MOUSEEVENTF_ABSOLUTE,
            scale(m.x, self.screen.width),
            scale(m.y, self.screen.height),
            0,
        )?;
        match f.kind {
            DOWN | UP => {
                let i = f.value as usize;
                let down = f.kind == DOWN;
                if self.held[i] == down {
                    return Err("unexpected button state".into());
                }
                send(if down { PRESS[i] } else { RELEASE[i] }, 0, 0, 0)?;
                self.held[i] = down;
            }
            WHEEL => send(MOUSEEVENTF_WHEEL, 0, 0, f.value)?,
            _ => {}
        }
        Ok(())
    }
}

impl Drop for Mouse {
    fn drop(&mut self) {
        for (held, flag) in self.held.iter().zip(RELEASE) {
            if *held {
                let _ = send(flag, 0, 0, 0);
            }
        }
    }
}

pub async fn run_inject(
    conn: &quinn::Connection,
    mut rx: quinn::RecvStream,
    screen: Screen,
    receiving: Arc<AtomicBool>,
    stop: StopHandle,
) -> Result<()> {
    struct Reset(Arc<AtomicBool>);
    impl Drop for Reset {
        fn drop(&mut self) {
            self.0.store(false, Ordering::SeqCst);
        }
    }
    let _reset = Reset(receiving.clone());

    let mut mouse = Mouse {
        screen,
        held: [false; 3],
    };
    let mut gate = Gate::default();
    let mut tick = tokio::time::interval(Duration::from_millis(16));
    let mut bytes = [0; LEN];
    let mut used = 0;
    loop {
        let f = tokio::select! {
            biased;
            _ = stop.cancelled() => return Ok(()),
            _ = tick.tick() => {
                // SAFETY: only the local emergency key is queried.
                if unsafe { GetAsyncKeyState(VK_ESCAPE.into()) } < 0 {
                    return Ok(());
                }
                continue;
            }
            // read is cancellation safe; keep a partial frame across datagrams.
            n = rx.read(&mut bytes[used..]) => {
                let Some(n) = n? else { return Ok(()) };
                used += n;
                if used < LEN { continue }
                used = 0;
                Frame::parse(&bytes, screen, false)?
            }
            packet = conn.read_datagram() => Frame::parse(&packet?, screen, true)?
        };
        if f.kind == EXIT && mouse.held.contains(&true) {
            return Err("exit during drag".into());
        }
        gate.apply(f, |event| mouse.inject(event))?;
        receiving.store(gate.is_active(), Ordering::SeqCst);
    }
}
