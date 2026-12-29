//! Session-level LAN audio forwarding orchestration: bilateral consent,
//! anti-loopback enforcement, lazy capture/playback lifecycle, and multi-peer
//! fan-out/mixing over existing authenticated QUIC datagrams.
use super::*;
use rikka_audio::{AUDIO_MAGIC, AudioPacket, AudioPlayer, Codec, Mixer, SystemAudioCapture};
#[cfg(test)]
use std::sync::atomic::AtomicU64;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Mutex, RwLock};

pub(super) struct AudioHub {
    mixer: Arc<Mutex<Mixer>>,
    player: Option<AudioPlayer>,
    capture: Option<SystemAudioCapture>,
    send_targets: Arc<RwLock<Vec<quinn::Connection>>>,
    /// Shared active wire codec for the local capture callback (`Codec::Opus` or `Codec::Pcm16Le`).
    pub(super) active_codec: Arc<AtomicU8>,
    standby_readers: BTreeMap<Id, tokio::task::AbortHandle>,
    pub(super) receiving: BTreeSet<Id>,
    pub(super) sending: BTreeSet<Id>,
    pub(super) last_error: Option<String>,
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
            send_targets: Arc::new(RwLock::new(Vec::new())),
            active_codec: Arc::new(AtomicU8::new(Codec::Opus as u8)),
            standby_readers: BTreeMap::new(),
            receiving: BTreeSet::new(),
            sending: BTreeSet::new(),
            last_error: None,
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
        for (_, handle) in std::mem::take(&mut self.standby_readers) {
            handle.abort();
        }
        self.capture = None;
        self.player = None;
    }
}

impl AudioHub {
    /// Returns a non-blocking datagram sink for `peer_id` suitable for attaching
    /// to `rikka_input::StopHandle::on_audio_datagram`.
    pub(super) fn sink_for(&self, peer_id: Id) -> rikka_input::config::AudioDatagramSink {
        let mixer = Arc::clone(&self.mixer);
        #[cfg(test)]
        let counter = Arc::clone(&self.received_packets);
        Arc::new(move |bytes: &[u8]| {
            let Some(packet) = AudioPacket::decode(bytes) else {
                return;
            };
            #[cfg(test)]
            counter.fetch_add(1, Ordering::Relaxed);
            if let Ok(mut m) = mixer.lock() {
                m.push(&peer_id, &packet);
            }
        })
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

        for (id, a) in &self.live {
            if a.state != State::Connected || paused {
                continue;
            }
            let can_recv =
                self.vault.options.audio_receive.contains(id) && a.audio_allow && a.audio_supported;
            let can_send =
                self.vault.options.audio_allow_send.contains(id) && a.audio_want && local_supported;

            // Anti-loopback guard: never allow simultaneous bidirectional audio
            // between the same pair of computers. Break ties deterministically
            // by device ID so the lower ID receives and the higher ID sends.
            let (recv_active, send_active) = if can_recv && can_send {
                if local.id < *id {
                    (true, false)
                } else {
                    (false, true)
                }
            } else {
                (can_recv, can_send)
            };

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
        let desired_codec = if !send_conns.is_empty() && all_targets_want_opus {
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
            self.audio.last_error = None;
        }

        // Update playback lifecycle.
        #[cfg(test)]
        let skip_hw = self.audio.simulated;
        #[cfg(not(test))]
        let skip_hw = false;

        if self.audio.receiving.is_empty() {
            self.audio.player = None;
        } else if !skip_hw && self.audio.player.is_none() {
            match AudioPlayer::start_with_mixer(Arc::clone(&self.audio.mixer)) {
                Ok(p) => {
                    self.audio.player = Some(p);
                    self.audio.last_error = None;
                }
                Err(err) => {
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
        } else if !skip_hw && self.audio.capture.is_none() {
            self.audio.epoch = self.audio.epoch.wrapping_add(1).max(1);
            let targets = Arc::clone(&self.audio.send_targets);
            let codec = Arc::clone(&self.audio.active_codec);
            match SystemAudioCapture::start(self.audio.epoch, codec, move |pkt| {
                if let Ok(conns) = targets.try_read() {
                    for conn in conns.iter() {
                        let _ = conn.send_datagram(pkt.to_vec().into());
                    }
                }
            }) {
                Ok(cap) => {
                    self.audio.capture = Some(cap);
                    self.audio.last_error = None;
                }
                Err(err) => {
                    tracing::warn!(error = %err, "failed to start system audio capture");
                    self.audio.last_error = Some(err.to_string());
                }
            }
        }
    }
}
