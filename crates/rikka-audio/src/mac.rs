//! macOS 14.2+ zero-driver system audio capture via CoreAudio Process Tap
//! (`AudioHardwareCreateProcessTap` + `CATapDescription`).
//!
//! Symbols are resolved dynamically via `dlsym` / `AnyClass::get` so binaries
//! continue to launch cleanly on older macOS versions (gracefully returning
//! `AudioError::UnsupportedPlatform`).
use crate::AudioError;
use crate::capture::FramePacker;
use objc2::msg_send;
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject};
use objc2_foundation::{NSArray, NSNumber, NSString, NSUUID};
use std::ffi::{c_char, c_void};
use std::sync::atomic::AtomicU8;
use std::sync::{Arc, Mutex};

type OSStatus = i32;
type AudioObjectID = u32;
type AudioDeviceIOProcID = *mut c_void;

const K_AUDIO_OBJECT_SYSTEM_OBJECT: AudioObjectID = 1;
const K_AUDIO_HARDWARE_PROPERTY_TRANSLATE_PID_TO_PROCESS_OBJECT: u32 = u32::from_be_bytes(*b"id2p");
const K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL: u32 = u32::from_be_bytes(*b"glob");
const K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN: u32 = 0;
const K_AUDIO_TAP_PROPERTY_FORMAT: u32 = u32::from_be_bytes(*b"tfmt");
const K_AUDIO_TAP_PROPERTY_UID: u32 = u32::from_be_bytes(*b"tuid");

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioObjectPropertyAddress {
    selector: u32,
    scope: u32,
    element: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    number_buffers: u32,
    buffers: [AudioBuffer; 1],
}

type AudioDeviceIOProc = unsafe extern "C" fn(
    in_device: AudioObjectID,
    in_now: *const c_void,
    in_input_data: *const AudioBufferList,
    in_input_time: *const c_void,
    out_output_data: *mut AudioBufferList,
    in_output_time: *const c_void,
    in_client_data: *mut c_void,
) -> OSStatus;

type CreateProcessTapFn =
    unsafe extern "C" fn(description: *mut AnyObject, out_tap_id: *mut AudioObjectID) -> OSStatus;
type DestroyProcessTapFn = unsafe extern "C" fn(tap_id: AudioObjectID) -> OSStatus;

#[link(name = "CoreAudio", kind = "framework")]
unsafe extern "C" {
    fn AudioObjectGetPropertyData(
        object_id: AudioObjectID,
        address: *const AudioObjectPropertyAddress,
        qualifier_data_size: u32,
        qualifier_data: *const c_void,
        data_size: *mut u32,
        data: *mut c_void,
    ) -> OSStatus;
    fn AudioHardwareCreateAggregateDevice(
        description: *const c_void,
        out_device_id: *mut AudioObjectID,
    ) -> OSStatus;
    fn AudioHardwareDestroyAggregateDevice(device_id: AudioObjectID) -> OSStatus;
    fn AudioDeviceCreateIOProcID(
        device: AudioObjectID,
        proc: AudioDeviceIOProc,
        client_data: *mut c_void,
        out_io_proc_id: *mut AudioDeviceIOProcID,
    ) -> OSStatus;
    fn AudioDeviceDestroyIOProcID(
        device: AudioObjectID,
        io_proc_id: AudioDeviceIOProcID,
    ) -> OSStatus;
    fn AudioDeviceStart(device: AudioObjectID, io_proc_id: AudioDeviceIOProcID) -> OSStatus;
    fn AudioDeviceStop(device: AudioObjectID, io_proc_id: AudioDeviceIOProcID) -> OSStatus;
}

unsafe extern "C" {
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}

const RTLD_DEFAULT: *mut c_void = (-2isize) as *mut c_void;

type PacketCallback = Box<dyn Fn(&[u8]) + Send + Sync>;

struct CallbackContext {
    packer: Mutex<FramePacker>,
    on_packet: PacketCallback,
    scratch: Mutex<Vec<f32>>,
}

/// Returns true if this macOS version exposes `CoreAudio Process Tap` (macOS 14.2+).
pub fn is_supported() -> bool {
    resolve_tap_fns().is_some() && AnyClass::get(c"CATapDescription").is_some()
}

