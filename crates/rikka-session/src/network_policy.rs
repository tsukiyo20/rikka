//! A bounded Bonjour browse from this process checks macOS policy. No peer
//! names leave the callback. Silence and transport errors are inconclusive.
use std::ffi::{c_char, c_void};

type Service = *mut c_void;
type Reply = unsafe extern "C" fn(
    Service,
    u32,
    u32,
    i32,
    *const c_char,
    *const c_char,
    *const c_char,
    *mut c_void,
);
unsafe extern "C" {
    fn DNSServiceBrowse(
        service: *mut Service,
        flags: u32,
        interface: u32,
        kind: *const c_char,
        domain: *const c_char,
        reply: Reply,
        context: *mut c_void,
    ) -> i32;
    fn DNSServiceRefSockFD(service: Service) -> i32;
    fn DNSServiceProcessResult(service: Service) -> i32;
    fn DNSServiceRefDeallocate(service: Service);
}

const POLICY_DENIED: i32 = -65570;

fn verdict(status: i32, callback: Option<i32>) -> Option<bool> {
    match (status, callback) {
        (POLICY_DENIED, _) | (_, Some(POLICY_DENIED)) => Some(false),
        (0, Some(0)) => Some(true),
        _ => None,
    }
}

unsafe extern "C" fn reply(
    _: Service,
    _: u32,
    _: u32,
    error: i32,
    _: *const c_char,
    _: *const c_char,
    _: *const c_char,
    context: *mut c_void,
) {
    // SAFETY: DNSServiceProcessResult invokes this synchronously on the calling thread.
    let result = unsafe { &mut *context.cast::<Option<i32>>() };
    if *result != Some(POLICY_DENIED) {
        *result = Some(error);
    }
}

pub(super) fn allowed() -> Option<bool> {
    let mut service = std::ptr::null_mut();
    let mut result: Option<i32> = None;
    // SAFETY: strings are static, result outlives the service, and there is no dispatch queue.
    unsafe {
        let status = DNSServiceBrowse(
            &mut service,
            0,
            0,
            c"_rikka._udp".as_ptr(),
            c"local.".as_ptr(),
            reply,
            (&raw mut result).cast(),
        );
        if status != 0 {
            return verdict(status, None);
        }
        let mut fd = libc::pollfd {
            fd: DNSServiceRefSockFD(service),
            events: libc::POLLIN,
            revents: 0,
        };
        let status =
            if fd.fd >= 0 && libc::poll(&mut fd, 1, 1200) > 0 && fd.revents & libc::POLLIN != 0 {
                DNSServiceProcessResult(service)
            } else {
                0
            };
        DNSServiceRefDeallocate(service);
        verdict(status, result)
    }
}

#[test]
fn silence_is_not_a_policy_decision() {
    assert_eq!(verdict(0, None), None);
    assert_eq!(verdict(-65537, None), None);
    assert_eq!(verdict(0, Some(0)), Some(true));
    assert_eq!(verdict(0, Some(POLICY_DENIED)), Some(false));
    assert_eq!(verdict(POLICY_DENIED, None), Some(false));
}
