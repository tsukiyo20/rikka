//! Shared pointer wire protocol, edge-crossing state, and platform capture/injection.
pub mod config;
mod failure;
mod fullscreen;
mod keys;
pub mod protocol;
pub use failure::InputFailure;
#[cfg(any(windows, target_os = "macos"))]
mod handoff;
pub mod session;
mod wake;
pub mod windows_ipc;

#[cfg(target_os = "macos")]
pub mod mac;
#[cfg(target_os = "macos")]
mod media;
#[cfg(windows)]
pub mod windows;

pub type Error = Box<dyn std::error::Error + Send + Sync>;
pub type Result<T> = std::result::Result<T, Error>;

pub use config::{Edge, INJECTED_TAG, ShareConfig, StopHandle};
pub use keys::{KeyRemap, RemapKey, SwitchChord};
pub use protocol::{DOWN, ENTER, EXIT, Frame, Gate, LEN, MOVE, REST, Screen, UP, WHEEL};
pub use session::{ShareEvent, run_bidirectional};

static PHYSICAL_LBUTTON_DOWN: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
static VERBOSE_DIAGNOSTICS: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);

/// Enable verbose input/cursor timing logs (automatically enabled on `-beta.`
/// builds and disabled on stable releases to keep production logs compact, or
/// toggled live from General → Diagnostics with zero overhead when off).
pub fn set_verbose_diagnostics(enabled: bool) {
    #[cfg(any(windows, target_os = "macos"))]
    handoff::configure(enabled);
    let prev = VERBOSE_DIAGNOSTICS.swap(enabled, std::sync::atomic::Ordering::Relaxed);
    if prev != enabled {
        tracing::info!(enabled, "verbose input diagnostics toggled");
    }
}

/// Returns whether verbose input/cursor tracing is currently enabled.
#[inline]
pub fn verbose_diagnostics() -> bool {
    VERBOSE_DIAGNOSTICS.load(std::sync::atomic::Ordering::Relaxed)
}

/// Records the true hardware left mouse button state observed by our low-level
/// input hook before any event suppression. On Windows, swallowing `WM_LBUTTONDOWN`
/// inside `WH_MOUSE_LL` prevents `GetAsyncKeyState(VK_LBUTTON)` from setting the
/// pressed bit, so continuous drag handoffs must consult this atomic state.
#[cfg(any(windows, target_os = "macos"))]
pub(crate) fn set_physical_left_button(down: bool) {
    PHYSICAL_LBUTTON_DOWN.store(down, std::sync::atomic::Ordering::Release);
}

/// Returns whether our low-level hook currently observes the physical left mouse
/// button held down.
pub fn physical_left_button_down() -> bool {
    PHYSICAL_LBUTTON_DOWN.load(std::sync::atomic::Ordering::Acquire)
}
#[cfg(any(windows, target_os = "macos"))]
mod capture;
pub mod routing;

#[cfg(any(test, windows, target_os = "macos"))]
mod inject;
