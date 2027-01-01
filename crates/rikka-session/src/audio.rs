//! Session-level LAN audio forwarding orchestration: bilateral consent,
//! anti-loopback enforcement, lazy capture/playback lifecycle, and multi-peer
//! fan-out/mixing over existing authenticated QUIC datagrams.
use super::*;
use rikka_audio::{AUDIO_MAGIC, AudioPacket, AudioPlayer, Codec, Mixer, SystemAudioCapture};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, RwLock};
use std::time::{Duration, Instant};

const AUDIO_SILENCE_HIDE_MS: u64 = 10_000;

fn now_mono_ms() -> u64 {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    let start = EPOCH.get_or_init(Instant::now);
    // Add 1 so 0 remains a clean sentinel for "never active yet".
    start.elapsed().as_millis().saturating_add(1) as u64
}

pub(super) const AUDIO_CRASH_RECOVERY_NOTICE: &str = "Audio forwarding was automatically disabled after a previous audio initialization crash. You can re-enable it in Sharing settings.";

/// Checks whether a previous run left behind an uncleaned `audio-init.guard`
/// file (indicating the process crashed during native audio startup or its
/// initial callback settle window). If so, removes the guard file and clears
/// persisted `audio_receive` / `audio_allow_send` flags to break any restart
/// crash loop.
pub(super) fn recover_from_crash_guard(guard_path: &Path, vault: &mut Vault) -> bool {
    if std::fs::remove_file(guard_path).is_err() {
        return false;
    }
    tracing::warn!(
        path = %guard_path.display(),
        "detected uncleaned audio init guard from previous crash; disabling persisted audio forwarding"
    );
    vault.options.audio_sink = None;
    vault.options.audio_sink_rev = vault.options.audio_sink_rev.saturating_add(1);
    vault.options.audio_routes.clear();
    vault.options.audio_routes_rev = vault.options.audio_routes_rev.saturating_add(1);
    vault.options.audio_receive.clear();
    for id in vault.trusted.keys() {
        vault.options.audio_block_send.insert(id.clone());
    }
    true
}

pub(super) struct AudioHub {
    mixer: Arc<Mutex<Mixer>>,
    player: Option<AudioPlayer>,
    capture: Option<SystemAudioCapture>,
    capture_muted_local: bool,
    send_targets: Arc<RwLock<Vec<quinn::Connection>>>,
    /// Shared active wire codec for the local capture callback (`Codec::Opus` or `Codec::Pcm16Le`).
    pub(super) active_codec: Arc<AtomicU8>,
    /// Monotonic millisecond timestamp of the most recent non-silent sent or received audio frame.
    pub(super) last_audio_ms: Arc<AtomicU64>,
    standby_readers: BTreeMap<Id, tokio::task::AbortHandle>,
    pub(super) receiving: BTreeSet<Id>,
    pub(super) sending: BTreeSet<Id>,
    pub(super) last_error: Option<String>,
    /// True when the startup crash-loop guard disabled audio on this boot;
    /// keeps `last_error` visible until the user re-enables audio.
    pub(super) crash_tripped: bool,
    guard_path: Option<PathBuf>,
    guard_disarm_task: Option<tokio::task::AbortHandle>,
    epoch: u16,
    /// When true (unit tests), skip opening real OS audio hardware while still
    /// running the full bilateral consent, anti-loopback, and QUIC datagram path.
    #[cfg(test)]
    pub(super) simulated: bool,
    #[cfg(test)]
    pub(super) received_packets: Arc<AtomicU64>,
}

impl Default for AudioHub {
    fn default() -> Self {
        Self {
            mixer: Arc::new(Mutex::new(Mixer::new())),
            player: None,
            capture: None,
            capture_muted_local: true,
            send_targets: Arc::new(RwLock::new(Vec::new())),
            active_codec: Arc::new(AtomicU8::new(Codec::Opus as u8)),
            last_audio_ms: Arc::new(AtomicU64::new(0)),
            standby_readers: BTreeMap::new(),
            receiving: BTreeSet::new(),
            sending: BTreeSet::new(),
            last_error: None,
            crash_tripped: false,
            guard_path: None,
            guard_disarm_task: None,
            epoch: 1,
            #[cfg(test)]
            simulated: false,
            #[cfg(test)]
            received_packets: Arc::new(AtomicU64::new(0)),
        }
    }
}

impl Drop for AudioHub {
    fn drop(&mut self) {
        self.disarm_guard_now();
        for (_, handle) in std::mem::take(&mut self.standby_readers) {
            handle.abort();
        }
        self.capture = None;
        self.player = None;
    }
}

impl AudioHub {
    pub(super) fn configure_crash_guard(&mut self, path: Option<PathBuf>, tripped: bool) {
        self.guard_path = path;
        self.crash_tripped = tripped;
        if tripped {
            self.last_error = Some(AUDIO_CRASH_RECOVERY_NOTICE.to_string());
        }
    }