fn resolve_tap_fns() -> Option<(CreateProcessTapFn, DestroyProcessTapFn)> {
    // SAFETY: `dlsym(RTLD_DEFAULT, ...)` probes standard CoreAudio symbols.
    unsafe {
        let create = dlsym(RTLD_DEFAULT, c"AudioHardwareCreateProcessTap".as_ptr());
        let destroy = dlsym(RTLD_DEFAULT, c"AudioHardwareDestroyProcessTap".as_ptr());
        if create.is_null() || destroy.is_null() {
            return None;
        }
        Some((
            std::mem::transmute::<*mut c_void, CreateProcessTapFn>(create),
            std::mem::transmute::<*mut c_void, DestroyProcessTapFn>(destroy),
        ))
    }
}

fn self_process_object_id() -> Option<AudioObjectID> {
    let pid = std::process::id() as i32;
    let addr = AudioObjectPropertyAddress {
        selector: K_AUDIO_HARDWARE_PROPERTY_TRANSLATE_PID_TO_PROCESS_OBJECT,
        scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
        element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
    };
    let mut obj_id: AudioObjectID = 0;
    let mut size = std::mem::size_of::<AudioObjectID>() as u32;
    // SAFETY: `pid` and `obj_id` are valid stack values with matching sizes.
    let status = unsafe {
        AudioObjectGetPropertyData(
            K_AUDIO_OBJECT_SYSTEM_OBJECT,
            &addr,
            std::mem::size_of::<i32>() as u32,
            (&raw const pid).cast(),
            &raw mut size,
            (&raw mut obj_id).cast(),
        )
    };
    (status == 0 && obj_id != 0).then_some(obj_id)
}

/// Safely view a CoreAudio float32 buffer only when non-null and properly aligned.
///
/// # Safety
/// `data` must point to at least `byte_len` readable bytes valid for lifetime `'a`
/// when non-null.
unsafe fn audio_buffer_f32<'a>(data: *mut c_void, byte_len: u32) -> Option<&'a [f32]> {
    let count = (byte_len as usize) / std::mem::size_of::<f32>();
    if data.is_null() || count == 0 || !(data as usize).is_multiple_of(std::mem::align_of::<f32>())
    {
        return None;
    }
    // SAFETY: Caller guarantees `data` is valid for `byte_len` bytes, and we
    // verified it is non-null, non-empty, and aligned to `f32`.
    Some(unsafe { std::slice::from_raw_parts(data as *const f32, count) })
}

unsafe extern "C" fn io_proc(
    _in_device: AudioObjectID,
    _in_now: *const c_void,
    in_input_data: *const AudioBufferList,
    _in_input_time: *const c_void,
    _out_output_data: *mut AudioBufferList,
    _in_output_time: *const c_void,
    in_client_data: *mut c_void,
) -> OSStatus {
    if in_input_data.is_null() || in_client_data.is_null() {
        return 0;
    }
    // SAFETY: `in_client_data` points to an `Arc<CallbackContext>` kept alive
    // until `AudioDeviceStop` and `AudioDeviceDestroyIOProcID` complete.
    let ctx = unsafe { &*(in_client_data as *const CallbackContext) };
    // SAFETY: `in_input_data` was checked non-null above and is provided by
    // CoreAudio for the duration of this `io_proc` invocation.
    let list = unsafe { &*in_input_data };
    if list.number_buffers == 0 {
        return 0;
    }
    // SAFETY: `AudioBufferList` is a flexible array struct whose `buffers`
    // array contains `list.number_buffers` contiguous `AudioBuffer` elements.
    let buffers =
        unsafe { std::slice::from_raw_parts(list.buffers.as_ptr(), list.number_buffers as usize) };
    let Ok(mut packer) = ctx.packer.try_lock() else {
        return 0;
    };
    if buffers.len() == 1 {
        let b = &buffers[0];
        // SAFETY: `b.data` is provided by CoreAudio for `b.data_byte_size` bytes.
        if let Some(slice) = unsafe { audio_buffer_f32(b.data, b.data_byte_size) } {
            packer.push_f32(slice, |pkt| (ctx.on_packet)(pkt));
        }
    } else if buffers.len() >= 2 {
        // Non-interleaved stereo: interleave L/R into scratch buffer.
        let b0 = &buffers[0];
        let b1 = &buffers[1];
        let shared_bytes = b0.data_byte_size.min(b1.data_byte_size);
        // SAFETY: `b0.data` and `b1.data` are provided by CoreAudio for at least `shared_bytes`.
        if let (Some(left), Some(right)) = unsafe {
            (
                audio_buffer_f32(b0.data, shared_bytes),
                audio_buffer_f32(b1.data, shared_bytes),
            )
        } {
            let frames = left.len().min(right.len());
            if let Ok(mut scratch) = ctx.scratch.try_lock() {
                scratch.clear();
                scratch.reserve(frames * 2);
                for i in 0..frames {
                    scratch.push(left[i]);
                    scratch.push(right[i]);
                }
                packer.push_f32(&scratch, |pkt| (ctx.on_packet)(pkt));
            }
        }
    }
    0
}

