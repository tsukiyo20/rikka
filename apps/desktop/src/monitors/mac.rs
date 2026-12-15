//! Apple Silicon external DCP displays. IOAVService is a private IOKit interface.
//! The only DDC request constructed here is Get VCP Feature (01), never Set (03).
use super::*;
use std::{
    ffi::{CStr, c_char, c_void},
    ptr::null,
    thread::sleep,
    time::Duration,
};
type Ref = *const c_void;

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> Ref;
    fn IOServiceGetMatchingServices(port: u32, matching: Ref, iter: *mut u32) -> i32;
    fn IOIteratorNext(iter: u32) -> u32;
    fn IOObjectRelease(obj: u32) -> i32;
    fn IORegistryEntryGetParentEntry(obj: u32, plane: *const c_char, parent: *mut u32) -> i32;
    fn IORegistryEntryCreateCFProperty(obj: u32, key: Ref, alloc: Ref, opts: u32) -> Ref;
    fn IOAVServiceCreateWithService(alloc: Ref, obj: u32) -> Ref;
    fn IOAVServiceReadI2C(service: Ref, addr: u32, offset: u32, out: *mut u8, len: u32) -> i32;
    fn IOAVServiceWriteI2C(service: Ref, addr: u32, offset: u32, data: *const u8, len: u32) -> i32;
}
#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(obj: Ref);
    fn CFStringCreateWithCString(alloc: Ref, str: *const c_char, encoding: u32) -> Ref;
    fn CFEqual(a: Ref, b: Ref) -> u8;
}
#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGGetOnlineDisplayList(cap: u32, out: *mut u32, count: *mut u32) -> i32;
    fn CGDisplayVendorNumber(id: u32) -> u32;
    fn CGDisplayModelNumber(id: u32) -> u32;
    fn CGDisplaySerialNumber(id: u32) -> u32;
    fn CGDisplayUnitNumber(id: u32) -> u32;
}
struct Owned(Ref);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe { CFRelease(self.0) }
        }
    }
}
fn matches(obj: u32, key: &CStr, value: &CStr) -> bool {
    // SAFETY: strings are NUL terminated. Owned balances each create call.
    unsafe {
        let string = |s: &CStr| Owned(CFStringCreateWithCString(null(), s.as_ptr(), 0x08000100));
        let k = string(key);
        let v = string(value);
        if k.0.is_null() || v.0.is_null() {
            return false;
        }
        let property = Owned(IORegistryEntryCreateCFProperty(obj, k.0, null(), 0));
        !property.0.is_null() && CFEqual(property.0, v.0) != 0
    }
}
fn decode(mut b: [u8; 12]) -> InputStatus {
    if b[1] == 0x51 {
        b[1] = 0x88;
    }
    if b[..3] != [0x6e, 0x88, 2] || b[4] != 0x60 || b[..11].iter().fold(0x50, |a, x| a ^ x) != 0 {
        return InputStatus::NoReply;
    }
    match b[3] {
        0 => InputStatus::Source(u16::from_be_bytes([b[8], b[9]])),
        1 => InputStatus::Unsupported,
        _ => InputStatus::NoReply,
    }
}
fn input(service: &Owned, addr: u32) -> InputStatus {
    let request = [0x82, 1, 0x60, 0x6e ^ 0x51 ^ 0x82 ^ 1 ^ 0x60];
    for delay in [60, 120] {
        let mut b = [0; 12];
        // SAFETY: a live service and fixed-size buffers cover both synchronous calls.
        unsafe {
            if IOAVServiceWriteI2C(service.0, addr, 0x51, request.as_ptr(), 4) != 0 {
                continue;
            }
            sleep(Duration::from_millis(delay));
            if IOAVServiceReadI2C(service.0, addr, 0x51, b.as_mut_ptr(), 12) == 0 {
                let result = decode(b);
                if result != InputStatus::NoReply {
                    return result;
                }
            }
        }
    }
    InputStatus::NoReply
}
fn probe(obj: u32, ids: &[u32]) -> Option<(String, Probe)> {
    if !matches(obj, c"Location", c"External") {
        return None;
    }
    // SAFETY: caller retains the registry entry for the duration of this probe.
    unsafe {
        let service = Owned(IOAVServiceCreateWithService(null(), obj));
        let mut e = [0; 128];
        if service.0.is_null()
            || IOAVServiceReadI2C(service.0, 0x50, 0, e.as_mut_ptr(), 128) != 0
            || e[..8] != [0, 255, 255, 255, 255, 255, 255, 0]
            || e.iter().fold(0u8, |a, b| a.wrapping_add(*b)) != 0
        {
            return None;
        }
        let vendor = u16::from_be_bytes([e[8], e[9]]) as u32;
        let model = u16::from_le_bytes([e[10], e[11]]) as u32;
        let serial = u32::from_le_bytes(e[12..16].try_into().ok()?);
        let mut candidates = ids.iter().copied().filter(|&id| {
            CGDisplayVendorNumber(id) == vendor
                && CGDisplayModelNumber(id) == model
                && CGDisplaySerialNumber(id) == serial
        });
        let id = candidates.next()?;
        if candidates.next().is_some() {
            return None;
        }
        let key = if serial == 0 {
            format!("{vendor:x}:{model:x}:unit{}", CGDisplayUnitNumber(id))
        } else {
            format!("{vendor:x}:{model:x}:{serial:x}")
        };
        let mut parent = 0;
        let mut addr = 0x37;
        if IORegistryEntryGetParentEntry(obj, c"IOService".as_ptr(), &mut parent) == 0 {
            if matches(parent, c"EPICProviderClass", c"AppleDCPMCDP29XX") {
                addr = 0xb7
            }
            IOObjectRelease(parent);
        }
        Some((
            display_id(&key),
            Probe {
                model: None,
                fingerprint: fingerprint(&e),
                input: input(&service, addr),
            },
        ))
    }
}
pub(super) fn read() -> Vec<(String, Probe)> {
    let mut out = vec![];
    let mut ids = [0; 32];
    let mut count = 0;
    let mut iter = 0;
    // SAFETY: matching dictionary is consumed. Each registry reference is released once.
    unsafe {
        if CGGetOnlineDisplayList(32, ids.as_mut_ptr(), &mut count) != 0 {
            return out;
        }
        let dict = IOServiceMatching(c"DCPAVServiceProxy".as_ptr());
        if dict.is_null() || IOServiceGetMatchingServices(0, dict, &mut iter) != 0 {
            return out;
        }
        loop {
            let obj = IOIteratorNext(iter);
            if obj == 0 {
                break;
            }
            if let Some(pair) = probe(obj, &ids[..count as usize]) {
                out.push(pair)
            }
            IOObjectRelease(obj);
        }
        IOObjectRelease(iter);
    }
    out
}

#[cfg(test)]
#[test]
fn validates_ddc_response() {
    let mut b = [0x6e, 0x88, 2, 0, 0x60, 0, 0, 255, 0, 18, 0, 0];
    b[10] = b[..10].iter().fold(0x50, |a, x| a ^ x);
    assert_eq!(decode(b), InputStatus::Source(18));
    b[9] ^= 1;
    assert_eq!(decode(b), InputStatus::NoReply);
    b[3] = 1;
    assert_eq!(decode(b), InputStatus::Unsupported);
}
#[cfg(test)]
#[test]
#[ignore = "reads attached DDC hardware"]
fn live_read_only() {
    let results = read();
    for (id, p) in &results {
        eprintln!(
            "{id}: {:?}, serial available={}",
            p.input,
            p.fingerprint.is_some()
        );
    }
    assert!(!results.is_empty());
}
