//! Adaptive jitter buffer with clock-drift-compensating linear resampling and
//! smooth packet-loss fade-out.
//!
//! Two independent PCs have crystal oscillators that typically drift by
//! 20–100 ppm (~1–5 samples/sec at 48 kHz). Without drift compensation, any
//! fixed-rate playback buffer inevitably overflows or underruns over tens of
//! minutes. We track the smoothed queue fill level around a low target depth
//! (default 20 ms = 4 packets) and nudge the resampling step by up to ±0.4%
//! (inaudible pitch shift) so the buffer stays centered indefinitely.
use crate::protocol::{AudioPacket, CHANNELS, FRAME_SAMPLES, i16_to_f32};
use std::collections::VecDeque;

/// Target jitter buffer depth in stereo frames (20 ms at 48 kHz = 960 frames).
pub const TARGET_DEPTH_FRAMES: usize = FRAME_SAMPLES * 4;

/// Maximum buffered frames before trimming oldest audio (100 ms = 4800 frames).
pub const MAX_DEPTH_FRAMES: usize = FRAME_SAMPLES * 20;

/// Maximum clock-drift rate adjustment (±0.4%, imperceptible pitch shift).
const MAX_DRIFT_RATIO: f64 = 0.004;

pub struct JitterBuffer {
    epoch: u16,
    last_seq: Option<u32>,
    /// Interleaved stereo f32 samples queued for playback.
    queue: VecDeque<f32>,
    /// Fractional read cursor inside the current stereo frame `[0.0, 1.0)`.
    frac: f64,
    /// Last output stereo pair for linear interpolation and PLC fade-out.
    prev: [f32; CHANNELS],
    /// True while waiting for initial prefill after startup or silence/underrun.
    priming: bool,
    /// Exponentially smoothed fill level in stereo frames.
    smoothed_fill: f64,
    /// Total underrun frames (for diagnostics).
    pub underruns: u64,
    /// Total trimmed overflow frames (for diagnostics).
    pub overflows: u64,
    /// Total dropped/out-of-order packets (for diagnostics).
    pub dropped_packets: u64,
}

impl Default for JitterBuffer {
    fn default() -> Self {
        Self::new()
    }
}

impl JitterBuffer {
    pub fn new() -> Self {
        Self {
            epoch: 0,
            last_seq: None,
            queue: VecDeque::with_capacity(MAX_DEPTH_FRAMES * CHANNELS),
            frac: 0.0,
            prev: [0.0; CHANNELS],
            priming: true,
            smoothed_fill: TARGET_DEPTH_FRAMES as f64,
            underruns: 0,
            overflows: 0,
            dropped_packets: 0,
        }
    }

    pub fn reset(&mut self) {
        self.queue.clear();
        self.frac = 0.0;
        self.prev = [0.0; CHANNELS];
        self.priming = true;
        self.smoothed_fill = TARGET_DEPTH_FRAMES as f64;
        self.last_seq = None;
    }

    /// Current buffered audio in stereo frames.
    pub fn buffered_frames(&self) -> usize {
        self.queue.len() / CHANNELS
    }

    /// Push a decoded audio packet into the jitter buffer.
    pub fn push(&mut self, packet: &AudioPacket) {
        if packet.epoch != self.epoch {
            self.epoch = packet.epoch;
            self.reset();
        }
        if let Some(prev_seq) = self.last_seq {
            let delta = packet.seq.wrapping_sub(prev_seq);
            if delta == 0 || delta > 0x8000_0000 {
                // Duplicate or late out-of-order packet.
                self.dropped_packets += 1;
                return;
            }
            // Insert bounded silence for small gaps (1..=3 missing packets) so
            // playback continuity stays aligned; larger gaps re-prime cleanly.
            if delta > 1 && delta <= 4 && !self.priming {
                let missing_frames = ((delta - 1) as usize) * FRAME_SAMPLES;
                self.push_fade_silence(missing_frames);
            } else if delta > 4 {
                self.priming = true;
                self.queue.clear();
                self.frac = 0.0;
            }
        }
        self.last_seq = Some(packet.seq);

        if packet.is_silence() {
            // DTX silence packet: let any queued tail drain naturally, then
            // remain idle without accumulating delay.
            if self.buffered_frames() == 0 {
                self.priming = true;
            }
            return;
        }

        for &s in &packet.samples {
            self.queue.push_back(i16_to_f32(s));
        }

        // Prevent latency runaway if the OS stalled the playback callback.
        let excess = self.buffered_frames().saturating_sub(MAX_DEPTH_FRAMES);
        if excess > 0 {
            self.queue.drain(..excess * CHANNELS);
            self.overflows += excess as u64;
        }
    }

    fn push_fade_silence(&mut self, frames: usize) {
        for i in 0..frames {
            let decay = 1.0 - (i as f32 / frames.max(1) as f32);
            self.queue.push_back(self.prev[0] * decay * 0.25);
            self.queue.push_back(self.prev[1] * decay * 0.25);
        }
    }