pub struct SystemAudioCapture {
    tap_id: AudioObjectID,
    aggregate_id: AudioObjectID,
    io_proc_id: AudioDeviceIOProcID,
    destroy_tap: DestroyProcessTapFn,
    _ctx: Arc<CallbackContext>,
}

// SAFETY: CoreAudio object IDs and IOProcID are thread-safe handles destroyed on Drop.
unsafe impl Send for SystemAudioCapture {}

impl Drop for SystemAudioCapture {
    fn drop(&mut self) {
        let _ = catch_objc("SystemAudioCapture::drop", || {
            // SAFETY: Stop and destroy IOProc before releasing `_ctx`, then destroy
            // the aggregate device and process tap in reverse creation order.
            unsafe {
                let _ = AudioDeviceStop(self.aggregate_id, self.io_proc_id);
                let _ = AudioDeviceDestroyIOProcID(self.aggregate_id, self.io_proc_id);
                let _ = AudioHardwareDestroyAggregateDevice(self.aggregate_id);
                let _ = (self.destroy_tap)(self.tap_id);
            }
            Ok(())
        });
    }
}

/// Isolate Objective-C `@try/@catch` exceptions across CoreAudio / Foundation
/// calls so a selector mismatch or framework exception returns an `AudioError`
/// instead of aborting the process via `___rust_foreign_exception`.
fn catch_objc<T>(
    context: &str,
    f: impl FnOnce() -> Result<T, AudioError>,
) -> Result<T, AudioError> {
    match objc2::exception::catch(std::panic::AssertUnwindSafe(f)) {
        Ok(res) => res,
        Err(exc) => {
            let detail = exc
                .map(|e| e.to_string())
                .unwrap_or_else(|| "unknown Objective-C exception".into());
            tracing::error!(
                context,
                exception = %detail,
                "caught Objective-C exception in macOS audio"
            );
            Err(AudioError::Device(format!(
                "{context}: Objective-C exception ({detail})"
            )))
        }
    }
}

impl SystemAudioCapture {
    /// Start capturing global macOS system audio (excluding Rikka itself to
    /// prevent echo/feedback loops).
    pub fn start(
        epoch: u16,
        codec: Arc<AtomicU8>,
        mute_local: bool,
        on_packet: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        objc2::rc::autoreleasepool(|_| {
            catch_objc("SystemAudioCapture::start", move || {
                Self::start_inner(epoch, codec, mute_local, on_packet)
            })
        })
    }

