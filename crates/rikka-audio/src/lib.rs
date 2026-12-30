//! Low-latency LAN audio capture, jitter buffering, resampling, and mixing for Rikka.
//!
//! Designed for zero-driver installation:
//! - Windows: native WASAPI Loopback via `cpal`.
//! - macOS 14.2+: native `CoreAudio Process Tap` (excluding Rikka itself).
//! - Transport: 5 ms 48 kHz stereo PCM16LE packets with DTX silence suppression
//!   over the existing encrypted QUIC datagram channel (codec byte reserved for Opus).

pub mod capture;
pub mod jitter;
pub mod media;
pub mod mixer;
pub mod playback;
pub mod protocol;

#[cfg(target_os = "macos")]
mod mac;
#[cfg(windows)]
mod windows;

pub use capture::FramePacker;
pub use jitter::JitterBuffer;
pub use media::NowPlaying;
pub use mixer::Mixer;
pub use playback::AudioPlayer;
pub use protocol::{
    AUDIO_MAGIC, AudioPacket, AudioPayload, CHANNELS, Codec, FRAME_SAMPLES, SAMPLE_RATE,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioError {
    UnsupportedPlatform,
    NoOutputDevice,
    PermissionDenied(String),
    Device(String),
}

impl std::fmt::Display for AudioError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::UnsupportedPlatform => {
                write!(
                    f,
                    "system audio capture is not supported on this OS version"
                )
            }
            Self::NoOutputDevice => write!(f, "no default audio output device found"),
            Self::PermissionDenied(msg) => write!(f, "audio capture permission denied: {msg}"),
            Self::Device(msg) => write!(f, "audio device error: {msg}"),
        }
    }
}

impl std::error::Error for AudioError {}

/// Returns true if zero-driver system audio capture is available on this OS.
pub fn capture_supported() -> bool {
    #[cfg(target_os = "macos")]
    {
        mac::is_supported()
    }
    #[cfg(windows)]
    {
        windows::is_supported()
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        false
    }
}

/// Platform-specific system audio capture handle. Dropping stops capture.
pub struct SystemAudioCapture {
    #[cfg(target_os = "macos")]
    _inner: mac::SystemAudioCapture,
    #[cfg(windows)]
    _inner: windows::SystemAudioCapture,
}

impl SystemAudioCapture {
    pub fn start(
        epoch: u16,
        codec: std::sync::Arc<std::sync::atomic::AtomicU8>,
        mute_local: bool,
        on_packet: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        #[cfg(target_os = "macos")]
        {
            Ok(Self {
                _inner: mac::SystemAudioCapture::start(epoch, codec, mute_local, on_packet)?,
            })
        }
        #[cfg(windows)]
        {
            Ok(Self {
                _inner: windows::SystemAudioCapture::start(epoch, codec, mute_local, on_packet)?,
            })
        }
        #[cfg(not(any(target_os = "macos", windows)))]
        {
            let _ = (epoch, codec, mute_local, on_packet);
            Err(AudioError::UnsupportedPlatform)
        }
    }
}
