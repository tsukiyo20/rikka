//! Windows zero-driver system audio capture via WASAPI Loopback (`cpal`).
use crate::AudioError;
use crate::capture::{FramePacker, push_i16};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{IMMDeviceEnumerator, MMDeviceEnumerator, eConsole, eRender};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoUninitialize,
};

pub fn is_supported() -> bool {
    true
}

/// RAII guard that temporarily lowers the default Windows playback endpoint
/// master scalar volume to `0.0` while forwarding (WASAPI Loopback still
/// captures the digital mix stream cleanly) and restores the saved level on Drop.
struct LocalVolumeGuard {
    prev_volume: Option<f32>,
}

impl LocalVolumeGuard {
    fn acquire() -> Self {
        let prev_volume = with_endpoint_volume(|ep| {
            // SAFETY: `ep` is a valid COM `IAudioEndpointVolume` pointer.
            let prev = unsafe { ep.GetMasterVolumeLevelScalar().ok()? };
            if prev > 0.005 {
                // SAFETY: Setting scalar volume to `0.0` silences local speakers
                // while WASAPI Loopback keeps capturing the pre-attenuation mix.
                let _ = unsafe { ep.SetMasterVolumeLevelScalar(0.0, std::ptr::null()) };
                Some(prev.clamp(0.0, 1.0))
            } else {
                None
            }
        });
        Self { prev_volume }
    }
}

impl Drop for LocalVolumeGuard {
    fn drop(&mut self) {
        let Some(prev) = self.prev_volume.take() else {
            return;
        };
        let _ = with_endpoint_volume(|ep| {
            // SAFETY: Read current volume first; only restore if still near 0 so
            // manual user volume adjustments during forwarding are never clobbered.
            let current = unsafe { ep.GetMasterVolumeLevelScalar().ok()? };
            if current <= 0.02 {
                // SAFETY: Restores the exact volume saved before forwarding began.
                let _ = unsafe { ep.SetMasterVolumeLevelScalar(prev, std::ptr::null()) };
            }
            Some(())
        });
    }
}

fn with_endpoint_volume<T>(f: impl FnOnce(&IAudioEndpointVolume) -> Option<T>) -> Option<T> {
    // SAFETY: Initialize COM on this thread if not already initialized; only
    // call `CoUninitialize` if this call succeeded with S_OK / S_FALSE.
    let hr = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let need_uninit = hr.is_ok();
    let res = (|| {
        // SAFETY: Standard Win32 CoreAudio device enumerator CLSID.
        let enumerator: IMMDeviceEnumerator =
            unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()? };
        // SAFETY: Queries the default console playback endpoint.
        let device = unsafe { enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()? };
        // SAFETY: Activates `IAudioEndpointVolume` on the default render device.
        let endpoint: IAudioEndpointVolume = unsafe { device.Activate(CLSCTX_ALL, None).ok()? };
        f(&endpoint)
    })();
    if need_uninit {
        // SAFETY: Balances the successful `CoInitializeEx` call above.
        unsafe { CoUninitialize() };
    }
    res
}

/// Handle to the active Windows WASAPI Loopback stream. Dropping stops capture.
pub struct SystemAudioCapture {
    _stream: cpal::Stream,
    _local_mute: Option<LocalVolumeGuard>,
}

impl SystemAudioCapture {
    /// Start capturing the default Windows output device via WASAPI loopback.
    pub fn start(
        epoch: u16,
        codec: Arc<AtomicU8>,
        mute_local: bool,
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
        let local_mute = mute_local.then(LocalVolumeGuard::acquire);
        tracing::info!(
            in_rate,
            in_channels,
            mute_local,
            "Windows WASAPI loopback capture started"
        );
        Ok(Self {
            _stream: stream,
            _local_mute: local_mute,
        })
    }
}