    fn start_inner(
        epoch: u16,
        codec: Arc<AtomicU8>,
        mute_local: bool,
        on_packet: impl Fn(&[u8]) + Send + Sync + 'static,
    ) -> Result<Self, AudioError> {
        let Some((create_tap, destroy_tap)) = resolve_tap_fns() else {
            return Err(AudioError::UnsupportedPlatform);
        };
        let Some(tap_cls) = AnyClass::get(c"CATapDescription") else {
            return Err(AudioError::UnsupportedPlatform);
        };

        let tap_desc = create_tap_description(tap_cls, mute_local)?;

        let mut tap_id: AudioObjectID = 0;
        // SAFETY: `tap_desc` is a valid retained `CATapDescription` and `tap_id`
        // is a valid stack out-parameter.
        let status = unsafe { create_tap(tap_desc, &raw mut tap_id) };
        // SAFETY: Releases our retained reference to `tap_desc` after the call.
        unsafe {
            let _: () = msg_send![tap_desc, release];
        }
        if status != 0 || tap_id == 0 {
            return Err(AudioError::PermissionDenied(format!(
                "AudioHardwareCreateProcessTap failed (OSStatus {status})"
            )));
        }

        // Read the tap's stream format (sample rate & channels) and UID.
        let mut asbd = AudioStreamBasicDescription::default();
        let mut asbd_size = std::mem::size_of::<AudioStreamBasicDescription>() as u32;
        let fmt_addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_TAP_PROPERTY_FORMAT,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        // SAFETY: `tap_id` is a live CoreAudio tap and `asbd`/`asbd_size` point
        // to valid stack storage matching `AudioStreamBasicDescription`.
        let fmt_status = unsafe {
            AudioObjectGetPropertyData(
                tap_id,
                &fmt_addr,
                0,
                std::ptr::null(),
                &raw mut asbd_size,
                (&raw mut asbd).cast(),
            )
        };
        let in_rate = if fmt_status == 0 && asbd.sample_rate >= 8000.0 {
            asbd.sample_rate.round() as u32
        } else {
            48_000
        };
        let in_channels = if fmt_status == 0 && asbd.channels_per_frame >= 1 {
            asbd.channels_per_frame as usize
        } else {
            2
        };

        let mut tap_uid_ptr: *mut AnyObject = std::ptr::null_mut();
        let mut uid_size = std::mem::size_of::<*mut AnyObject>() as u32;
        let uid_addr = AudioObjectPropertyAddress {
            selector: K_AUDIO_TAP_PROPERTY_UID,
            scope: K_AUDIO_OBJECT_PROPERTY_SCOPE_GLOBAL,
            element: K_AUDIO_OBJECT_PROPERTY_ELEMENT_MAIN,
        };
        // SAFETY: `tap_id` is a live CoreAudio tap and `tap_uid_ptr`/`uid_size`
        // receive a retained `CFString`/`NSString` pointer on success.
        let uid_status = unsafe {
            AudioObjectGetPropertyData(
                tap_id,
                &uid_addr,
                0,
                std::ptr::null(),
                &raw mut uid_size,
                (&raw mut tap_uid_ptr).cast(),
            )
        };
        if uid_status != 0 || tap_uid_ptr.is_null() {
            // SAFETY: Cleans up `tap_id` before returning the error.
            unsafe {
                let _ = destroy_tap(tap_id);
            }
            return Err(AudioError::Device(format!(
                "failed to query tap UID (OSStatus {uid_status})"
            )));
        }

        // Build a private aggregate device attached to the process tap.
        let agg_dict = match build_aggregate_dict(tap_uid_ptr) {
            Ok(dict) => dict,
            Err(err) => {
                // SAFETY: Release `tap_uid_ptr` and destroy `tap_id` before returning.
                unsafe {
                    let _: () = msg_send![tap_uid_ptr, release];
                    let _ = destroy_tap(tap_id);
                }
                return Err(err);
            }
        };
        // SAFETY: Releases the retained `CFString` returned by `AudioObjectGetPropertyData`.
        unsafe {
            let _: () = msg_send![tap_uid_ptr, release];
        }
        let mut aggregate_id: AudioObjectID = 0;
        // SAFETY: `agg_dict` is a valid retained `NSDictionary` and `aggregate_id`
        // is a valid stack out-parameter.
        let agg_status =
            unsafe { AudioHardwareCreateAggregateDevice(agg_dict.cast(), &raw mut aggregate_id) };
        // SAFETY: Releases our retained reference to `agg_dict`.
        unsafe {
            let _: () = msg_send![agg_dict, release];
        }
        if agg_status != 0 || aggregate_id == 0 {
            // SAFETY: Destroys `tap_id` on aggregate creation failure.
            unsafe {
                let _ = destroy_tap(tap_id);
            }
            return Err(AudioError::Device(format!(
                "AudioHardwareCreateAggregateDevice failed (OSStatus {agg_status})"
            )));
        }

        let ctx = Arc::new(CallbackContext {
            packer: Mutex::new(FramePacker::with_codec(in_rate, in_channels, epoch, codec)),
            on_packet: Box::new(on_packet),
            scratch: Mutex::new(Vec::with_capacity(2048)),
        });

        let mut io_proc_id: AudioDeviceIOProcID = std::ptr::null_mut();
        // SAFETY: `aggregate_id` is a valid CoreAudio device and `ctx` stays
        // owned by `Self::_ctx` until `AudioDeviceDestroyIOProcID` completes in `Drop`.
        let proc_status = unsafe {
            AudioDeviceCreateIOProcID(
                aggregate_id,
                io_proc,
                Arc::as_ptr(&ctx) as *mut c_void,
                &raw mut io_proc_id,
            )
        };
        if proc_status != 0 || io_proc_id.is_null() {
            // SAFETY: Tears down aggregate device and tap on IOProc creation failure.
            unsafe {
                let _ = AudioHardwareDestroyAggregateDevice(aggregate_id);
                let _ = destroy_tap(tap_id);
            }
            return Err(AudioError::Device(format!(
                "AudioDeviceCreateIOProcID failed (OSStatus {proc_status})"
            )));
        }

        // SAFETY: `aggregate_id` and `io_proc_id` are valid handles created above.
        let start_status = unsafe { AudioDeviceStart(aggregate_id, io_proc_id) };
        if start_status != 0 {
            // SAFETY: Destroys IOProc, aggregate device, and tap in reverse order on failure.
            unsafe {
                let _ = AudioDeviceDestroyIOProcID(aggregate_id, io_proc_id);
                let _ = AudioHardwareDestroyAggregateDevice(aggregate_id);
                let _ = destroy_tap(tap_id);
            }
            return Err(AudioError::Device(format!(
                "AudioDeviceStart failed (OSStatus {start_status})"
            )));
        }

        tracing::info!(
            in_rate,
            in_channels,
            "macOS CoreAudio Process Tap capture started"
        );
        Ok(Self {
            tap_id,
            aggregate_id,
            io_proc_id,
            destroy_tap,
            _ctx: ctx,
        })
    }
}

