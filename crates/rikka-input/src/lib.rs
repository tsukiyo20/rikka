//! Shared pointer wire protocol, edge-crossing state, and platform capture/injection.
pub mod config;
mod failure;
mod fullscreen;
mod keys;
pub mod protocol;
pub use failure::InputFailure;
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
#[cfg(any(windows, target_os = "macos"))]
mod capture;
pub mod routing;

#[cfg(any(test, windows, target_os = "macos"))]
mod inject;
