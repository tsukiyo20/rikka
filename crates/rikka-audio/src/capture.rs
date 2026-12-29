//! Captures arbitrary-rate/channel interleaved `f32` audio, resamples to 48 kHz
//! stereo, slices into 5 ms frames, applies DTX silence suppression, and emits
//! encoded QUIC datagram packets (pure-Rust Opus or lossless PCM16LE).
use crate::protocol::{
    AudioPacket, AudioPayload, CHANNELS, Codec, FLAG_SILENCE, FRAME_SAMPLES, MAX_OPUS_PAYLOAD_LEN,
    MAX_PACKET_LEN, OPUS_BITRATE_BPS, PACKET_I16_LEN, SAMPLE_RATE, f32_to_i16, is_silent_f32,
};
use rusty_opus::{Application, OpusEncoder};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};

/// Consecutive silent frames before suppressing further packets (hangover = 200 ms).
const DTX_HANGOVER_PACKETS: u32 = 40;

pub struct FramePacker {
    in_rate: u32,
    in_channels: usize,
    epoch: u16,
    seq: u32,
    /// Shared active codec selector (`Codec::Opus` or `Codec::Pcm16Le`) so mode
    /// changes take effect immediately without restarting OS audio capture.
    codec: Arc<AtomicU8>,
    /// Fractional input frame cursor for linear resampling to 48 kHz.
    pos: f64,
    prev: [f32; CHANNELS],
    /// Accumulated 48 kHz stereo `f32` samples waiting to form a 5 ms frame.
    pending: Vec<f32>,
    silent_run: u32,
    encode_buf: Vec<u8>,
    opus_buf: [u8; MAX_OPUS_PAYLOAD_LEN],
    opus_encoder: Option<OpusEncoder>,
}

impl FramePacker {
    pub fn new(in_rate: u32, in_channels: usize, epoch: u16) -> Self {
        Self::with_codec(
            in_rate,
            in_channels,
            epoch,
            Arc::new(AtomicU8::new(Codec::Pcm16Le as u8)),
        )
    }

    pub fn with_codec(in_rate: u32, in_channels: usize, epoch: u16, codec: Arc<AtomicU8>) -> Self {
        Self {
            in_rate: in_rate.max(8_000),
            in_channels: in_channels.max(1),
            epoch,
            seq: 0,
            codec,
            pos: 0.0,
            prev: [0.0; CHANNELS],
            pending: Vec::with_capacity(PACKET_I16_LEN * 2),
            silent_run: DTX_HANGOVER_PACKETS,
            encode_buf: Vec::with_capacity(MAX_PACKET_LEN),
            opus_buf: [0u8; MAX_OPUS_PAYLOAD_LEN],
            opus_encoder: None,
        }
    }

    fn active_codec(&self) -> Codec {
        Codec::from_byte(self.codec.load(Ordering::Relaxed)).unwrap_or(Codec::Pcm16Le)
    }

    /// Feed interleaved `f32` samples from the OS audio callback and invoke
    /// `emit` with each ready wire datagram.
    pub fn push_f32(&mut self, interleaved: &[f32], mut emit: impl FnMut(&[u8])) {
        let frames = interleaved.len() / self.in_channels;
        if frames == 0 {
            return;
        }
        let in_channels = self.in_channels;
        let sample_at = |frame_idx: usize| -> [f32; CHANNELS] {
            let base = frame_idx * in_channels;
            let l = interleaved[base];
            let r = if in_channels >= 2 {
                interleaved[base + 1]
            } else {
                l
            };
            [l, r]
        };

        if self.in_rate == SAMPLE_RATE {
            for f in 0..frames {
                let pair = sample_at(f);
                self.pending.push(pair[0]);
                self.pending.push(pair[1]);
                self.flush_packets(&mut emit);
            }
            self.prev = sample_at(frames - 1);
            return;
        }

        // Linear resample from `self.in_rate` -> 48 kHz.
        let step = f64::from(self.in_rate) / f64::from(SAMPLE_RATE);
        while self.pos < frames as f64 {
            let idx = self.pos.floor() as isize;
            let frac = (self.pos - self.pos.floor()) as f32;
            let a = if idx <= 0 {
                self.prev
            } else {
                sample_at((idx - 1) as usize)
            };
            let b = sample_at((idx as usize).min(frames - 1));
            self.pending.push(a[0] + (b[0] - a[0]) * frac);
            self.pending.push(a[1] + (b[1] - a[1]) * frac);
            self.pos += step;
            self.flush_packets(&mut emit);
        }
        self.pos -= frames as f64;
        self.prev = sample_at(frames - 1);
    }

