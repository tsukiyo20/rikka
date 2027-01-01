//! Authenticated display announcements and the shared canvas/desktop coordinate system.
use super::*;
use rikka_core::topology::{Rect, Side, auto_place};
use rikka_input::routing::Routes;
use serde::{Deserialize, Serialize};

// PROTOCOL COMPATIBILITY IRON LAW (Mixed-Version Peer Safety):
// 1. Every new field added to `Layout` MUST carry `#[serde(default)]` and MUST NOT
//    change existing field types or serialized names.
// 2. NEVER send a new QUIC uni-stream binary TAG (0x80..=0xFF) to a peer until
//    that peer has advertised support via an opt-in `#[serde(default)]` capability
//    boolean in `Layout` (e.g. `wallpapers: true`, `remote_lock: Some(_)`).
//    Older builds fall through unknown tags to `Layout` JSON parsing and close the
//    entire QUIC session, causing an infinite disconnect/reconnect loop!
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub(super) struct Layout {
    #[serde(default)]
    pub lazy_files: bool,
    #[serde(default)]
    pub lazy_clip: bool,
    #[serde(default)]
    pub edge_drop: Option<bool>,
    #[serde(default)]
    pub continuous: bool,
    #[serde(default)]
    pub direct: bool,
    #[serde(default)]
    pub drag: bool,
    #[serde(default)]
    pub files: bool,
    #[serde(default)]
    pub ddc: switching::Signal,
    #[serde(default)]
    pub plan: PanelPlan,
    /// Computers the sender's user explicitly introduced to the receiver. They
    /// may pair without a confirmation code because a trusted peer vouched.
    #[serde(default)]
    pub introduced: BTreeSet<Id>,
    pub displays: Vec<DisplayInfo>,
    #[serde(default)]
    pub keyboard: bool,
    #[serde(default)]
    pub clipboard: u64,
    #[serde(default)]
    pub game: bool,
    #[serde(default)]
    pub blocks_input: bool,
    #[serde(default)]
    pub handoff: bool,
    #[serde(default)]
    pub extended_keys: bool,
    #[serde(default)]
    pub extended_mouse: bool,
    #[serde(default)]
    pub extended_gestures: bool,
    #[serde(default)]
    pub audio_want: bool,
    #[serde(default)]
    pub audio_allow: bool,
    #[serde(default)]
    pub audio_supported: bool,
    #[serde(default)]
    pub audio_opus: bool,
    #[serde(default)]
    pub audio_lossless: bool,
    #[serde(default)]
    pub audio_mode_rev: u64,
    #[serde(default)]
    pub audio_sink: Option<Id>,
    #[serde(default)]
    pub audio_sink_rev: u64,
    #[serde(default)]
    pub audio_routes: BTreeMap<Id, Id>,
    #[serde(default)]
    pub audio_routes_rev: u64,
    #[serde(default)]
    pub relay: bool,
    #[serde(default)]
    pub app_version: String,
    /// Placements the sender's user chose explicitly for its other computers,
    /// relative to the sender's own desktop. Lets a third computer reconstruct
    /// a consistent N-device arrangement without a second manual layout.
    #[serde(default)]
    pub neighbors: BTreeMap<Id, (i32, i32)>,
    /// Compatibility only. Never incremented for peers supporting explicit requests.
    #[serde(default)]
    pub lock_epoch: u64,
    #[serde(default)]
    // Absent on old builds. Only send the new stream type after negotiation.
    pub remote_lock: Option<bool>,
    #[serde(default)]
    /// True when the peer's foreground app matches a local Game Mode automation rule.
    pub auto_game: bool,
    #[serde(default)]
    /// Monotonic counter incremented when the sender wants this computer to
    /// briefly highlight its active cursor location (e.g. shortcut switch or Locate Cursor).
    pub locate_epoch: u64,
    #[serde(default)]
    pub key_remap_profiles: BTreeMap<String, KeyRemapProfile>,
    /// Advertises support for optional wallpaper thumbnail uni-streams (`wallpaper::TAG = 0xfb`).
    /// Absent (`false`) on v1.5.0-beta.2 and older; NEVER send `0xfb` unless `peer.wallpapers == true`.
    #[serde(default)]
    pub wallpapers: bool,
    pub enabled: bool,
}

impl Layout {
    pub(super) fn only_displays_changed(&self, previous: &Self) -> bool {
        let mut copy = self.clone();
        copy.displays.clone_from(&previous.displays);
        copy == *previous
    }
}

