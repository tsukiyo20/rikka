//! Compact QUIC-datagram audio packet format.
//!
//! Designed for LAN ultra-low-latency streaming:
//! - Magic byte `AUDIO_MAGIC` (`0xA1`) cleanly separates audio datagrams from
//!   input motion datagrams on a shared QUIC connection.
//! - Codec byte (`Codec::Pcm16Le` = `1`, reserved `Codec::Opus` = `2`) lets
//!   future releases add compressed codecs without breaking framing.
//! - 5 ms stereo 48 kHz 16-bit PCM = 240 frames * 2 channels * 2 bytes = 960 B,
//!   so header (12 B) + payload (960 B) = 972 B fits safely inside a single
//!   1200-byte QUIC datagram MTU with zero fragmentation and zero codec latency.

/// First byte of every audio QUIC datagram (disjoint from `rikka-input` frame tags).
pub const AUDIO_MAGIC: u8 = 0xA1;

/// Standard wire sample rate (48 kHz, matches CoreAudio / WASAPI / Opus).
pub const SAMPLE_RATE: u32 = 48_000;

/// Stereo output channels.
pub const CHANNELS: usize = 2;

/// Number of stereo frames per 5 ms packet (48_000 * 0.005 = 240).
pub const FRAME_SAMPLES: usize = 240;

/// Interleaved `i16` sample count per 5 ms stereo packet (480 samples = 960 bytes).
pub const PACKET_I16_LEN: usize = FRAME_SAMPLES * CHANNELS;

/// Byte length of the fixed packet header.
pub const HEADER_LEN: usize = 12;

/// Byte length of a full PCM16LE 5 ms stereo payload.
pub const PCM_PAYLOAD_LEN: usize = PACKET_I16_LEN * 2;

/// Maximum wire packet length (header + 5 ms stereo PCM16LE).
pub const MAX_PACKET_LEN: usize = HEADER_LEN + PCM_PAYLOAD_LEN;

/// Packet flag: sender detected silence (DTX keepalive, payload is empty).
pub const FLAG_SILENCE: u8 = 0x01;

/// Default RMS threshold (in normalized `[-1.0, 1.0]` amplitude) below which a
/// frame is classified as silence for DTX suppression (~ -66 dBFS).
pub const DTX_SILENCE_THRESHOLD: f32 = 0.0005;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u8)]
pub enum Codec {
    /// Uncompressed 48 kHz stereo signed 16-bit little-endian PCM.
    Pcm16Le = 1,
    /// Reserved for future Opus support.
    Opus = 2,
}

impl Codec {
    pub fn from_byte(b: u8) -> Option<Self> {
        match b {
            1 => Some(Self::Pcm16Le),
            2 => Some(Self::Opus),
            _ => None,
        }
    }
}

/// Decoded audio datagram header + PCM payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPacket {
    /// Session epoch so stale packets from a previous start/stop cycle are dropped.
    pub epoch: u16,
    /// Monotonic 5 ms frame sequence number (wrapping u32).
    pub seq: u32,
    pub codec: Codec,
    pub flags: u8,
    /// Interleaved stereo `i16` samples (`PACKET_I16_LEN` for PCM, empty for silence DTX).
    pub samples: Vec<i16>,
}

impl AudioPacket {
    pub fn is_silence(&self) -> bool {
        self.flags & FLAG_SILENCE != 0
    }