    fn flush_packets(&mut self, emit: &mut impl FnMut(&[u8])) {
        while self.pending.len() >= PACKET_I16_LEN {
            let silent = is_silent_f32(&self.pending[..PACKET_I16_LEN]);
            self.seq = self.seq.wrapping_add(1);
            if silent {
                self.silent_run = self.silent_run.saturating_add(1);
                if self.silent_run == DTX_HANGOVER_PACKETS {
                    // Emit one final silence marker so the receiver drains cleanly.
                    let pkt = AudioPacket {
                        epoch: self.epoch,
                        seq: self.seq,
                        codec: self.active_codec(),
                        flags: FLAG_SILENCE,
                        payload: AudioPayload::Silence,
                    };
                    pkt.encode(&mut self.encode_buf);
                    emit(&self.encode_buf);
                } else if self.silent_run < DTX_HANGOVER_PACKETS {
                    self.emit_frame(emit);
                }
            } else {
                self.silent_run = 0;
                self.emit_frame(emit);
            }
            self.pending.drain(..PACKET_I16_LEN);
        }
    }

    fn emit_frame(&mut self, emit: &mut impl FnMut(&[u8])) {
        match self.active_codec() {
            Codec::Opus => {
                if !self.emit_opus(emit) {
                    self.emit_pcm(emit);
                }
            }
            Codec::Pcm16Le => self.emit_pcm(emit),
        }
    }

    fn emit_opus(&mut self, emit: &mut impl FnMut(&[u8])) -> bool {
        if self.opus_encoder.is_none() {
            match OpusEncoder::new(
                SAMPLE_RATE as i32,
                CHANNELS,
                Application::RestrictedLowDelay,
            ) {
                Ok(mut enc) => {
                    enc.bitrate_bps = OPUS_BITRATE_BPS;
                    enc.complexity = 5;
                    self.opus_encoder = Some(enc);
                }
                Err(err) => {
                    tracing::warn!(error = ?err, "failed to initialize pure-Rust Opus encoder; falling back to PCM");
                    return false;
                }
            }
        }
        let Some(enc) = self.opus_encoder.as_mut() else {
            return false;
        };
        let Ok(len) = enc.encode(
            &self.pending[..PACKET_I16_LEN],
            FRAME_SAMPLES,
            &mut self.opus_buf,
        ) else {
            return false;
        };
        if len == 0 || len > MAX_OPUS_PAYLOAD_LEN {
            return false;
        }
        let pkt = AudioPacket {
            epoch: self.epoch,
            seq: self.seq,
            codec: Codec::Opus,
            flags: 0,
            payload: AudioPayload::Opus(self.opus_buf[..len].to_vec()),
        };
        pkt.encode(&mut self.encode_buf);
        emit(&self.encode_buf);
        true
    }

    fn emit_pcm(&mut self, emit: &mut impl FnMut(&[u8])) {
        let samples: Vec<i16> = self.pending[..PACKET_I16_LEN]
            .iter()
            .copied()
            .map(f32_to_i16)
            .collect();
        let pkt = AudioPacket {
            epoch: self.epoch,
            seq: self.seq,
            codec: Codec::Pcm16Le,
            flags: 0,
            payload: AudioPayload::Pcm(samples),
        };
        pkt.encode(&mut self.encode_buf);
        emit(&self.encode_buf);
    }
}

