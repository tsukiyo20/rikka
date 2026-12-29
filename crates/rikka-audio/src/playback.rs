//! Cross-platform low-latency audio playback via `cpal` (CoreAudio on macOS,
//! WASAPI Shared Mode on Windows).
use crate::AudioError;
use crate::mixer::Mixer;
use crate::protocol::{AudioPacket, CHANNELS, SAMPLE_RATE, f32_to_i16};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::{Arc, Mutex};

/// Handle to the active local playback stream. Dropping stops playback cleanly.
pub struct AudioPlayer {
    mixer: Arc<Mutex<Mixer>>,
    _stream: cpal::Stream,
    sample_rate: u32,
}

impl AudioPlayer {
    /// Open the system default output device and begin mixing incoming peer audio.
    pub fn start() -> Result<Self, AudioError> {
        Self::start_with_mixer(Arc::new(Mutex::new(Mixer::new())))
    }

    /// Open the system default output device backed by a caller-owned shared `Mixer`.
    pub fn start_with_mixer(mixer: Arc<Mutex<Mixer>>) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        let device = host
            .default_output_device()
            .ok_or(AudioError::NoOutputDevice)?;
        let default_cfg = device
            .default_output_config()
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let sample_format = default_cfg.sample_format();
        let channels = usize::from(default_cfg.channels()).max(1);
        let sample_rate = default_cfg.sample_rate().0;
        let config: cpal::StreamConfig = default_cfg.into();

        let mixer_cb = Arc::clone(&mixer);
        let err_fn = |err: cpal::StreamError| {
            tracing::warn!(error = %err, "audio playback stream error");
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                let mut stereo_buf = Vec::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [f32], _| {
                        let frames = data.len() / channels;
                        stereo_buf.resize(frames * CHANNELS, 0.0);
                        if let Ok(mut m) = mixer_cb.lock() {
                            m.render(&mut stereo_buf, sample_rate);
                        } else {
                            stereo_buf.fill(0.0);
                        }
                        write_channels_f32(&stereo_buf, data, channels);
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let mut stereo_buf = Vec::new();
                device.build_output_stream(
                    &config,
                    move |data: &mut [i16], _| {
                        let frames = data.len() / channels;
                        stereo_buf.resize(frames * CHANNELS, 0.0);
                        if let Ok(mut m) = mixer_cb.lock() {
                            m.render(&mut stereo_buf, sample_rate);
                        } else {
                            stereo_buf.fill(0.0);
                        }
                        write_channels_i16(&stereo_buf, data, channels);
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(AudioError::Device(format!(
                    "unsupported output sample format: {other:?}"
                )));
            }
        }
        .map_err(|e| AudioError::Device(e.to_string()))?;

        stream
            .play()
            .map_err(|e| AudioError::Device(e.to_string()))?;
        tracing::info!(
            sample_rate,
            channels,
            wire_rate = SAMPLE_RATE,
            "audio playback started"
        );
        Ok(Self {
            mixer,
            _stream: stream,
            sample_rate,
        })
    }

    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    pub fn push_packet(&self, peer_id: &str, packet: &AudioPacket) {
        if let Ok(mut m) = self.mixer.lock() {
            m.push(peer_id, packet);
        }
    }

    pub fn set_volume(&self, peer_id: &str, percent: u16, muted: bool) {
        if let Ok(mut m) = self.mixer.lock() {
            m.set_volume(peer_id, percent, muted);
        }
    }

    pub fn remove_peer(&self, peer_id: &str) {
        if let Ok(mut m) = self.mixer.lock() {
            m.remove(peer_id);
        }
    }
}

fn write_channels_f32(stereo: &[f32], out: &mut [f32], channels: usize) {
    if channels == CHANNELS {
        out.copy_from_slice(stereo);
        return;
    }
    for (frame_idx, dst) in out.chunks_exact_mut(channels).enumerate() {
        let l = stereo[frame_idx * CHANNELS];
        let r = stereo[frame_idx * CHANNELS + 1];
        if channels == 1 {
            dst[0] = (l + r) * 0.5;
        } else {
            dst[0] = l;
            dst[1] = r;
            for ch in dst.iter_mut().skip(2) {
                *ch = 0.0;
            }
        }
    }
}

fn write_channels_i16(stereo: &[f32], out: &mut [i16], channels: usize) {
    for (frame_idx, dst) in out.chunks_exact_mut(channels).enumerate() {
        let l = stereo[frame_idx * CHANNELS];
        let r = stereo[frame_idx * CHANNELS + 1];
        if channels == 1 {
            dst[0] = f32_to_i16((l + r) * 0.5);
        } else {
            dst[0] = f32_to_i16(l);
            dst[1] = f32_to_i16(r);
            for ch in dst.iter_mut().skip(2) {
                *ch = 0;
            }
        }
    }
}
