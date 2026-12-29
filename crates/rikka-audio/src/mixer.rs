//! Real-time multi-peer audio mixer with per-source gain/mute and soft clipping.
use crate::jitter::JitterBuffer;
use crate::protocol::AudioPacket;
use std::collections::HashMap;

struct Source {
    jitter: JitterBuffer,
    /// Linear gain `[0.0, 2.0]` (1.0 = 100%).
    gain: f32,
    muted: bool,
}

/// Mixes audio streams from 1..N remote computers into a single stereo output buffer.
#[derive(Default)]
pub struct Mixer {
    sources: HashMap<String, Source>,
}

impl Mixer {
    pub fn new() -> Self {
        Self::default()
    }

    /// Push a decoded audio packet from `peer_id`.
    pub fn push(&mut self, peer_id: &str, packet: &AudioPacket) {
        let src = self
            .sources
            .entry(peer_id.to_owned())
            .or_insert_with(|| Source {
                jitter: JitterBuffer::new(),
                gain: 1.0,
                muted: false,
            });
        src.jitter.push(packet);
    }

    /// Update per-peer volume (`0..=200` percent) and mute flag.
    pub fn set_volume(&mut self, peer_id: &str, percent: u16, muted: bool) {
        let gain = (f32::from(percent.min(200)) / 100.0).clamp(0.0, 2.0);
        let src = self
            .sources
            .entry(peer_id.to_owned())
            .or_insert_with(|| Source {
                jitter: JitterBuffer::new(),
                gain,
                muted,
            });
        src.gain = gain;
        src.muted = muted;
    }

    /// Remove a peer source (e.g. on disconnect or opt-out).
    pub fn remove(&mut self, peer_id: &str) {
        self.sources.remove(peer_id);
    }

    pub fn active_sources(&self) -> usize {
        self.sources.len()
    }

    /// Fill `dst` (interleaved stereo f32) by mixing all active sources and
    /// applying gentle soft clipping so simultaneous peers never hard-clip.
    pub fn render(&mut self, dst: &mut [f32], output_sample_rate: u32) {
        dst.fill(0.0);
        for src in self.sources.values_mut() {
            let gain = if src.muted { 0.0 } else { src.gain };
            src.jitter.mix_into(dst, output_sample_rate, gain);
        }
        // Soft limiter only engages above ±0.85 to preserve bit-exact clarity at normal levels.
        for s in dst.iter_mut() {
            let a = s.abs();
            if a > 0.85 {
                let excess = a - 0.85;
                let shaped = 0.85 + 0.15 * (excess / (0.15 + excess));
                *s = shaped.copysign(*s);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{
        AudioPayload, CHANNELS, Codec, FRAME_SAMPLES, PACKET_I16_LEN, f32_to_i16,
    };

    #[test]
    fn mixes_multiple_peers_with_soft_limiting() {
        let mut mixer = Mixer::new();
        let make = |seq, amp| AudioPacket {
            epoch: 1,
            seq,
            codec: Codec::Pcm16Le,
            flags: 0,
            payload: AudioPayload::Pcm(vec![f32_to_i16(amp); PACKET_I16_LEN]),
        };
        for seq in 1..=5 {
            mixer.push("pc-1", &make(seq, 0.7));
            mixer.push("pc-2", &make(seq, 0.7));
        }
        let mut out = vec![0.0f32; FRAME_SAMPLES * CHANNELS];
        mixer.render(&mut out, 48_000);
        let sample = out[out.len() - 1];
        assert!(sample > 0.85 && sample < 1.0, "soft clipped: {sample}");
    }
}
