//! Cross-device Now Playing media metadata sync over authenticated QUIC uni-streams.
//!
//! Only active while LAN audio forwarding is sending to a peer (0 idle CPU/network).
//! Artwork bytes are cached to a bounded temp file per peer so `Snapshot` stays
//! lightweight (`Option<PathBuf>`) and NSH can render JPEG/PNG thumbnails directly.
use super::*;
use rikka_audio::NowPlaying;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

// PROTOCOL COMPATIBILITY IRON LAW:
// See `layout.rs::listen` for the full QUIC uni-stream TAG registry (0xf1..=0xfb).
// Optional media metadata must never tear down a QUIC session on parse error or version skew.
pub(super) const TAG: u8 = 0xf9;
// 256 KiB artwork serialized as a serde_json byte array takes up to ~1 MiB.
pub(super) const MAX_WIRE_BYTES: usize = 1024 * 1024;
const WRITE_TTL: Duration = Duration::from_secs(3);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PeerMedia {
    pub peer_id: Id,
    pub peer_name: String,
    pub title: String,
    pub artist: String,
    pub artwork_path: Option<PathBuf>,
}

#[derive(Debug, Serialize, Deserialize)]
pub(super) enum Message {
    Update(Option<NowPlaying>),
    TogglePlayPause,
}

#[derive(Default)]
pub(super) struct MediaState {
    local: Option<NowPlaying>,
    local_cached: Option<CachedPeerMedia>,
    poll_in_flight: bool,
    peers: BTreeMap<Id, CachedPeerMedia>,
}