    /// Write and fsync the guard file right before invoking native OS audio
    /// initialization. If the process aborts (e.g. SIGABRT/SIGSEGV), the file
    /// stays on disk and trips `recover_from_crash_guard` on the next launch.
    pub(super) fn arm_guard(&mut self) {
        if let Some(handle) = self.guard_disarm_task.take() {
            handle.abort();
        }
        let Some(path) = &self.guard_path else {
            return;
        };
        if let Some(parent) = path.parent() {
            let _ = std::fs::create_dir_all(parent);
        }
        match std::fs::OpenOptions::new()
            .create(true)
            .write(true)
            .truncate(true)
            .open(path)
        {
            Ok(mut file) => {
                let _ = file.write_all(b"1");
                let _ = file.sync_all();
            }
            Err(err) => {
                tracing::debug!(error = %err, path = %path.display(), "failed to write audio crash guard");
            }
        }
    }

    pub(super) fn disarm_guard_now(&mut self) {
        if let Some(handle) = self.guard_disarm_task.take() {
            handle.abort();
        }
        if let Some(path) = &self.guard_path {
            let _ = std::fs::remove_file(path);
        }
    }

    /// Remove the guard file after a short settle window so crashes occurring
    /// on the first real-time audio callback frames are also caught, while a
    /// clean shutdown within the window still disarms via `Drop`.
    fn schedule_guard_disarm(&mut self) {
        if let Some(handle) = self.guard_disarm_task.take() {
            handle.abort();
        }
        let Some(path) = self.guard_path.clone() else {
            return;
        };
        if let Ok(rt) = tokio::runtime::Handle::try_current() {
            let handle = rt
                .spawn(async move {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    let _ = std::fs::remove_file(&path);
                })
                .abort_handle();
            self.guard_disarm_task = Some(handle);
        } else {
            let _ = std::fs::remove_file(&path);
        }
    }
    /// Returns a non-blocking datagram sink for `peer_id` suitable for attaching
    /// to `rikka_input::StopHandle::on_audio_datagram`.
    pub(super) fn sink_for(&self, peer_id: Id) -> rikka_input::config::AudioDatagramSink {
        let mixer = Arc::clone(&self.mixer);
        let last_audio = Arc::clone(&self.last_audio_ms);
        #[cfg(test)]
        let counter = Arc::clone(&self.received_packets);
        Arc::new(move |bytes: &[u8]| {
            let Some(packet) = AudioPacket::decode(bytes) else {
                return;
            };
            last_audio.store(now_mono_ms(), Ordering::Relaxed);
            #[cfg(test)]
            counter.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut m) = mixer.lock() {
                m.push(&peer_id, &packet);
            }
        })
    }

    /// True while audio forwarding is active AND non-silent audio frames were
    /// sent or received within the last 10 seconds (DTX silence auto-hides).
    pub(super) fn is_sound_active(&self) -> bool {
        if self.receiving.is_empty() && self.sending.is_empty() {
            return false;
        }
        let last = self.last_audio_ms.load(Ordering::Relaxed);
        last > 0 && now_mono_ms().saturating_sub(last) < AUDIO_SILENCE_HIDE_MS
    }

    pub(super) fn capture_supported(&self) -> bool {
        #[cfg(test)]
        if self.simulated {
            return true;
        }
        rikka_audio::capture_supported()
    }
}