impl DisplayInfo {
    pub fn oriented_mm(&self) -> Option<(u16, u16)> {
        let (w, h) = self.probe.mm?;
        if !(30..=5000).contains(&w) || !(30..=5000).contains(&h) {
            return None;
        }
        Some(if (self.width < self.height) != (w < h) {
            (h, w)
        } else {
            (w, h)
        })
    }

    pub(super) fn resolve_name(&mut self) {
        if let Some(model) = &self.probe.model {
            self.name = model.clone();
        }
        if let Some(vendor) = &self.probe.vendor
            && !self.name.to_ascii_uppercase().starts_with(vendor)
            && self.name.len() + vendor.len() < 512
        {
            self.name = format!("{vendor} {}", self.name);
        }
    }

    pub fn rect(&self) -> Rect {
        Rect::new(self.x, self.y, self.width, self.height)
    }
}

pub fn bounds(list: &[DisplayInfo]) -> Option<Rect> {
    list.iter()
        .filter(|d| !d.hidden)
        .map(DisplayInfo::rect)
        .reduce(Rect::union)
}

impl Layout {
    pub fn valid(&self) -> bool {
        self.plan.valid()
            && self.ddc.valid(&self.plan)
            && valid_displays(&self.displays)
            && self.introduced.len() <= 32
            && self
                .introduced
                .iter()
                .all(|id| id.len() == 64 && id.bytes().all(|b| b.is_ascii_hexdigit()))
            && self.app_version.len() <= 32
            && !self.app_version.chars().any(char::is_control)
            && self.neighbors.len() <= 32
            && self.neighbors.iter().all(|(id, (x, y))| {
                !id.is_empty()
                    && id.len() <= 128
                    && !id.chars().any(char::is_control)
                    && x.unsigned_abs() <= 262144
                    && y.unsigned_abs() <= 262144
            })
    }
}

