//! Cross-device desktop wallpaper thumbnail sync over authenticated QUIC uni-streams.
//!
//! Reads local wallpaper image files directly (zero screen-recording permission),
//! center-crops each thumbnail to its display's aspect ratio, encodes compact JPEG
//! bytes (~8-20 KiB per display), caches them on disk so `Snapshot` stays lightweight
//! (`PathBuf`), and syncs them to paired peers at lowest stream priority (`-20`).
use super::*;
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use serde::{Deserialize, Serialize};
use std::io::Cursor;
use std::path::{Path, PathBuf};

// PROTOCOL COMPATIBILITY IRON LAW:
// `TAG = 0xfb` MUST only be sent after the peer advertises `Layout.wallpapers == true`.
// Sending an unnegotiated tag to an older build (<= v1.5.0-beta.2) breaks Layout JSON
// parsing and triggers an infinite disconnect/reconnect loop.
pub(super) const TAG: u8 = 0xfb;
/// Up to 8 displays * ~48 KiB JPEG + JSON framing overhead.
pub(super) const MAX_WIRE_BYTES: usize = 512 * 1024;
const MAX_DISPLAYS: usize = 8;
const MAX_THUMB_BYTES: usize = 48 * 1024;
const MAX_EDGE_PX: u32 = 360;
const WRITE_TTL: Duration = Duration::from_secs(4);

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub(super) struct Message {
    /// `display_id -> JPEG bytes` (base64-encoded via serde helper or raw vec).
    /// Using base64 keeps JSON wire payload 3x smaller than a JSON integer array.
    #[serde(default)]
    pub displays: BTreeMap<String, String>,
}

#[derive(Default)]
pub(super) struct WallpaperState {
    /// Last reported raw source paths (`display_id -> wallpaper file path`).
    local_sources: BTreeMap<String, PathBuf>,
    /// Encoded JPEG bytes ready to send to newly connected peers.
    local_wire: BTreeMap<String, Vec<u8>>,
    /// Local cached thumbnail paths shown in `Snapshot::local_wallpapers`.
    pub(super) local_paths: BTreeMap<String, PathBuf>,
    /// Peer cached thumbnail paths shown in `Snapshot::peer_wallpapers`.
    pub(super) peer_paths: BTreeMap<Id, BTreeMap<String, PathBuf>>,
    /// Content hash of `local_wire` last sent to each connected peer `(gen, hash)`.
    sent: BTreeMap<Id, (u64, u64)>,
    in_flight: bool,
    pending_refresh: bool,
}

fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