    /// Encode a 5 ms stereo PCM packet (or silence DTX packet) into `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        let payload_len = if self.is_silence() {
            0
        } else {
            self.samples.len() * 2
        };
        out.reserve(HEADER_LEN + payload_len);
        out.push(AUDIO_MAGIC);
        out.push(self.codec as u8);
        out.push(self.flags);
        out.push(0); // reserved
        out.extend_from_slice(&self.epoch.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&(payload_len as u16).to_le_bytes());
        if !self.is_silence() {
            for &s in &self.samples {
                out.extend_from_slice(&s.to_le_bytes());
            }
        }
    }

    /// Decode a wire datagram into an `AudioPacket`. Returns `None` on invalid
    /// magic, unsupported codec, or truncated/oversized payload.
    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_LEN || bytes.len() > MAX_PACKET_LEN || bytes[0] != AUDIO_MAGIC {
            return None;
        }
        let codec = Codec::from_byte(bytes[1])?;
        let flags = bytes[2];
        let epoch = u16::from_le_bytes([bytes[4], bytes[5]]);
        let seq = u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]);
        let payload_len = usize::from(u16::from_le_bytes([bytes[10], bytes[11]]));
        if bytes.len() != HEADER_LEN + payload_len {
            return None;
        }
        if flags & FLAG_SILENCE != 0 {
            if payload_len != 0 {
                return None;
            }
            return Some(Self {
                epoch,
                seq,
                codec,
                flags,
                samples: Vec::new(),
            });
        }
        match codec {
            Codec::Pcm16Le => {
                if payload_len != PCM_PAYLOAD_LEN {
                    return None;
                }
                let mut samples = Vec::with_capacity(PACKET_I16_LEN);
                for chunk in bytes[HEADER_LEN..].as_chunks::<2>().0 {
                    samples.push(i16::from_le_bytes([chunk[0], chunk[1]]));
                }
                Some(Self {
                    epoch,
                    seq,
                    codec,
                    flags,
                    samples,
                })
            }
            Codec::Opus => None,
        }
    }
}

/// Returns true if an interleaved float32 frame is effectively silent for DTX.
pub fn is_silent_f32(samples: &[f32]) -> bool {
    if samples.is_empty() {
        return true;
    }
    let peak = samples.iter().fold(0.0f32, |acc, &s| acc.max(s.abs()));
    peak < DTX_SILENCE_THRESHOLD
}

/// Convert clamped `f32` sample in `[-1.0, 1.0]` to signed 16-bit PCM.
#[inline]
pub fn f32_to_i16(sample: f32) -> i16 {
    let clamped = sample.clamp(-1.0, 1.0);
    (clamped * 32767.0).round() as i16
}

/// Convert signed 16-bit PCM sample to `f32` in `[-1.0, 1.0]`.
#[inline]
pub fn i16_to_f32(sample: i16) -> f32 {
    f32::from(sample) / 32768.0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pcm_packet_round_trips_within_quic_mtu() {
        let samples: Vec<i16> = (0..PACKET_I16_LEN)
            .map(|i| ((i as i32 * 137) % 65535 - 32768) as i16)
            .collect();
        let pkt = AudioPacket {
            epoch: 7,
            seq: 42_000,
            codec: Codec::Pcm16Le,
            flags: 0,
            samples: samples.clone(),
        };
        let mut buf = Vec::new();
        pkt.encode(&mut buf);
        assert_eq!(buf.len(), MAX_PACKET_LEN);
        assert!(
            buf.len() < 1200,
            "must fit inside standard QUIC datagram MTU"
        );
        let decoded = AudioPacket::decode(&buf).expect("valid packet");
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn silence_dtx_packet_is_header_only() {
        let pkt = AudioPacket {
            epoch: 3,
            seq: 99,
            codec: Codec::Pcm16Le,
            flags: FLAG_SILENCE,
            samples: vec![1, 2, 3],
        };
        let mut buf = Vec::new();
        pkt.encode(&mut buf);
        assert_eq!(buf.len(), HEADER_LEN);
        let decoded = AudioPacket::decode(&buf).expect("valid silence packet");
        assert!(decoded.is_silence());
        assert!(decoded.samples.is_empty());
        assert_eq!(decoded.epoch, 3);
        assert_eq!(decoded.seq, 99);
    }

    #[test]
    fn rejects_invalid_magic_or_truncated_payload() {
        let mut buf = vec![0u8; MAX_PACKET_LEN];
        buf[0] = 0x01; // not AUDIO_MAGIC
        assert!(AudioPacket::decode(&buf).is_none());

        buf[0] = AUDIO_MAGIC;
        buf[1] = Codec::Pcm16Le as u8;
        buf[10..12].copy_from_slice(&(PCM_PAYLOAD_LEN as u16).to_le_bytes());
        assert!(AudioPacket::decode(&buf[..MAX_PACKET_LEN - 4]).is_none());
    }
}