/// Convenience helper for converting interleaved `i16` input into `f32` frames.
pub fn push_i16(packer: &mut FramePacker, interleaved: &[i16], emit: impl FnMut(&[u8])) {
    let mut tmp = Vec::with_capacity(interleaved.len());
    for &s in interleaved {
        tmp.push(f32::from(s) / 32768.0);
    }
    packer.push_f32(&tmp, emit);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protocol::FRAME_SAMPLES;

    #[test]
    fn resamples_44100_to_48000_and_suppresses_sustained_silence() {
        let mut packer = FramePacker::new(44_100, 2, 1);
        let mut packets = Vec::new();
        // Feed 100 ms of audible signal at 44.1 kHz (4410 stereo frames).
        let audible = vec![0.25f32; 4410 * 2];
        packer.push_f32(&audible, |bytes| packets.push(bytes.to_vec()));
        // 100 ms at 5 ms/packet => ~20 packets.
        assert!((18..=21).contains(&packets.len()), "got {}", packets.len());
        let first = AudioPacket::decode(&packets[0]).expect("valid pcm");
        assert!(!first.is_silence());
        assert!(matches!(first.payload, AudioPayload::Pcm(ref s) if s.len() == PACKET_I16_LEN));

        // Now feed 500 ms of silence (100 packets worth) -> DTX stops sending after hangover
        // (+ up to 1 boundary transition frame from linear interpolation).
        packets.clear();
        let silent = vec![0.0f32; 4410 * 5 * 2];
        packer.push_f32(&silent, |bytes| packets.push(bytes.to_vec()));
        assert!(
            (DTX_HANGOVER_PACKETS as usize..=DTX_HANGOVER_PACKETS as usize + 1)
                .contains(&packets.len()),
            "expected hangover packets, got {}",
            packets.len()
        );
        let last = AudioPacket::decode(packets.last().unwrap()).expect("valid dtx");
        assert!(last.is_silence());

        // Additional silence emits zero packets (0 bandwidth when idle).
        packets.clear();
        packer.push_f32(&silent, |bytes| packets.push(bytes.to_vec()));
        assert!(packets.is_empty());
    }

    #[test]
    fn exact_48khz_frame_boundaries_produce_expected_count() {
        let mut packer = FramePacker::new(48_000, 2, 2);
        let mut count = 0usize;
        let input = vec![0.1f32; FRAME_SAMPLES * 2 * 3];
        packer.push_f32(&input, |_| count += 1);
        assert_eq!(count, 3);
    }

    #[test]
    fn opus_mode_compresses_5ms_frames_and_switches_live_to_pcm() {
        let codec = Arc::new(AtomicU8::new(Codec::Opus as u8));
        let mut packer = FramePacker::with_codec(48_000, 2, 1, Arc::clone(&codec));
        let mut opus_packets = Vec::new();
        // 440 Hz stereo sine wave for 50 ms (10 frames).
        let mut tone = Vec::with_capacity(FRAME_SAMPLES * CHANNELS * 10);
        for i in 0..(FRAME_SAMPLES * 10) {
            let s =
                (2.0 * std::f32::consts::PI * 440.0 * i as f32 / SAMPLE_RATE as f32).sin() * 0.4;
            tone.push(s);
            tone.push(s);
        }
        packer.push_f32(&tone, |bytes| opus_packets.push(bytes.to_vec()));
        assert_eq!(opus_packets.len(), 10);
        for raw in &opus_packets {
            assert!(
                raw.len() < 200,
                "expected compact ~128kbps Opus packet, got {} bytes",
                raw.len()
            );
            let pkt = AudioPacket::decode(raw).expect("valid opus packet");
            assert_eq!(pkt.codec, Codec::Opus);
            assert!(matches!(pkt.payload, AudioPayload::Opus(ref b) if !b.is_empty()));
        }

        // Switch live to lossless PCM without restarting packer.
        codec.store(Codec::Pcm16Le as u8, Ordering::Relaxed);
        let mut pcm_packets = Vec::new();
        packer.push_f32(&tone[..FRAME_SAMPLES * CHANNELS], |bytes| {
            pcm_packets.push(bytes.to_vec());
        });
        assert_eq!(pcm_packets.len(), 1);
        let pkt = AudioPacket::decode(&pcm_packets[0]).expect("valid pcm packet");
        assert_eq!(pkt.codec, Codec::Pcm16Le);
        assert!(matches!(pkt.payload, AudioPayload::Pcm(ref s) if s.len() == PACKET_I16_LEN));
    }
}