fn wire_hash(map: &BTreeMap<String, Vec<u8>>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for (k, v) in map {
        h ^= fnv1a_64(k.as_bytes());
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
        h ^= fnv1a_64(v);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn sanitize_key(raw: &str) -> String {
    let cleaned: String = raw
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .take(24)
        .collect();
    if cleaned.is_empty() {
        format!("{:08x}", fnv1a_64(raw.as_bytes()) as u32)
    } else {
        cleaned
    }
}

fn is_valid_image_bytes(bytes: &[u8]) -> bool {
    !bytes.is_empty()
        && bytes.len() <= MAX_THUMB_BYTES
        && (bytes.starts_with(&[0xff, 0xd8, 0xff]) || bytes.starts_with(b"\x89PNG\r\n\x1a\n"))
}

fn cache_thumbnail(scope: &str, display_id: &str, bytes: &[u8]) -> Option<PathBuf> {
    if !is_valid_image_bytes(bytes) {
        return None;
    }
    let dir = std::env::temp_dir().join("rikka-wallpapers");
    let _ = std::fs::create_dir_all(&dir);
    let safe_scope = sanitize_key(scope);
    let safe_disp = sanitize_key(display_id);
    let disp_hash = fnv1a_64(display_id.as_bytes()) as u32;
    let content_hash = fnv1a_64(bytes);
    let ext = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "png"
    } else {
        "jpg"
    };
    let prefix = format!("{safe_scope}-{safe_disp}-{disp_hash:08x}-");
    let filename = format!("{prefix}{content_hash:016x}.{ext}");
    let path = dir.join(&filename);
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

fn decode_wallpaper_file(path: &Path) -> Option<image::DynamicImage> {
    if !path.is_file() {
        return None;
    }
    // Skip absurdly large non-image files (e.g. multi-hundred-MB dynamic video bundles).
    let meta = std::fs::metadata(path).ok()?;
    if meta.len() == 0 || meta.len() > 64 * 1024 * 1024 {
        return None;
    }
    if let Ok(reader) = image::ImageReader::open(path)
        && let Ok(guessed) = reader.with_guessed_format()
        && let Ok(img) = guessed.decode()
    {
        return Some(img);
    }
    #[cfg(target_os = "macos")]
    {
        // macOS built-in dynamic wallpapers are commonly .heic / .heif; use Apple's
        // built-in out-of-process `sips` converter (zero extra permissions or crates).
        let tmp = tempfile::Builder::new()
            .prefix("rikka-wp-")
            .suffix(".jpg")
            .tempfile()
            .ok()?;
        let status = std::process::Command::new("/usr/bin/sips")
            .args([
                "-s",
                "format",
                "jpeg",
                "-s",
                "formatOptions",
                "80",
                "-Z",
                "480",
            ])
            .arg(path)
            .arg("--out")
            .arg(tmp.path())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .ok()?;
        if status.success()
            && let Ok(img) = image::open(tmp.path())
        {
            return Some(img);
        }
    }
    None
}

/// Center-crops `img` to match `(disp_w, disp_h)` aspect ratio, scales to fit
/// within `max_edge`, and encodes as compact JPEG bytes.
pub(crate) fn encode_thumbnail(
    img: &image::DynamicImage,
    disp_w: i32,
    disp_h: i32,
) -> Option<Vec<u8>> {
    let (iw, ih) = (img.width(), img.height());
    if iw == 0 || ih == 0 {
        return None;
    }
    let target_ratio = if disp_w > 0 && disp_h > 0 {
        (disp_w as f64 / disp_h as f64).clamp(0.35, 3.5)
    } else {
        iw as f64 / ih as f64
    };
    let src_ratio = iw as f64 / ih as f64;
    let cropped = if (src_ratio - target_ratio).abs() > 0.02 {
        if src_ratio > target_ratio {
            let new_w = ((ih as f64) * target_ratio).round().clamp(1.0, iw as f64) as u32;
            let x = (iw - new_w) / 2;
            img.crop_imm(x, 0, new_w, ih)
        } else {
            let new_h = ((iw as f64) / target_ratio).round().clamp(1.0, ih as f64) as u32;
            let y = (ih - new_h) / 2;
            img.crop_imm(0, y, iw, new_h)
        }
    } else {
        img.clone()
    };

    for (edge, quality) in [(MAX_EDGE_PX, 78u8), (280, 65), (220, 55)] {
        let resized = cropped.resize(edge, edge, FilterType::Triangle).to_rgb8();
        let mut buf = Cursor::new(Vec::new());
        let mut enc = JpegEncoder::new_with_quality(&mut buf, quality);
        if enc.encode_image(&resized).is_ok() {
            let bytes = buf.into_inner();
            if bytes.len() <= MAX_THUMB_BYTES {
                return Some(bytes);
            }
        }
    }
    None
}

fn build_local_thumbnails(
    sources: BTreeMap<String, (PathBuf, i32, i32)>,
) -> BTreeMap<String, Vec<u8>> {
    // Deduplicate decoding when multiple displays share the exact same wallpaper file.
    let mut decoded_cache: BTreeMap<PathBuf, Option<image::DynamicImage>> = BTreeMap::new();
    let mut out = BTreeMap::new();
    for (display_id, (path, w, h)) in sources.into_iter().take(MAX_DISPLAYS) {
        let img = decoded_cache
            .entry(path.clone())
            .or_insert_with(|| decode_wallpaper_file(&path));
        if let Some(img) = img.as_ref()
            && let Some(jpeg) = encode_thumbnail(img, w, h)
        {
            out.insert(display_id, jpeg);
        }
    }
    out
}

fn encode_wire_message(map: &BTreeMap<String, Vec<u8>>) -> Message {
    use base64::Engine as _;
    let mut displays = BTreeMap::new();
    for (id, bytes) in map.iter().take(MAX_DISPLAYS) {
        if is_valid_image_bytes(bytes) {
            displays.insert(
                id.clone(),
                base64::engine::general_purpose::STANDARD.encode(bytes),
            );
        }
    }
    Message { displays }
}

fn send(conn: quinn::Connection, msg: Message, tasks: &mut JoinSet<Event>) {
    tasks.spawn(async move {
        let write = async {
            let mut bytes = vec![TAG];
            bytes.extend(serde_json::to_vec(&msg)?);
            if bytes.len() > MAX_WIRE_BYTES {
                tracing::warn!(
                    bytes = bytes.len(),
                    limit = MAX_WIRE_BYTES,
                    "wallpaper thumbnail payload exceeded wire limit; skipping"
                );
                return Ok::<_, Error>(());
            }
            let mut stream = conn.open_uni().await?;
            // Lowest priority so wallpaper sync never competes with input, audio, or media.
            let _ = stream.set_priority(-20);
            stream.write_all(&bytes).await?;
            stream.finish()?;
            Ok::<_, Error>(())
        };
        if !matches!(timeout(WRITE_TTL, write).await, Ok(Ok(()))) {
            tracing::debug!("wallpaper thumbnail sync write failed");
        }
        Event::SceneWake
    });
}

impl Hub {
    pub(super) fn report_local_wallpapers(
        &mut self,
        sources: BTreeMap<String, PathBuf>,
        tasks: &mut JoinSet<Event>,
    ) {
        if sources == self.wallpapers.local_sources && !self.wallpapers.local_wire.is_empty() {
            return;
        }
        self.wallpapers.local_sources = sources;
        if self.wallpapers.in_flight {
            self.wallpapers.pending_refresh = true;
            return;
        }
        self.spawn_wallpaper_build(tasks);
    }

    fn spawn_wallpaper_build(&mut self, tasks: &mut JoinSet<Event>) {
        self.wallpapers.in_flight = true;
        self.wallpapers.pending_refresh = false;
        let dims: BTreeMap<String, (i32, i32)> = self
            .local_displays
            .iter()
            .map(|d| (d.id.clone(), (d.width, d.height)))
            .collect();
        let job: BTreeMap<String, (PathBuf, i32, i32)> = self
            .wallpapers
            .local_sources
            .iter()
            .map(|(id, path)| {
                let (w, h) = dims.get(id).copied().unwrap_or((1920, 1080));
                (id.clone(), (path.clone(), w, h))
            })
            .collect();
        tasks.spawn(async move {
            let built = tokio::task::spawn_blocking(move || build_local_thumbnails(job))
                .await
                .unwrap_or_default();
            Event::LocalWallpapers(built)
        });
    }

    pub(super) fn on_local_wallpapers(
        &mut self,
        thumbs: BTreeMap<String, Vec<u8>>,
        tasks: &mut JoinSet<Event>,
    ) {
        self.wallpapers.in_flight = false;
        let mut paths = BTreeMap::new();
        for (disp_id, bytes) in &thumbs {
            if let Some(p) = cache_thumbnail("local", disp_id, bytes) {
                paths.insert(disp_id.clone(), p);
            }
        }
        self.wallpapers.local_paths = paths;
        self.wallpapers.local_wire = thumbs;
        self.sync_wallpapers_to_peers(tasks);
        if self.wallpapers.pending_refresh {
            self.spawn_wallpaper_build(tasks);
        }
    }

    pub(super) fn sync_wallpapers_to_peers(&mut self, tasks: &mut JoinSet<Event>) {
        if self.wallpapers.local_wire.is_empty() {
            return;
        }
        let hash = wire_hash(&self.wallpapers.local_wire);
        let msg = encode_wire_message(&self.wallpapers.local_wire);
        for (id, a) in &self.live {
            if a.state != State::Connected || !a.wallpapers {
                continue;
            }
            if self.wallpapers.sent.get(id) == Some(&(a.generation, hash)) {
                continue;
            }
            self.wallpapers
                .sent
                .insert(id.clone(), (a.generation, hash));
            send(a.conn.clone(), msg.clone(), tasks);
        }
    }

    pub(super) fn on_peer_wallpapers(&mut self, peer_id: Id, msg: Message) {
        use base64::Engine as _;
        let mut paths = BTreeMap::new();
        for (disp_id, b64) in msg.displays.into_iter().take(MAX_DISPLAYS) {
            if disp_id.is_empty() || disp_id.len() > 128 {
                continue;
            }
            if let Ok(bytes) = base64::engine::general_purpose::STANDARD.decode(b64)
                && let Some(p) = cache_thumbnail(&peer_id, &disp_id, &bytes)
            {
                paths.insert(disp_id, p);
            }
        }
        if paths.is_empty() {
            self.wallpapers.peer_paths.remove(&peer_id);
        } else {
            self.wallpapers.peer_paths.insert(peer_id, paths);
        }
    }

    pub(super) fn forget_peer_wallpapers(&mut self, peer_id: &str) {
        self.wallpapers.peer_paths.remove(peer_id);
        self.wallpapers.sent.remove(peer_id);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{DynamicImage, Rgb, RgbImage};

    #[test]
    fn encode_thumbnail_center_crops_to_display_aspect_and_stays_compact() {
        let mut raw = RgbImage::new(800, 800);
        for (x, y, px) in raw.enumerate_pixels_mut() {
            *px = Rgb([(x % 256) as u8, (y % 256) as u8, 128]);
        }
        let img = DynamicImage::ImageRgb8(raw);
        let bytes = encode_thumbnail(&img, 1920, 1080).expect("jpeg bytes");
        assert!(bytes.starts_with(&[0xff, 0xd8, 0xff]));
        assert!(bytes.len() <= MAX_THUMB_BYTES);

        let decoded = image::load_from_memory(&bytes).expect("valid jpeg");
        let ratio = decoded.width() as f64 / decoded.height() as f64;
        assert!((ratio - 16.0 / 9.0).abs() < 0.08, "got ratio {ratio}");
    }

    #[test]
    fn wire_round_trip_caches_valid_peer_thumbnails() {
        let mut raw = RgbImage::new(160, 90);
        for px in raw.pixels_mut() {
            *px = Rgb([40, 100, 200]);
        }
        let jpeg = encode_thumbnail(&DynamicImage::ImageRgb8(raw), 1920, 1080).unwrap();
        let mut wire = BTreeMap::new();
        wire.insert("disp-1".into(), jpeg);
        let msg = encode_wire_message(&wire);
        let json = serde_json::to_vec(&msg).unwrap();
        assert!(json.len() < MAX_WIRE_BYTES);
        let decoded: Message = serde_json::from_slice(&json).unwrap();
        assert_eq!(decoded.displays.len(), 1);
    }
}
