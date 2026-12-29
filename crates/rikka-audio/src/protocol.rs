//! Compact QUIC-datagram audio packet format.
//!
//! Designed for LAN ultra-low-latency streaming with dual codec modes:
//! - Magic byte `AUDIO_MAGIC` (`0xA1`) cleanly separates audio datagrams from
//!   input motion datagrams on a shared QUIC connection.
//! - `Codec::Opus` (`2`, default): 5 ms 48 kHz stereo CELT (~128 kbps, ~90 B/pkt)
//!   via pure-Rust `rusty-opus` with built-in packet-loss concealment (PLC).
//! - `Codec::Pcm16Le` (`1`, lossless): 5 ms 48 kHz stereo 16-bit PCM (960 B + 12 B
//!   header = 972 B/pkt), zero codec latency, fits inside a single 1200 B QUIC MTU.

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

/// Maximum wire payload bytes allowed for a single 5 ms Opus frame.
pub const MAX_OPUS_PAYLOAD_LEN: usize = 512;

/// Target Opus bitrate for LAN high-fidelity low-latency audio (~128 kbps).
pub const OPUS_BITRATE_BPS: i32 = 128_000;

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
    /// Pure-Rust Opus 48 kHz stereo 5 ms CELT frame (~128 kbps).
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

/// Wire payload carried by an [`AudioPacket`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AudioPayload {
    /// DTX silence marker (no audio bytes transmitted).
    Silence,
    /// Interleaved stereo `i16` samples (`PACKET_I16_LEN` entries).
    Pcm(Vec<i16>),
    /// Raw Opus encoded frame bytes (5 ms @ 48 kHz stereo).
    Opus(Vec<u8>),
}

/// Decoded audio datagram header + payload.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AudioPacket {
    /// Session epoch so stale packets from a previous start/stop cycle are dropped.
    pub epoch: u16,
    /// Monotonic 5 ms frame sequence number (wrapping u32).
    pub seq: u32,
    pub codec: Codec,
    pub flags: u8,
    pub payload: AudioPayload,
}

impl AudioPacket {
    pub fn is_silence(&self) -> bool {
        self.flags & FLAG_SILENCE != 0 || matches!(self.payload, AudioPayload::Silence)
    }

    /// Encode an audio packet (PCM, Opus, or DTX silence) into `out`.
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.clear();
        let (flags, payload_len) = match &self.payload {
            AudioPayload::Silence => (self.flags | FLAG_SILENCE, 0),
            AudioPayload::Pcm(samples) if self.flags & FLAG_SILENCE == 0 => {
                (self.flags, samples.len() * 2)
            }
            AudioPayload::Opus(bytes) if self.flags & FLAG_SILENCE == 0 => {
                (self.flags, bytes.len())
            }
            _ => (self.flags | FLAG_SILENCE, 0),
        };
        out.reserve(HEADER_LEN + payload_len);
        out.push(AUDIO_MAGIC);
        out.push(self.codec as u8);
        out.push(flags);
        out.push(0); // reserved
        out.extend_from_slice(&self.epoch.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&(payload_len as u16).to_le_bytes());
        if flags & FLAG_SILENCE == 0 {
            match &self.payload {
                AudioPayload::Pcm(samples) => {
                    for &s in samples {
                        out.extend_from_slice(&s.to_le_bytes());
                    }
                }
                AudioPayload::Opus(bytes) => {
                    out.extend_from_slice(bytes);
                }
                AudioPayload::Silence => {}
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
                payload: AudioPayload::Silence,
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
                    payload: AudioPayload::Pcm(samples),
                })
            }
            Codec::Opus => {
                if payload_len == 0 || payload_len > MAX_OPUS_PAYLOAD_LEN {
                    return None;
                }
                Some(Self {
                    epoch,
                    seq,
                    codec,
                    flags,
                    payload: AudioPayload::Opus(bytes[HEADER_LEN..].to_vec()),
                })
            }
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
            payload: AudioPayload::Pcm(samples),
        };
        let mut buf = Vec::new();
        pkt.encode(&mut buf);
        assert_eq!(buf.len(), MAX_PACKET_LEN);
        assert!(
            buf.len() < 1200,
            "must fit inside standard QUIC datagram MTU"
        );
        let decoded = AudioPacket::decode(&buf).expect("valid pcm packet");
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn opus_packet_round_trips_compactly() {
        let opus_frame = vec![0xFC, 0x01, 0x02, 0x03, 0x04, 0x05];
        let pkt = AudioPacket {
            epoch: 2,
            seq: 123,
            codec: Codec::Opus,
            flags: 0,
            payload: AudioPayload::Opus(opus_frame.clone()),
        };
        let mut buf = Vec::new();
        pkt.encode(&mut buf);
        assert_eq!(buf.len(), HEADER_LEN + opus_frame.len());
        let decoded = AudioPacket::decode(&buf).expect("valid opus packet");
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn silence_dtx_packet_is_header_only() {
        let pkt = AudioPacket {
            epoch: 3,
            seq: 99,
            codec: Codec::Opus,
            flags: FLAG_SILENCE,
            payload: AudioPayload::Silence,
        };
        let mut buf = Vec::new();
        pkt.encode(&mut buf);
        assert_eq!(buf.len(), HEADER_LEN);
        let decoded = AudioPacket::decode(&buf).expect("valid silence packet");
        assert!(decoded.is_silence());
        assert_eq!(decoded.payload, AudioPayload::Silence);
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

        // Empty non-silence Opus payload is rejected.
        let mut empty_opus = vec![0u8; HEADER_LEN];
        empty_opus[0] = AUDIO_MAGIC;
        empty_opus[1] = Codec::Opus as u8;
        assert!(AudioPacket::decode(&empty_opus).is_none());
    }
}