pub(super) fn valid_displays(displays: &[DisplayInfo]) -> bool {
    let mut ids = BTreeSet::new();
    displays.len() <= 32
        && displays.iter().all(|d| {
            d.probe
                .fingerprint
                .as_ref()
                .is_none_or(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
                && matches!(d.probe.rotation, None | Some(0 | 90 | 180 | 270))
                && !d.id.is_empty()
                && d.id.len() <= 256
                && ids.insert(&d.id)
                && d.name.len() <= 512
                && !d.name.chars().any(char::is_control)
                && (0.25..=10.).contains(&d.scale)
                && (-65536..=65536).contains(&d.x)
                && (-65536..=65536).contains(&d.y)
                && (32..=65536).contains(&d.width)
                && (32..=65536).contains(&d.height)
        })
        && displays
            .iter()
            .map(DisplayInfo::rect)
            .reduce(Rect::union)
            .is_none_or(|r| r.width <= 65536 && r.height <= 65536)
}

fn reanchor(
    here: &[DisplayInfo],
    there: &[DisplayInfo],
    local: Rect,
    remote: Rect,
    pos: (i32, i32),
) -> (i32, i32) {
    use rikka_core::topology::shared_seam;
    let (x, y) = pos;
    if !here.iter().chain(there).any(|d| d.hidden)
        || shared_seam(local, remote.translated(x, y), 0).is_some()
    {
        return pos;
    }
    let full = |ds: &[DisplayInfo], fallback: Rect| {
        ds.iter()
            .map(DisplayInfo::rect)
            .reduce(Rect::union)
            .unwrap_or(fallback)
    };
    let a = full(here, local).translated(0, 0);
    let b = full(there, remote).translated(x, y);
    let Some(old) = shared_seam(a, b, 0) else {
        return pos;
    };
    let next = match old.side {
        Side::Right => (local.width, y),
        Side::Left => (-remote.width, y),
        Side::Top => (x, -remote.height),
        Side::Bottom => (x, local.height),
    };
    if shared_seam(local, remote.translated(next.0, next.1), 0).is_some() {
        next
    } else {
        pos
    }
}

impl Snapshot {
    /// Shared with the workspace. Reserve explicit placements first, then place
    /// connected peers before offline placeholders.
    pub fn positions(&self) -> BTreeMap<Id, (i32, i32)> {
        let size = |ds: &[DisplayInfo]| bounds(ds).unwrap_or(Rect::new(0, 0, 1920, 1080));
        let raw = size(&self.local_displays);
        let local = raw.translated(0, 0);
        let mut occupied = if bounds(&self.local_displays).is_some() {
            vec![local]
        } else {
            vec![]
        };
        let mut result = BTreeMap::new();
        let mut peers: Vec<_> = self
            .devices
            .iter()
            .filter(|d| {
                d.trusted && !d.hidden && (!self.hide_offline || d.state == State::Connected)
            })
            .collect();
        // A computer positioned only through a sibling's announcement is placed
        // after the computers that can anchor it.
        let derivable =
            |d: &Device| d.pos.is_none() && self.neighbors.values().any(|m| m.contains_key(&d.id));
        peers.sort_by_key(|d| (d.state != State::Connected, d.pos.is_none(), derivable(d)));
        let mut anchors = BTreeSet::new();
        for d in peers {
            if !d.displays.is_empty() && d.displays.iter().all(|d| d.hidden) {
                result.insert(d.id.clone(), (0, 0));
                continue;
            }
            let r = size(&d.displays);
            if occupied.is_empty() {
                occupied.push(r.translated(0, 0));
                result.insert(d.id.clone(), (0, 0));
                continue;
            }
            let side = match d.edge {
                Edge::Left => Side::Left,
                Edge::Right => Side::Right,
                Edge::Top => Side::Top,
                Edge::Bottom => Side::Bottom,
            };
            // A previously touching pair can be separated by the width of
            // an excluded output. Re-anchor that seam without saving a new offset.
            let free =
                |&(x, y): &(i32, i32)| !occupied.iter().any(|o| r.translated(x, y).intersects(*o));
            let explicit = d
                .pos
                .map(|pos| reanchor(&self.local_displays, &d.displays, local, r, pos))
                .filter(free);
            // Never persisted: the user's own drag always wins over a sibling's hint.
            let hinted = || {
                if d.pos.is_some() {
                    return None;
                }
                anchors
                    .iter()
                    .find_map(|b: &Id| {
                        let (bx, by): (i32, i32) = *result.get(b)?;
                        let (cx, cy): (i32, i32) = *self.neighbors.get(b)?.get(&d.id)?;
                        Some((bx.checked_add(cx)?, by.checked_add(cy)?))
                    })
                    .filter(free)
            };
            let (x, y) = explicit
                .or_else(hinted)
                .unwrap_or_else(|| auto_place((r.width, r.height), side, local, &occupied));
            result.insert(d.id.clone(), (x, y));
            anchors.insert(d.id.clone());
            occupied.push(r.translated(x, y));
        }
        result
    }
    pub fn relaying_to(&self, peer: &Id) -> bool {
        self.relay.as_ref() == Some(peer)
            && !self.local_displays.is_empty()
            && self.local_displays.iter().all(|d| {
                d.hidden
                    && self
                        .panels
                        .values()
                        .any(|p| p.links.iter().any(|l| l.local == d.id && l.on_peer))
            })
            && self
                .panels
                .values()
                .flat_map(|p| &p.links)
                .all(|l| self.local_displays.iter().any(|d| d.id == l.local))
            && self
                .panels
                .get(peer)
                .is_some_and(|p| p.links.iter().any(|l| l.on_peer))
    }
    pub(super) fn routes(&self, d: &Device, pos: (i32, i32)) -> Option<Routes> {
        let l = bounds(&self.local_displays);
        let visible = bounds(&d.displays);
        if l.is_none() && (!self.relaying_to(&d.id) || visible.is_none()) {
            return None;
        }
        let all = d
            .displays
            .iter()
            .map(DisplayInfo::rect)
            .reduce(Rect::union)?;
        let desktop = self
            .local_displays
            .iter()
            .map(DisplayInfo::rect)
            .reduce(Rect::union)?;
        let l = l.unwrap_or(desktop);
        let visible = visible.unwrap_or(all);
        let scales = |list: &[DisplayInfo], os: &str| {
            list.iter()
                .filter(|v| !v.hidden)
                .map(|v| {
                    if os == "windows" {
                        f64::from(v.scale)
                    } else {
                        1.
                    }
                })
                .collect()
        };
        let physical_mm = |list: &[DisplayInfo]| {
            list.iter()
                .filter(|v| !v.hidden)
                .map(DisplayInfo::oriented_mm)
                .collect()
        };
        Some(Routes {
            corners: self.options.corners,
            speed: self.options.speed.get(&d.id).copied().unwrap_or(100),
            local_scale: scales(&self.local_displays, &self.os),
            remote_scale: scales(&d.displays, &d.os),
            local_mm: physical_mm(&self.local_displays),
            remote_mm: physical_mm(&d.displays),
            excluded: self
                .local_displays
                .iter()
                .filter(|v| v.hidden)
                .map(DisplayInfo::rect)
                .collect(),
            guard: bounds(&self.local_displays).is_some(),
            origin: (desktop.x, desktop.y),
            local: self
                .local_displays
                .iter()
                .filter(|v| !v.hidden)
                .map(DisplayInfo::rect)
                .collect(),
            remote: d
                .displays
                .iter()
                .filter(|v| !v.hidden)
                .map(|v| v.rect().translated(v.x - all.x, v.y - all.y))
                .collect(),
            offset: (
                l.x + pos.0 + all.x - visible.x,
                l.y + pos.1 + all.y - visible.y,
            ),
        })
    }
}

pub(super) fn listen(tasks: &mut JoinSet<Event>, conn: quinn::Connection, id: Id, n: u64) {
    tasks.spawn(async move {
        // PROTOCOL COMPATIBILITY IRON LAW — QUIC Uni-Stream Tag Registry:
        // Layout JSON streams ALWAYS start with ASCII '{' (0x7b).
        // Binary-tagged control/feature streams use high-bit tags (0x80..=0xFF):
        //   0xf1 = files::OFFER        0xf7 = files::CLIP_LAZY
        //   0xf2 = files::REPLY        0xf8 = files::CLIP_REPLY
        //   0xf3 = files::COPY         0xf9 = media::TAG
        //   0xf4 = files::DROP         0xfa = screen::TAG
        //   0xf5 = files::DRAG         0xfb = wallpaper::TAG (requires Layout.wallpapers == true)
        //   0xf6 = files::LAZY
        // Rules:
        // 1. Always negotiate a `Layout` capability flag BEFORE sending any new tag to peers.
        // 2. Unknown high-bit tags (`first[0] >= 0x80`) MUST be drained and ignored here —
        //    NEVER let them fall through to `Layout` JSON parsing or close the QUIC connection!
        let read = async {
            loop {
                let mut rx = conn.accept_uni().await?;
                let mut first = [0];
                timeout(Duration::from_secs(5), rx.read_exact(&mut first)).await??;
                if first[0] == screen::TAG {
                    let data = timeout(Duration::from_secs(2), rx.read_to_end(256)).await??;
                    return Ok(Event::Screen(id.clone(), n, serde_json::from_slice(&data)?));
                }
                if first[0] == media::TAG {
                    // Optional Now Playing metadata must never tear down the QUIC session
                    // if a newer peer sends a larger payload or unknown schema.
                    match timeout(
                        Duration::from_secs(3),
                        rx.read_to_end(media::MAX_WIRE_BYTES),
                    )
                    .await
                    {
                        Ok(Ok(data)) => match serde_json::from_slice(&data) {
                            Ok(msg) => return Ok(Event::Media(id.clone(), n, msg)),
                            Err(err) => {
                                tracing::warn!(
                                    peer = %id,
                                    error = %err,
                                    bytes = data.len(),
                                    "ignoring invalid media metadata message"
                                );
                                continue;
                            }
                        },
                        Ok(Err(err)) => {
                            tracing::warn!(
                                peer = %id,
                                error = %err,
                                "ignoring unreadable or oversized media metadata stream"
                            );
                            continue;
                        }
                        Err(_) => {
                            tracing::warn!(peer = %id, "media metadata stream timed out");
                            continue;
                        }
                    }
                }
                if first[0] == wallpaper::TAG {
                    // Optional wallpaper thumbnails must never tear down the QUIC session.
                    match timeout(
                        Duration::from_secs(4),
                        rx.read_to_end(wallpaper::MAX_WIRE_BYTES),
                    )
                    .await
                    {
                        Ok(Ok(data)) => match serde_json::from_slice(&data) {
                            Ok(msg) => return Ok(Event::Wallpapers(id.clone(), n, msg)),
                            Err(err) => {
                                tracing::debug!(
                                    peer = %id,
                                    error = %err,
                                    bytes = data.len(),
                                    "ignoring invalid wallpaper payload"
                                );
                                continue;
                            }
                        },
                        Ok(Err(err)) => {
                            tracing::debug!(
                                peer = %id,
                                error = %err,
                                "ignoring unreadable or oversized wallpaper stream"
                            );
                            continue;
                        }
                        Err(_) => {
                            tracing::debug!(peer = %id, "wallpaper stream timed out");
                            continue;
                        }
                    }
                }
                if matches!(
                    first[0],
                    files::OFFER
                        | files::REPLY
                        | files::COPY
                        | files::DROP
                        | files::DRAG
                        | files::LAZY
                        | files::CLIP_LAZY
                        | files::CLIP_REPLY
                ) {
                    let mut token = [0; 8];
                    timeout(Duration::from_secs(5), rx.read_exact(&mut token)).await??;
                    return Ok(Event::File(
                        id.clone(),
                        n,
                        first[0],
                        u64::from_be_bytes(token),
                        rx,
                    ));
                }
                if first[0] >= 0x80 {
                    // Forward-compatibility guard: ignore unknown optional binary-tagged
                    // streams from newer peers instead of failing Layout JSON parsing
                    // and tearing down the QUIC session.
                    let _ = timeout(Duration::from_secs(2), rx.read_to_end(1024 * 1024)).await;
                    tracing::debug!(
                        peer = %id,
                        tag = format_args!("{:#04x}", first[0]),
                        "ignoring unknown optional control stream tag from newer peer"
                    );
                    continue;
                }
                let mut bytes = first.to_vec();
                bytes.extend(timeout(Duration::from_secs(5), rx.read_to_end(65535)).await??);
                let layout: Layout = serde_json::from_slice(&bytes)?;
                if !layout.valid() {
                    return Err("invalid display layout".into());
                }
                return Ok::<_, Error>(Event::Layout(id.clone(), n, Box::new(layout)));
            }
        };
        match read.await {
            Ok(event) => event,
            Err(err) => {
                tracing::warn!(peer = %id, error = %err, "display/control stream closed");
                conn.close(1u32.into(), b"display channel closed");
                Event::Closed(id, n)
            }
        }
    });
}

pub(super) fn announce(
    tasks: &mut JoinSet<Event>,
    conn: quinn::Connection,
    id: Id,
    n: u64,
    mut updates: mpsc::Receiver<Layout>,
) {
    tasks.spawn(async move {
        let write = async {
            while let Some(update) = updates.recv().await {
                let data = serde_json::to_vec(&update)?;
                let mut stream = conn.open_uni().await?;
                stream.write_all(&data).await?;
                stream.finish()?;
            }
            Ok::<_, Error>(())
        };
        if let Err(err) = write.await {
            tracing::warn!(peer = %id, error = %err, "display layout announce failed");
            conn.close(1u32.into(), b"display channel closed");
        }
        Event::Closed(id, n)
    });
}

impl Hub {
    // Session grants have already changed even if a physical wiring update
    // conflicts. The event dispatcher always reconciles after this returns.
    pub(super) fn receive_layout(
        &mut self,
        id: Id,
        n: u64,
        layout: Layout,
        local: &Local,
        tasks: &mut JoinSet<Event>,
    ) {
        self.receive_signal(&id, layout.ddc.clone(), &layout.plan);
        let a = self.live.get_mut(&id).unwrap();
        layout::listen(tasks, a.conn.clone(), id.clone(), n);
        a.received_displays = false;
        a.direct.lazy_files = layout.lazy_files;
        a.direct.lazy_clip = layout.lazy_clip;
        a.direct.edge_drop = layout.edge_drop;
        a.direct.continuous = layout.continuous;
        a.direct.remote = layout.direct;
        a.direct.preview = layout.drag;
        a.files = layout.files;
        a.game = layout.game && layout.keyboard;
        a.auto_game = layout.auto_game && a.game;
        a.clip.remote = layout.clipboard;
        a.keyboard = layout.keyboard;
        a.blocks_input = layout.blocks_input;
        a.handoff = layout.handoff;
        a.extended_keys = layout.extended_keys;
        a.extended_mouse = layout.extended_mouse;
        a.extended_gestures = layout.extended_gestures;
        a.wallpapers = layout.wallpapers;
        a.audio_want = layout.audio_want;
        a.audio_allow = layout.audio_allow;
        a.audio_supported = layout.audio_supported;
        a.audio_opus = layout.audio_opus;
        a.audio_lossless = layout.audio_lossless;
        a.introduced.clone_from(&layout.introduced);
        a.relay = layout.relay && layout.handoff;
        a.neighbors.clone_from(&layout.neighbors);
        let mut persist_audio = false;
        if layout.audio_opus && layout.audio_mode_rev > self.vault.options.audio_mode_rev {
            let synced = if layout.audio_lossless {
                AudioMode::LosslessPcm
            } else {
                AudioMode::Opus
            };
            self.vault.options.audio_mode = synced;
            self.vault.options.audio_mode_rev = layout.audio_mode_rev;
            persist_audio = true;
        }
        if layout.audio_routes_rev > self.vault.options.audio_routes_rev {
            self.vault.options.audio_routes = layout.audio_routes.clone();
            self.vault.options.sanitize_audio_routes();
            self.vault.options.audio_routes_rev = layout.audio_routes_rev;
            self.vault.options.audio_sink = layout.audio_sink.clone();
            self.vault.options.audio_sink_rev =
                self.vault.options.audio_sink_rev.max(layout.audio_sink_rev);
            persist_audio = true;
        } else if layout.audio_routes_rev == 0
            && layout.audio_sink_rev > self.vault.options.audio_sink_rev
        {
            self.vault.options.audio_sink = layout.audio_sink.clone();
            self.vault.options.audio_sink_rev = layout.audio_sink_rev;
            self.vault.options.audio_routes.clear();
            if let Some(sink) = layout.audio_sink.as_ref() {
                if local.id != *sink {
                    self.vault
                        .options
                        .audio_routes
                        .insert(local.id.clone(), sink.clone());
                }
                for peer_id in self.live.keys() {
                    if peer_id != sink {
                        self.vault
                            .options
                            .audio_routes
                            .insert(peer_id.clone(), sink.clone());
                    }
                }
            }
            persist_audio = true;
        }
        let mut persist_synced = persist_audio;
        for (os, incoming) in &layout.key_remap_profiles {
            if os.is_empty() || os.len() > 24 {
                continue;
            }
            let local_rev = self
                .vault
                .options
                .key_remap_profiles
                .get(os)
                .map_or(0, |p| p.rev);
            if incoming.rev > local_rev {
                let sanitized = options::sanitize_key_remaps(incoming.rules.clone());
                let accepted = KeyRemapProfile {
                    rules: sanitized.clone(),
                    scope: incoming.scope,
                    rev: incoming.rev,
                };
                self.vault
                    .options
                    .key_remap_profiles
                    .insert(os.clone(), accepted);
                if os == std::env::consts::OS {
                    self.vault.options.key_remaps = sanitized;
                }
                persist_synced = true;
            }
        }
        if persist_synced {
            let _ = self.persist(self.vault.clone());
        }
        if let Some(a) = self.live.get_mut(&id)
            && layout.locate_epoch > a.locate_in
        {
            a.locate_in = layout.locate_epoch;
            if self.vault.options.locate_cursor {
                self.cursor_locate_seq = self.cursor_locate_seq.wrapping_add(1);
            }
        }
        self.lock_capability(&id, layout.remote_lock, layout.lock_epoch, tasks);
        self.apply_layout(id, layout, local);
    }

    // Retry the newest layout against current settings. Never replay DDC
    // signals, start another stream reader, or retain an old Vault.
    pub(super) fn retry_layouts(&mut self, local: &Local, tasks: &mut JoinSet<Event>) {
        let pending: Vec<_> = self
            .live
            .iter_mut()
            .filter_map(|(id, a)| a.pending_layout.take().map(|layout| (id.clone(), layout)))
            .collect();
        if pending.is_empty() && !self.live.values().any(|a| a.announce_pending) {
            return;
        }
        for (id, layout) in pending {
            self.apply_layout(id, layout, local);
        }
        self.reconcile(local, tasks);
    }

    fn apply_layout(&mut self, id: Id, layout: Layout, local: &Local) {
        let a = self.live.get_mut(&id).unwrap();
        a.pending_layout = None;
        a.willing = false;
        if !layout.app_version.is_empty() {
            a.app_version = wire::clean(&layout.app_version);
        }
        let newer =
            layout.plan.version > self.vault.panels.get(&id).map_or((0, false), |p| p.version);
        if self
            .vault
            .trusted
            .get(&id)
            .is_some_and(|d| newer || d.displays != layout.displays)
        {
            let mut next = self.vault.clone();
            let device = next.trusted.get_mut(&id).unwrap();
            device.displays.clone_from(&layout.displays);
            if newer {
                let plan = layout.plan.clone().reverse();
                if let Some((edge, pos)) = plan.placement {
                    device.edge = edge;
                    device.pos = pos;
                }
                for link in &plan.links {
                    next.local_hidden_displays.remove(&link.local);
                }
                let changes = plan.links.clone();
                let previous = next.panels.insert(id.clone(), plan).unwrap_or_default();
                for l in &changes {
                    if !l.elsewhere && !previous.links.contains(l) {
                        next.propagate(&local.id, &id, &l.local, l.on_peer, Some(l.wiring.here));
                    }
                }
                for l in previous.links {
                    if l.on_peer && !changes.iter().any(|c| c.local == l.local) {
                        next.propagate(&local.id, &id, &l.local, false, None);
                    }
                }
                if !next.wiring_valid() {
                    self.notice = Some(SessionNotice::PortConflict);
                    return;
                }
            }
            if self.persist(next).is_err() {
                if let Some(a) = self.live.get_mut(&id) {
                    a.pending_layout = Some(layout);
                }
                self.incidents.push(SessionIncident::LayoutSaveFailed);
                self.notice = Some(SessionNotice::LayoutNotSaved);
                return;
            }
        }
        if let Some(a) = self.live.get_mut(&id) {
            a.willing = layout.enabled;
            a.received_displays = true;
            if self.notice == Some(SessionNotice::LayoutNotSaved)
                && !self.live.values().any(|peer| peer.pending_layout.is_some())
            {
                self.notice = None;
            }
        }
        if newer && let Some(plan) = self.vault.panels.get(&id) {
            for link in &plan.links {
                if (link.on_peer || link.elsewhere)
                    && let Some(display) =
                        self.local_displays.iter_mut().find(|d| d.id == link.local)
                    && link
                        .wiring
                        .here
                        .is_some_and(|p| display.probe.input == InputStatus::Source(p))
                {
                    display.probe.input = InputStatus::Unknown;
                }
            }
        }
        self.reconcile_panels_from_probes(&local.id, false);
    }
}

impl Hub {
    pub(super) fn refresh_probes(&mut self, local: &Id, results: Vec<(String, Probe)>) {
        // A failed scan must not leave an old input source on screen.
        for d in &mut self.local_displays {
            d.probe = results
                .iter()
                .find(|(id, _)| id == &d.id)
                .map(|(_, p)| p.clone())
                .unwrap_or_default();
            d.resolve_name();
        }
        self.reconcile_panels_from_probes(local, true);
    }

    /// Automatically migrates stale `PanelLink` display IDs using stable EDID
    /// fingerprints and reconciles `on_peer` ownership when live DDC input
    /// readings prove which computer is currently driving the monitor.
    ///
    /// When `local_probe_fresh` is `false` (e.g. inside `apply_layout` after
    /// receiving a peer's update), cached local DDC readings are never used to
    /// override ownership — preventing stale local probes from ping-ponging
    /// `plan.version` back and forth with the peer.
    fn reconcile_panels_from_probes(&mut self, local: &Id, local_probe_fresh: bool) {
        if self.switch_job.is_some() || self.scene.is_some() {
            return;
        }
        let mut next = self.vault.clone();
        let mut changed_peers: Vec<Id> = Vec::new();
        let mut propagations: Vec<(Id, String, bool)> = Vec::new();
        let mut unhide_locals: Vec<String> = Vec::new();
        let peer_ids: Vec<Id> = next.panels.keys().cloned().collect();

        for peer_id in peer_ids {
            let remote_connected = self
                .live
                .get(&peer_id)
                .is_some_and(|a| a.state == State::Connected);
            let remote_displays: Vec<DisplayInfo> = if remote_connected {
                next.trusted
                    .get(&peer_id)
                    .map(|d| d.displays.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let Some(plan) = next.panels.get_mut(&peer_id) else {
                continue;
            };
            let mut peer_changed = false;
            let linked_locals: BTreeSet<String> =
                plan.links.iter().map(|l| l.local.clone()).collect();

            for link in &mut plan.links {
                // 1. If `link.local` disappeared (e.g. OS reassigned display ID after
                // switching monitor inputs), match by saved EDID fingerprint and migrate.
                if !self.local_displays.iter().any(|d| d.id == link.local) {
                    let target_fp = link
                        .local_fingerprint
                        .as_deref()
                        .or(link.remote_fingerprint.as_deref());
                    if let Some(fp) = target_fp {
                        let mut matches = self.local_displays.iter().filter(|d| {
                            d.probe.fingerprint.as_deref() == Some(fp)
                                && !linked_locals.contains(&d.id)
                        });
                        if let Some(found) = matches.next()
                            && matches.next().is_none()
                        {
                            let old_id = std::mem::replace(&mut link.local, found.id.clone());
                            link.local_fingerprint = found.probe.fingerprint.clone();
                            if let Some(grants) = next.options.ddc_grants.get_mut(&peer_id)
                                && let Some(grant) = grants.remove(&old_id)
                            {
                                grants.insert(found.id.clone(), grant);
                            }
                            tracing::info!(
                                old_screen = %old_id,
                                new_screen = %found.id,
                                "auto-migrated shared monitor link via EDID fingerprint"
                            );
                            peer_changed = true;
                        }
                    }
                }

                // 2. Backfill missing EDID fingerprint on active links and reconcile
                // `on_peer` against live physical DDC input readings (preferring local
                // readings, falling back to the connected peer's live DDC reading when
                // the local connector is inactive/NoReply).
                if let Some(display) = self.local_displays.iter().find(|d| d.id == link.local) {
                    if link.local_fingerprint.is_none() && display.probe.fingerprint.is_some() {
                        link.local_fingerprint = display.probe.fingerprint.clone();
                        peer_changed = true;
                    }
                    let local_port = match display.probe.input {
                        InputStatus::Source(p) if p != 0 => Some(p),
                        _ => None,
                    };
                    let remote_port = remote_displays
                        .iter()
                        .find(|d| d.id == link.remote)
                        .and_then(|d| match d.probe.input {
                            InputStatus::Source(p) if p != 0 => Some(p),
                            _ => None,
                        });
                    let effective_port = if local_probe_fresh {
                        local_port.or(remote_port)
                    } else if local_port.is_none() {
                        remote_port
                    } else {
                        None
                    };
                    if let Some(port) = effective_port {
                        if link.wiring.here == Some(port) && (link.on_peer || link.elsewhere) {
                            link.on_peer = false;
                            link.elsewhere = false;
                            unhide_locals.push(link.local.clone());
                            propagations.push((peer_id.clone(), link.local.clone(), false));
                            tracing::info!(
                                screen = %link.local,
                                port,
                                from_peer = local_port.is_none(),
                                "reconciled shared monitor owner to local from live DDC reading"
                            );
                            peer_changed = true;
                        } else if link.wiring.there == Some(port)
                            && !link.on_peer
                            && !link.elsewhere
                            && self
                                .local_displays
                                .iter()
                                .filter(|d| !d.hidden && d.id != link.local)
                                .count()
                                > 0
                        {
                            link.on_peer = true;
                            propagations.push((peer_id.clone(), link.local.clone(), true));
                            tracing::info!(
                                screen = %link.local,
                                port,
                                from_peer = local_port.is_none(),
                                "reconciled shared monitor owner to peer from live DDC reading"
                            );
                            peer_changed = true;
                        }
                    }
                }
            }

            if peer_changed {
                changed_peers.push(peer_id);
            }
        }

        if changed_peers.is_empty() {
            return;
        }
        for screen in unhide_locals {
            next.local_hidden_displays.remove(&screen);
        }
        for (peer_id, screen, on_peer) in propagations {
            next.propagate(local, &peer_id, &screen, on_peer, None);
        }
        for peer_id in changed_peers {
            if next.trusted.contains_key(&peer_id) {
                next.revise(local, &peer_id);
            }
        }
        if next.wiring_valid() {
            let _ = self.persist(next);
        }
    }

    pub(super) fn report_displays(&mut self, local: &Id, mut displays: Vec<DisplayInfo>) {
        let mut has_fresh_probe = false;
        for d in &mut displays {
            if d.probe.input != InputStatus::Unknown {
                has_fresh_probe = true;
            }
            if let Some(old) = self.local_displays.iter().find(|old| old.id == d.id) {
                if d.probe == Probe::default() {
                    d.probe = old.probe.clone();
                }
                d.resolve_name();
            }
        }
        if valid_displays(&displays) {
            self.local_displays = displays;
            self.reconcile_panels_from_probes(local, has_fresh_probe);
        }
    }
}

impl Hub {
    /// Selecting an edge clears a manual position. Both edits must also update
    /// the placement advertised to the paired device.
    pub(super) fn place_peer(
        &mut self,
        local: &Id,
        peer: &Id,
        edge: Edge,
        position: Option<(i32, i32)>,
    ) -> Result<()> {
        if let Some((x, y)) = position
            && (x.unsigned_abs() > 262144 || y.unsigned_abs() > 262144)
        {
            return Err("peer position out of range".into());
        }
        let mut next = self.vault.clone();
        if let Some(device) = next.trusted.get_mut(peer) {
            device.edge = edge;
            device.pos = position;
            next.sync_placement(local, peer);
            self.save_arrangement(next)?;
        }
        Ok(())
    }
}
