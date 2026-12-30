//! Best-effort OS "Now Playing" media metadata reader for Rikka Island.
//!
//! - Windows 10/11: Uses the public WinRT System Media Transport Controls
//!   (`GlobalSystemMediaTransportControlsSessionManager`) to read song/video
//!   title, artist, and thumbnail artwork bytes without extra permissions.
//! - macOS / Linux: Returns `None` without touching private frameworks or
//!   triggering Automation permission dialogs, letting the Island gracefully
//!   fall back to its audio-forwarding indicator.
use serde::{Deserialize, Serialize};

/// Maximum artwork payload synced over LAN (64 KiB) to keep control frames tiny.
pub const MAX_ARTWORK_BYTES: usize = 64 * 1024;
/// Maximum title/artist string length (UTF-8 chars) accepted from OS metadata.
pub const MAX_META_CHARS: usize = 160;

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct NowPlaying {
    pub title: String,
    #[serde(default)]
    pub artist: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artwork: Option<Vec<u8>>,
}

impl NowPlaying {
    /// Normalizes untrusted OS or peer metadata into bounded, display-ready form.
    pub fn sanitized(mut self) -> Option<Self> {
        self.title = truncate_clean(&self.title, MAX_META_CHARS);
        if self.title.is_empty() {
            return None;
        }
        self.artist = truncate_clean(&self.artist, MAX_META_CHARS);
        if self
            .artwork
            .as_ref()
            .is_some_and(|bytes| bytes.is_empty() || bytes.len() > MAX_ARTWORK_BYTES)
        {
            self.artwork = None;
        }
        Some(self)
    }
}

fn truncate_clean(raw: &str, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    trimmed
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(max_chars)
        .collect::<String>()
        .trim()
        .to_owned()
}

/// Reads the currently playing local media title, artist, and optional artwork.
/// Always returns `None` when nothing is playing or the OS does not expose metadata.
pub fn read_local_now_playing() -> Option<NowPlaying> {
    #[cfg(windows)]
    {
        win::read_now_playing()
    }
    #[cfg(not(windows))]
    {
        None
    }
}

/// Sends a best-effort Play/Pause toggle to the active local media session.
pub fn toggle_local_play_pause() -> bool {
    #[cfg(windows)]
    {
        win::toggle_play_pause()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win {
    use super::*;
    use windows::{
        Media::Control::{
            GlobalSystemMediaTransportControlsSessionManager,
            GlobalSystemMediaTransportControlsSessionPlaybackStatus,
        },
        Storage::Streams::{DataReader, IRandomAccessStreamReference},
    };

    pub(super) fn read_now_playing() -> Option<NowPlaying> {
        let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
            .ok()?
            .join()
            .ok()?;
        let session = manager.GetCurrentSession().ok()?;
        let playback = session.GetPlaybackInfo().ok()?;
        if playback.PlaybackStatus().ok()?
            != GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing
        {
            return None;
        }
        let props = session.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
        let title = props.Title().ok()?.to_string();
        let artist = props
            .Artist()
            .ok()
            .map(|s| s.to_string())
            .unwrap_or_default();
        let artwork = props
            .Thumbnail()
            .ok()
            .and_then(|thumb| read_thumbnail_bytes(&thumb));
        NowPlaying {
            title,
            artist,
            artwork,
        }
        .sanitized()
    }

    fn read_thumbnail_bytes(thumb: &IRandomAccessStreamReference) -> Option<Vec<u8>> {
        let stream = thumb.OpenReadAsync().ok()?.join().ok()?;
        let size = usize::try_from(stream.Size().ok()?).ok()?;
        if size == 0 || size > MAX_ARTWORK_BYTES {
            return None;
        }
        let reader = DataReader::CreateDataReader(&stream).ok()?;
        let loaded = reader.LoadAsync(size as u32).ok()?.join().ok()? as usize;
        if loaded == 0 || loaded > MAX_ARTWORK_BYTES {
            return None;
        }
        let mut buf = vec![0_u8; loaded];
        reader.ReadBytes(&mut buf).ok()?;
        Some(buf)
    }

    pub(super) fn toggle_play_pause() -> bool {
        let Ok(op) = GlobalSystemMediaTransportControlsSessionManager::RequestAsync() else {
            return false;
        };
        let Ok(manager) = op.join() else {
            return false;
        };
        let Ok(session) = manager.GetCurrentSession() else {
            return false;
        };
        session
            .TryTogglePlayPauseAsync()
            .ok()
            .and_then(|a| a.join().ok())
            .unwrap_or(false)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitized_trims_bounds_and_drops_oversized_artwork() {
        assert_eq!(
            NowPlaying {
                title: "   ".into(),
                artist: "Artist".into(),
                artwork: None,
            }
            .sanitized(),
            None
        );

        let cleaned = NowPlaying {
            title: "  Song\nTitle  ".into(),
            artist: "  Band  ".into(),
            artwork: Some(vec![1_u8; MAX_ARTWORK_BYTES + 1]),
        }
        .sanitized()
        .unwrap();
        assert_eq!(cleaned.title, "Song Title");
        assert_eq!(cleaned.artist, "Band");
        assert_eq!(cleaned.artwork, None);
    }
}
