//! Shared Win32 bindings and virtual desktop geometry.
use crate::{
    Result,
    config::{INJECTED_TAG, ShareConfig, StopHandle},
    protocol::*,
};
use crate::{capture::Capture as WinCapture, routing::Routes};
use std::{
    cell::Cell,
    ptr::null_mut,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use tokio::sync::mpsc::Sender;
use windows_sys::Win32::{
    Foundation::{LPARAM, LRESULT, WPARAM},
    UI::{
        HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
        Input::KeyboardAndMouse::*,
        WindowsAndMessaging::*,
    },
};

pub fn preflight() -> Result<()> {
    // SAFETY: must run before any window is created so Windows accepts Per-Monitor-V2
    // DPI awareness and keeps WH_MOUSE_LL / GetSystemMetrics / SendInput in one coordinate space.
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    Ok(())
}

fn desktop_bounds() -> Result<rikka_core::topology::Rect> {
    // SAFETY: dimensions and origin of the same virtual desktop used by SendInput.
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        Ok(rikka_core::topology::Rect::new(
            GetSystemMetrics(SM_XVIRTUALSCREEN),
            GetSystemMetrics(SM_YVIRTUALSCREEN),
            GetSystemMetrics(SM_CXVIRTUALSCREEN),
            GetSystemMetrics(SM_CYVIRTUALSCREEN),
        ))
    }
}
pub fn screen() -> Result<Screen> {
    let b = desktop_bounds()?;
    Screen::decode(
        Screen {
            width: b.width,
            height: b.height,
        }
        .bytes(),
    )
}

mod capture;
mod capture_proxy;
pub mod capture_service;
pub(crate) mod cursor;
mod inject;
mod pipe_auth;
pub mod service;
pub use capture::run_capture;
pub use inject::run_inject;