    /// Pull `out_frames` stereo frames at `output_sample_rate` (adding into `dst`
    /// multiplied by `gain`).
    pub fn mix_into(&mut self, dst: &mut [f32], output_sample_rate: u32, gain: f32) {
        let out_frames = dst.len() / CHANNELS;
        if out_frames == 0 || output_sample_rate == 0 {
            return;
        }

        if self.priming {
            if self.buffered_frames() < TARGET_DEPTH_FRAMES {
                // Fade residual previous sample smoothly to zero to avoid clicks.
                for frame in dst.as_chunks_mut::<CHANNELS>().0 {
                    self.prev[0] *= 0.92;
                    self.prev[1] *= 0.92;
                    frame[0] += self.prev[0] * gain;
                    frame[1] += self.prev[1] * gain;
                }
                return;
            }
            self.priming = false;
            self.smoothed_fill = self.buffered_frames() as f64;
        }

        // Update smoothed fill level and compute drift-compensated step ratio.
        let fill = self.buffered_frames() as f64;
        self.smoothed_fill = self.smoothed_fill * 0.96 + fill * 0.04;
        let error = (self.smoothed_fill - TARGET_DEPTH_FRAMES as f64) / TARGET_DEPTH_FRAMES as f64;
        let drift_adjust = (error * 0.002).clamp(-MAX_DRIFT_RATIO, MAX_DRIFT_RATIO);
        let base_ratio = f64::from(crate::protocol::SAMPLE_RATE) / f64::from(output_sample_rate);
        let step = base_ratio * (1.0 + drift_adjust);

        for frame in dst.as_chunks_mut::<CHANNELS>().0 {
            // Advance whole frames consumed by `self.frac`.
            while self.frac >= 1.0 {
                if self.queue.len() >= CHANNELS {
                    self.prev[0] = self.queue.pop_front().unwrap_or(0.0);
                    self.prev[1] = self.queue.pop_front().unwrap_or(0.0);
                } else {
                    break;
                }
                self.frac -= 1.0;
            }

            if self.queue.len() < CHANNELS {
                // Underrun: fade smoothly toward zero and re-prime on next audio.
                self.underruns += 1;
                self.prev[0] *= 0.92;
                self.prev[1] *= 0.92;
                frame[0] += self.prev[0] * gain;
                frame[1] += self.prev[1] * gain;
                self.priming = true;
                self.frac = 0.0;
                continue;
            }

            let next_l = self.queue[0];
            let next_r = self.queue[1];
            let t = self.frac as f32;
            let l = self.prev[0] + (next_l - self.prev[0]) * t;
            let r = self.prev[1] + (next_r - self.prev[1]) * t;
            frame[0] += l * gain;
            frame[1] += r * gain;
            self.frac += step;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::{Codec, PACKET_I16_LEN, f32_to_i16};

    fn tone_packet(epoch: u16, seq: u32, amp: f32) -> AudioPacket {
        let s = f32_to_i16(amp);
        AudioPacket {
            epoch,
            seq,
            codec: Codec::Pcm16Le,
            flags: 0,
            samples: vec![s; PACKET_I16_LEN],
        }
    }

    #[test]
    fn primes_to_target_depth_and_plays_cleanly() {
        let mut jb = JitterBuffer::new();
        for seq in 1..=4 {
            jb.push(&tone_packet(1, seq, 0.5));
        }
        assert_eq!(jb.buffered_frames(), TARGET_DEPTH_FRAMES);

        let mut out = vec![0.0f32; FRAME_SAMPLES * CHANNELS];
        jb.mix_into(&mut out, 48_000, 1.0);
        // After priming, output should converge close to 0.5.
        let tail = out[out.len() - 2];
        assert!((tail - 0.5).abs() < 0.05, "expected ~0.5, got {tail}");
        assert_eq!(jb.underruns, 0);
    }

    #[test]
    fn compensates_clock_drift_without_runaway_or_underrun() {
        let mut jb = JitterBuffer::new();
        // Simulate 4000 packets (~20 seconds) where sender runs +100 ppm faster.
        let mut out = vec![0.0f32; FRAME_SAMPLES * CHANNELS];
        for seq in 1..=4000u32 {
            jb.push(&tone_packet(1, seq, 0.25));
            out.fill(0.0);
            // Pull at 47_995 Hz (sender is ~104 ppm faster than receiver).
            jb.mix_into(&mut out, 47_995, 1.0);
        }
        assert_eq!(jb.overflows, 0);
        assert_eq!(jb.underruns, 0);
        assert!(
            jb.buffered_frames() < MAX_DEPTH_FRAMES,
            "buffer stayed bounded: {}",
            jb.buffered_frames()
        );
    }
}
