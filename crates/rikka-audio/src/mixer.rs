//! Real-time multi-peer audio mixer with per-source smooth gain ramping and
//! brick-wall hearing-protection limiting.
use crate::jitter::JitterBuffer;
use crate::protocol::AudioPacket;
use std::collections::HashMap;

/// Maximum user-selectable volume percent (100% = unity gain, no dangerous
/// digital amplification that could blast headphones).
pub const MAX_VOLUME_PERCENT: u16 = 100;

/// Soft-knee engagement threshold (~ -1.9 dBFS).
const LIMITER_KNEE: f32 = 0.80;

/// Hard brick-wall hearing-protection ceiling (~ -0.7 dBFS). No output sample
/// may ever exceed this amplitude regardless of peer count or packet faults.
pub const SAFETY_CEILING: f32 = 0.92;

/// Gain ramp duration in seconds (~15 ms) for click-free slider adjustments
/// and gentle startup fade-in.
const GAIN_RAMP_SECONDS: f32 = 0.015;

struct Source {
    jitter: JitterBuffer,
    /// Current ramped linear gain `[0.0, 1.0]`, initialized to `0.0` so every
    /// newly started stream fades in smoothly instead of popping.
    current_gain: f32,
    /// Target linear gain `[0.0, 1.0]` (1.0 = 100%).
    target_gain: f32,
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
                current_gain: 0.0,
                target_gain: 1.0,
                muted: false,
            });
        src.jitter.push(packet);
    }

    /// Update per-peer volume (`0..=100` percent) and mute flag.
    pub fn set_volume(&mut self, peer_id: &str, percent: u16, muted: bool) {
        let gain = (f32::from(percent.min(MAX_VOLUME_PERCENT)) / 100.0).clamp(0.0, 1.0);
        let src = self
            .sources
            .entry(peer_id.to_owned())
            .or_insert_with(|| Source {
                jitter: JitterBuffer::new(),
                current_gain: 0.0,
                target_gain: gain,
                muted,
            });
        src.target_gain = gain;
        src.muted = muted;
    }

    /// Remove a peer source (e.g. on disconnect or opt-out).
    pub fn remove(&mut self, peer_id: &str) {
        self.sources.remove(peer_id);
    }

    pub fn active_sources(&self) -> usize {
        self.sources.len()
    }

    /// Fill `dst` (interleaved stereo f32) by mixing all active sources with
    /// per-frame gain ramping and a final brick-wall hearing-safety limiter.
    pub fn render(&mut self, dst: &mut [f32], output_sample_rate: u32) {
        dst.fill(0.0);
        let ramp_frames = (output_sample_rate.max(8_000) as f32 * GAIN_RAMP_SECONDS).max(1.0);
        let max_gain_step = 1.0 / ramp_frames;
        for src in self.sources.values_mut() {
            let target = if src.muted { 0.0 } else { src.target_gain };
            src.jitter.mix_into_ramped(
                dst,
                output_sample_rate,
                &mut src.current_gain,
                target,
                max_gain_step,
            );
        }
        apply_hearing_safety(dst);
    }
}

/// Sanitize NaN/Inf samples and apply soft-knee + brick-wall limiting so the
/// output stream can never blast full-scale clipping or corrupted spikes into
/// headphones.
pub fn apply_hearing_safety(samples: &mut [f32]) {
    const HEADROOM: f32 = SAFETY_CEILING - LIMITER_KNEE;
    for s in samples.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
            continue;
        }
        let a = s.abs();
        if a > LIMITER_KNEE {
            let excess = a - LIMITER_KNEE;
            let shaped =
                (LIMITER_KNEE + HEADROOM * (excess / (HEADROOM + excess))).min(SAFETY_CEILING);
            *s = shaped.copysign(*s);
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
    fn mixes_multiple_peers_with_soft_limiting_under_safety_ceiling() {
        let mut mixer = Mixer::new();
        let make = |seq, amp| AudioPacket {
            epoch: 1,
            seq,
            codec: Codec::Pcm16Le,
            flags: 0,
            payload: AudioPayload::Pcm(vec![f32_to_i16(amp); PACKET_I16_LEN]),
        };
        for seq in 1..=12 {
            mixer.push("pc-1", &make(seq, 0.75));
            mixer.push("pc-2", &make(seq, 0.75));
        }
        // Render 4 packets (~20 ms) so the 15 ms startup fade-in reaches unity gain.
        let mut out = vec![0.0f32; FRAME_SAMPLES * CHANNELS * 4];
        mixer.render(&mut out, 48_000);
        let sample = out[out.len() - 1];
        assert!(
            sample > LIMITER_KNEE && sample <= SAFETY_CEILING,
            "must stay within hearing-safety ceiling: {sample}"
        );
    }

    #[test]
    fn hearing_safety_blocks_nan_inf_and_caps_extreme_peaks() {
        let mut buf = [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            1000.0,
            -1000.0,
            0.5,
        ];
        apply_hearing_safety(&mut buf);
        assert_eq!(buf[0], 0.0);
        assert_eq!(buf[1], 0.0);
        assert_eq!(buf[2], 0.0);
        assert!(buf[3] <= SAFETY_CEILING && buf[3] > LIMITER_KNEE);
        assert!(buf[4] >= -SAFETY_CEILING && buf[4] < -LIMITER_KNEE);
        assert!((buf[5] - 0.5).abs() < 1e-6);
    }

    #[test]
    fn startup_fade_in_and_volume_changes_ramp_smoothly() {
        let mut mixer = Mixer::new();
        let make = |seq| AudioPacket {
            epoch: 1,
            seq,
            codec: Codec::Pcm16Le,
            flags: 0,
            payload: AudioPayload::Pcm(vec![f32_to_i16(0.5); PACKET_I16_LEN]),
        };
        for seq in 1..=10 {
            mixer.push("pc-1", &make(seq));
        }
        let mut out = vec![0.0f32; FRAME_SAMPLES * CHANNELS];
        mixer.render(&mut out, 48_000);
        // First sample must start near zero (smooth fade-in, no click/blast).
        assert!(
            out[0].abs() < 0.02,
            "expected gentle fade-in, got {}",
            out[0]
        );
        // Amplitude must monotonically rise across the 5 ms buffer.
        assert!(out[out.len() - 1] > out[0]);
    }
}