#[derive(Clone, Debug)]
struct CachedPeerMedia {
    title: String,
    artist: String,
    artwork_path: Option<PathBuf>,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn cache_artwork(peer_id: &str, bytes: &[u8]) -> Option<PathBuf> {
    if bytes.is_empty() || bytes.len() > rikka_audio::media::MAX_ARTWORK_BYTES {
        return None;
    }
    let dir = std::env::temp_dir().join("rikka-media-art");
    let _ = std::fs::create_dir_all(&dir);
    let safe_peer: String = peer_id
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else {
        "jpg"
    };
    let hash = fnv1a_64(bytes);
    let filename = format!("{safe_peer}-{hash:016x}.{ext}");
    let path = dir.join(&filename);
    let prefix = format!("{safe_peer}-");
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let name = entry.file_name();
            if let Some(s) = name.to_str()
                && s.starts_with(&prefix)
                && s != filename
            {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
    if !path.exists() && std::fs::write(&path, bytes).is_err() {
        return None;
    }
    Some(path)
}

/// Removes orphaned cached media artwork files older than 24 hours.
pub(crate) fn prune_stale_artwork() {
    let dir = std::env::temp_dir().join("rikka-media-art");
    let Ok(entries) = std::fs::read_dir(&dir) else {
        return;
    };
    let now = std::time::SystemTime::now();
    let max_age = Duration::from_secs(24 * 60 * 60);
    for entry in entries.flatten() {
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        let Ok(modified) = meta.modified() else {
            continue;
        };
        if now.duration_since(modified).is_ok_and(|age| age >= max_age) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn send(conn: quinn::Connection, msg: Message, tasks: &mut JoinSet<Event>) {
    tasks.spawn(async move {
        let write = async {
            let mut bytes = vec![TAG];
            bytes.extend(serde_json::to_vec(&msg)?);
            if bytes.len() > MAX_WIRE_BYTES {
                // Fallback: strip artwork rather than silently dropping title/artist.
                if let Message::Update(Some(mut np)) = msg {
                    np.artwork = None;
                    bytes.truncate(1);
                    bytes.extend(serde_json::to_vec(&Message::Update(Some(np)))?);
                }
                if bytes.len() > MAX_WIRE_BYTES {
                    tracing::warn!(
                        bytes = bytes.len(),
                        limit = MAX_WIRE_BYTES,
                        "media metadata exceeded wire limit even without artwork"
                    );
                    return Ok::<_, Error>(());
                }
            }
            let mut stream = conn.open_uni().await?;
            // Keep album artwork sync below keyboard/control/clipboard streams (0 / -10).
            let _ = stream.set_priority(-15);
            stream.write_all(&bytes).await?;
            stream.finish()?;
            Ok::<_, Error>(())
        };
        if !matches!(timeout(WRITE_TTL, write).await, Ok(Ok(()))) {
            tracing::warn!("media metadata write failed");
        }
        Event::SceneWake
    });
}

impl Hub {
    /// Polls local OS Now Playing metadata on a blocking worker only while this
    /// machine is actively forwarding audio to at least one peer.
    pub(super) fn poll_local_media(&mut self, tasks: &mut JoinSet<Event>) {
        if self.audio.sending.is_empty() {
            self.media.local_cached = None;
            if self.media.local.take().is_some() {
                for a in self.live.values().filter(|a| a.state == State::Connected) {
                    send(a.conn.clone(), Message::Update(None), tasks);
                }
            }
            return;
        }
        if self.media.poll_in_flight {
            return;
        }
        self.media.poll_in_flight = true;
        tasks.spawn(async move {
            let now = tokio::task::spawn_blocking(rikka_audio::media::read_local_now_playing)
                .await
                .ok()
                .flatten();
            Event::LocalMedia(now)
        });
    }

    pub(super) fn on_local_media(&mut self, next: Option<NowPlaying>, tasks: &mut JoinSet<Event>) {
        self.media.poll_in_flight = false;
        let sanitized = next.and_then(NowPlaying::sanitized);
        if self.media.local == sanitized {
            return;
        }
        tracing::info!(
            has_media = sanitized.is_some(),
            has_artwork = sanitized.as_ref().is_some_and(|m| m.artwork.is_some()),
            peers = self.audio.sending.len(),
            "syncing local Now Playing metadata to audio peers"
        );
        self.media.local = sanitized.clone();
        self.media.local_cached = sanitized.as_ref().map(|clean| CachedPeerMedia {
            title: clean.title.clone(),
            artist: clean.artist.clone(),
            artwork_path: clean
                .artwork
                .as_deref()
                .and_then(|bytes| cache_artwork("local", bytes)),
        });
        for id in &self.audio.sending {
            if let Some(a) = self.live.get(id).filter(|a| a.state == State::Connected) {
                send(a.conn.clone(), Message::Update(sanitized.clone()), tasks);
            }
        }
    }

    pub(super) fn on_peer_media(&mut self, id: Id, msg: Message) {
        match msg {
            Message::Update(Some(raw)) => {
                if let Some(clean) = raw.sanitized() {
                    let artwork_path = clean
                        .artwork
                        .as_deref()
                        .and_then(|bytes| cache_artwork(&id, bytes));
                    self.media.peers.insert(
                        id,
                        CachedPeerMedia {
                            title: clean.title,
                            artist: clean.artist,
                            artwork_path,
                        },
                    );
                } else {
                    self.media.peers.remove(&id);
                }
            }
            Message::Update(None) => {
                self.media.peers.remove(&id);
            }
            Message::TogglePlayPause => {
                if self.audio.sending.contains(&id) {
                    tokio::task::spawn_blocking(rikka_audio::media::toggle_local_play_pause);
                }
            }
        }
    }

    pub(super) fn toggle_peer_media_play_pause(&mut self, id: &str, tasks: &mut JoinSet<Event>) {
        if id == "local" {
            tokio::task::spawn_blocking(rikka_audio::media::toggle_local_play_pause);
            return;
        }
        if let Some(a) = self.live.get(id).filter(|a| a.state == State::Connected) {
            send(a.conn.clone(), Message::TogglePlayPause, tasks);
        }
    }

    pub(super) fn clear_peer_media(&mut self, id: &str) {
        self.media.peers.remove(id);
    }

    /// Returns the most relevant active media metadata for either an
    /// audio-receiving peer or this machine while actively sending audio.
    pub(super) fn active_now_playing(&self) -> Option<PeerMedia> {
        for id in &self.audio.receiving {
            if let Some(cached) = self.media.peers.get(id) {
                let peer_name = self
                    .live
                    .get(id)
                    .map(|a| a.name.clone())
                    .or_else(|| self.vault.trusted.get(id).map(|t| t.name.clone()))
                    .unwrap_or_else(|| id.clone());
                return Some(PeerMedia {
                    peer_id: id.clone(),
                    peer_name,
                    title: cached.title.clone(),
                    artist: cached.artist.clone(),
                    artwork_path: cached.artwork_path.clone(),
                });
            }
        }
        if !self.audio.sending.is_empty()
            && let Some(cached) = &self.media.local_cached
        {
            let target_name = self
                .audio
                .sending
                .iter()
                .next()
                .and_then(|id| {
                    self.live
                        .get(id)
                        .map(|a| a.name.clone())
                        .or_else(|| self.vault.trusted.get(id).map(|t| t.name.clone()))
                })
                .unwrap_or_default();
            return Some(PeerMedia {
                peer_id: "local".into(),
                peer_name: target_name,
                title: cached.title.clone(),
                artist: cached.artist.clone(),
                artwork_path: cached.artwork_path.clone(),
            });
        }
        None
    }
}
