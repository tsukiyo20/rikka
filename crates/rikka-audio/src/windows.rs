//! Windows zero-driver system audio capture via WASAPI Loopback (`cpal`).
use crate::AudioError;
use crate::capture::{FramePacker, push_i16};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};

pub fn is_supported() -> bool {
    true
}

/// Handle to the active Windows WASAPI Loopback stream. Dropping stops capture.
pub struct SystemAudioCapture {
    _stream: cpal::Stream,
}

impl SystemAudioCapture {
    /// Start capturing the default Windows output device via WASAPI loopback.
    pub fn start(
        epoch: u16,
        codec: Arc<AtomicU8>,
        on_packet: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        let host = cpal::default_host();
        // In cpal's WASAPI backend, opening an *input* stream on an *output*
        // device automatically enables `AUDCLNT_STREAMFLAGS_LOOPBACK`.
        let device = host
            .default_output_device()
            .ok_or(AudioError::NoOutputDevice)?;
        let default_cfg = device
            .default_output_config()
            .map_err(|e| AudioError::Device(e.to_string()))?;
        let sample_format = default_cfg.sample_format();
        let in_rate = default_cfg.sample_rate().0;
        let in_channels = usize::from(default_cfg.channels()).max(1);
        let config: cpal::StreamConfig = default_cfg.into();

        let packer = Arc::new(Mutex::new(FramePacker::with_codec(
            in_rate,
            in_channels,
            epoch,
            codec,
        )));
        let cb = Arc::new(on_packet);
        let err_fn = |err: cpal::StreamError| {
            tracing::warn!(error = %err, "Windows WASAPI loopback stream error");
        };

        let stream = match sample_format {
            cpal::SampleFormat::F32 => {
                let packer = Arc::clone(&packer);
                let cb = Arc::clone(&cb);
                device.build_input_stream(
                    &config,
                    move |data: &[f32], _| {
                        if let Ok(mut p) = packer.lock() {
                            p.push_f32(data, |pkt| cb(pkt));
                        }
                    },
                    err_fn,
                    None,
                )
            }
            cpal::SampleFormat::I16 => {
                let packer = Arc::clone(&packer);
                let cb = Arc::clone(&cb);
                device.build_input_stream(
                    &config,
                    move |data: &[i16], _| {
                        if let Ok(mut p) = packer.lock() {
                            push_i16(&mut p, data, |pkt| cb(pkt));
                        }
                    },
                    err_fn,
                    None,
                )
            }
            other => {
                return Err(AudioError::Device(format!(
                    "unsupported WASAPI loopback sample format: {other:?}"
                )));
            }
        }
        .map_err(|e| AudioError::Device(e.to_string()))?;

        stream
            .play()
            .map_err(|e| AudioError::Device(e.to_string()))?;
        tracing::info!(
            in_rate,
            in_channels,
            "Windows WASAPI loopback capture started"
        );
        Ok(Self { _stream: stream })
    }
}