impl Hub {
    /// Reconcile active audio receivers, senders, anti-loopback rules, per-peer
    /// mixer volumes, and standby datagram readers (when input sharing is idle).
    pub(super) fn reconcile_audio(&mut self, local: &Local) {
        let paused = self.vault.options.all_paused;
        let local_supported = self.audio.capture_supported();

        let mut want_receive = BTreeSet::new();
        let mut want_send = BTreeSet::new();
        let mut send_conns = Vec::new();
        let mut all_targets_want_opus = true;

        let local_target = self.vault.options.audio_routes.get(&local.id);

        for (id, a) in &self.live {
            if a.state != State::Connected || paused {
                continue;
            }
            // Per-device 1-hop forest routing: each computer picks either its
            // own local speakers (absent from `audio_routes`) or a single online
            // target peer. A device forwarding elsewhere never simultaneously
            // receives, making loopback structurally impossible while allowing
            // multiple independent headphone groups (e.g. C -> A and D -> B).
            let peer_targets_local = self.vault.options.audio_routes.get(id) == Some(&local.id);
            let local_targets_peer = local_target == Some(id);
            let recv_active =
                local_target.is_none() && peer_targets_local && a.audio_allow && a.audio_supported;
            let send_active = local_targets_peer
                && !self.vault.options.audio_block_send.contains(id)
                && local_supported;

            if recv_active {
                want_receive.insert(id.clone());
            }
            if send_active {
                want_send.insert(id.clone());
                send_conns.push(a.conn.clone());
                if !a.audio_opus || a.audio_lossless {
                    all_targets_want_opus = false;
                }
            }
        }
        let desired_codec = if !send_conns.is_empty()
            && all_targets_want_opus
            && self.vault.options.audio_mode == AudioMode::Opus
        {
            Codec::Opus
        } else {
            Codec::Pcm16Le
        };
        self.audio
            .active_codec
            .store(desired_codec as u8, Ordering::Relaxed);

        // Remove stale peer sources from the mixer when a peer stops or disconnects.
        let removed: Vec<Id> = self
            .audio
            .receiving
            .difference(&want_receive)
            .cloned()
            .collect();
        self.audio.receiving = want_receive;
        self.audio.sending = want_send;

        if self.audio.receiving.is_empty() && self.audio.sending.is_empty() {
            if !self.audio.crash_tripped {
                self.audio.last_error = None;
            }
        } else {
            self.audio.crash_tripped = false;
        }

        // Update playback lifecycle.
        #[cfg(test)]
        let skip_hw = self.audio.simulated;
        #[cfg(not(test))]
        let skip_hw = false;

        if self.audio.receiving.is_empty() {
            self.audio.player = None;
        } else if !skip_hw && self.audio.player.is_none() {
            self.audio.arm_guard();
            match AudioPlayer::start_with_mixer(Arc::clone(&self.audio.mixer)) {
                Ok(p) => {
                    self.audio.player = Some(p);
                    self.audio.last_error = None;
                    self.audio.schedule_guard_disarm();
                }
                Err(err) => {
                    self.audio.disarm_guard_now();
                    tracing::warn!(error = %err, "failed to start audio playback");
                    self.audio.last_error = Some(err.to_string());
                }
            }
        }

        if let Ok(mut mixer) = self.audio.mixer.lock() {
            for id in &removed {
                mixer.remove(id);
            }
            for id in &self.audio.receiving {
                let vol = self
                    .vault
                    .options
                    .audio_volume
                    .get(id)
                    .copied()
                    .unwrap_or(100);
                let muted = self.vault.options.audio_muted.contains(id);
                mixer.set_volume(id, vol, muted);
            }
        }

        // Manage standby datagram readers for audio-receiving peers that do not
        // currently have an active input ShareSession reading `conn.read_datagram()`.
        self.audio.standby_readers.retain(|id, handle| {
            let keep = self.audio.receiving.contains(id)
                && !self.shares.contains_key(id)
                && self
                    .live
                    .get(id)
                    .is_some_and(|a| a.state == State::Connected);
            if !keep {
                handle.abort();
            }
            keep
        });
        for id in &self.audio.receiving {
            if self.shares.contains_key(id) || self.audio.standby_readers.contains_key(id) {
                continue;
            }
            let Some(conn) = self
                .live
                .get(id)
                .filter(|a| a.state == State::Connected)
                .map(|a| a.conn.clone())
            else {
                continue;
            };
            let sink = self.audio.sink_for(id.clone());
            let handle = tokio::spawn(async move {
                while let Ok(bytes) = conn.read_datagram().await {
                    if bytes.first() == Some(&AUDIO_MAGIC) {
                        sink(&bytes);
                    }
                }
            })
            .abort_handle();
            self.audio.standby_readers.insert(id.clone(), handle);
        }

        // Update capture & fan-out target list.
        if let Ok(mut targets) = self.audio.send_targets.write() {
            *targets = send_conns;
        }
        if self.audio.sending.is_empty() {
            self.audio.capture = None;
        } else if !skip_hw {
            let mute_local = self.vault.options.audio_mute_local;
            if self.audio.capture.is_some() && self.audio.capture_muted_local != mute_local {
                self.audio.capture = None;
            }
            if self.audio.capture.is_none() {
                self.audio.epoch = self.audio.epoch.wrapping_add(1).max(1);
                let targets = Arc::clone(&self.audio.send_targets);
                let codec = Arc::clone(&self.audio.active_codec);
                let last_audio = Arc::clone(&self.audio.last_audio_ms);
                self.audio.arm_guard();
                match SystemAudioCapture::start(self.audio.epoch, codec, mute_local, move |pkt| {
                    last_audio.store(now_mono_ms(), Ordering::Relaxed);
                    if let Ok(conns) = targets.try_read() {
                        // Always reserve half of the 64 KiB QUIC datagram send
                        // buffer for mouse motion so audio bursts never queue
                        // ahead of or starve pointer input under congestion.
                        const MOUSE_DATAGRAM_HEADROOM: usize = 32_768;
                        for conn in conns.iter() {
                            if conn.datagram_send_buffer_space() >= MOUSE_DATAGRAM_HEADROOM {
                                let _ = conn.send_datagram(pkt.to_vec().into());
                            }
                        }
                    }
                }) {
                    Ok(cap) => {
                        self.audio.capture = Some(cap);
                        self.audio.capture_muted_local = mute_local;
                        self.audio.last_error = None;
                        self.audio.schedule_guard_disarm();
                    }
                    Err(err) => {
                        self.audio.disarm_guard_now();
                        tracing::warn!(error = %err, "failed to start system audio capture");
                        self.audio.last_error = Some(err.to_string());
                    }
                }
            }
        }
    }
}