fn create_tap_description(
    tap_cls: &AnyClass,
    mute_local: bool,
) -> Result<*mut AnyObject, AudioError> {
    // Exclude our own process object so Rikka playback never feeds back.
    let excluded: Retained<NSArray<NSNumber>> = if let Some(obj_id) = self_process_object_id() {
        NSArray::from_retained_slice(&[NSNumber::new_u32(obj_id)])
    } else {
        NSArray::new()
    };
    // CATapUnmuted = 0, CATapMutedWhenTapped = 1.
    let mute_behavior: isize = if mute_local { 1 } else { 0 };

    // SAFETY: Standard CoreAudio `CATapDescription` Objective-C initializer.
    unsafe {
        let alloc: *mut AnyObject = msg_send![tap_cls, alloc];
        let init: *mut AnyObject = msg_send![
            alloc,
            initStereoGlobalTapButExcludeProcesses: &*excluded
        ];
        if init.is_null() {
            return Err(AudioError::Device(
                "failed to initialize CATapDescription".into(),
            ));
        }
        let _: () = msg_send![init, setMuteBehavior: mute_behavior];
        let _: () = msg_send![init, setPrivate: true];
        let name = NSString::from_str("Rikka Audio Tap");
        let _: () = msg_send![init, setName: &*name];
        Ok(init)
    }
}

fn build_aggregate_dict(tap_uid: *mut AnyObject) -> Result<*mut AnyObject, AudioError> {
    let Some(dict_cls) = AnyClass::get(c"NSMutableDictionary") else {
        return Err(AudioError::UnsupportedPlatform);
    };
    let uuid = NSUUID::UUID().UUIDString();
    let agg_uid = NSString::from_str(&format!("com.rikka.audiotap.{uuid}"));
    let agg_name = NSString::from_str("Rikka Audio Capture");

    // SAFETY: Constructs a standard Foundation NSMutableDictionary for CoreAudio.
    unsafe {
        let tap_entry: *mut AnyObject = msg_send![dict_cls, new];
        let k_tap_uid = NSString::from_str("uid");
        let k_tap_drift = NSString::from_str("drift");
        let _: () = msg_send![tap_entry, setObject: tap_uid, forKey: &*k_tap_uid];
        let drift_yes = NSNumber::new_bool(true);
        let _: () = msg_send![tap_entry, setObject: &*drift_yes, forKey: &*k_tap_drift];

        let arr_cls = AnyClass::get(c"NSArray").ok_or(AudioError::UnsupportedPlatform)?;
        let tap_list: *mut AnyObject = msg_send![arr_cls, arrayWithObject: tap_entry];
        let _: () = msg_send![tap_entry, release];

        let dict: *mut AnyObject = msg_send![dict_cls, new];
        let k_name = NSString::from_str("name");
        let k_uid = NSString::from_str("uid");
        let k_private = NSString::from_str("private");
        let k_tap_auto = NSString::from_str("tapautostart");
        let k_tap_list = NSString::from_str("taps");
        let yes = NSNumber::new_bool(true);
        let _: () = msg_send![dict, setObject: &*agg_name, forKey: &*k_name];
        let _: () = msg_send![dict, setObject: &*agg_uid, forKey: &*k_uid];
        let _: () = msg_send![dict, setObject: &*yes, forKey: &*k_private];
        let _: () = msg_send![dict, setObject: &*yes, forKey: &*k_tap_auto];
        let _: () = msg_send![dict, setObject: tap_list, forKey: &*k_tap_list];
        Ok(dict)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constructs_catap_description_and_aggregate_dict_without_objc_exception() {
        if !is_supported() {
            return;
        }
        let tap_cls = AnyClass::get(c"CATapDescription").expect("CATapDescription class");
        let tap_desc = create_tap_description(tap_cls, true).expect("create CATapDescription");
        // SAFETY: `tap_desc` is a valid retained `CATapDescription` instance.
        unsafe {
            let is_private: bool = msg_send![tap_desc, isPrivate];
            assert!(is_private, "CATapDescription should be private");
            let _: () = msg_send![tap_desc, release];
        }

        let fake_uid = NSString::from_str("00000000-0000-0000-0000-000000000000");
        let dict = build_aggregate_dict((&*fake_uid as *const NSString).cast_mut().cast())
            .expect("build aggregate dict");
        // SAFETY: `dict` is a valid retained `NSMutableDictionary`.
        unsafe {
            let count: usize = msg_send![dict, count];
            assert_eq!(count, 5);
            let _: () = msg_send![dict, release];
        }
    }

    #[test]
    fn catches_objc_exception_instead_of_aborting() {
        let empty: Retained<NSArray<NSNumber>> = NSArray::new();
        let err = catch_objc::<()>("test_out_of_bounds_objc_exception", || {
            // SAFETY: Deliberately triggers `NSRangeException` via a valid
            // `NSArray` selector inside `catch_objc` to verify Objective-C
            // exceptions are converted to `AudioError::Device` instead of
            // aborting the process.
            unsafe {
                let _: *mut AnyObject = msg_send![&*empty, objectAtIndex: 0usize];
            }
            Ok(())
        })
        .expect_err("NSRangeException must return Err instead of aborting");

        let msg = err.to_string();
        assert!(
            msg.contains("Objective-C exception"),
            "unexpected error message: {msg}"
        );
    }

    #[test]
    fn audio_buffer_f32_rejects_null_and_unaligned_pointers() {
        // SAFETY: Null pointer is rejected before creating a slice.
        assert!(unsafe { audio_buffer_f32(std::ptr::null_mut(), 16) }.is_none());

        let mut bytes = [0u8; 16];
        let base = bytes.as_mut_ptr();
        let unaligned = if (base as usize).is_multiple_of(std::mem::align_of::<f32>()) {
            base.wrapping_add(1)
        } else {
            base
        };
        // SAFETY: Unaligned pointer is rejected before creating a slice.
        assert!(unsafe { audio_buffer_f32(unaligned.cast(), 8) }.is_none());

        let mut samples = [0.25f32, -0.5f32];
        // SAFETY: `samples` is valid, aligned, and 8 bytes long.
        let slice = unsafe { audio_buffer_f32(samples.as_mut_ptr().cast(), 8) }
            .expect("aligned f32 buffer");
        assert_eq!(slice, &[0.25, -0.5]);
    }
}
