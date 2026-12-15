//! Use the same monitor interface path as NSH. Read EDID from the PnP instance,
//! never from a list indexed by display number (which changes on hotplug).
use super::*;
use std::ptr::{null, null_mut};
use windows_sys::Win32::{
    Devices::Display::*,
    Foundation::{ERROR_GRAPHICS_DDCCI_VCP_NOT_SUPPORTED, GetLastError, RECT},
    Graphics::Gdi::*,
    System::Registry::*,
};

fn edid_id(path: &str) -> Option<String> {
    let mut parts = path.strip_prefix(r"\\?\")?.split('#');
    if !parts.next()?.eq_ignore_ascii_case("DISPLAY") {
        return None;
    }
    let model = parts.next()?;
    let instance = parts.next()?;
    let key =
        format!(r"SYSTEM\CurrentControlSet\Enum\DISPLAY\{model}\{instance}\Device Parameters");
    let key: Vec<_> = key.encode_utf16().chain([0]).collect();
    let mut data = [0u8; 4096];
    let mut len = data.len() as u32;
    // SAFETY: both strings are terminated and len describes the output buffer.
    if unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            key.as_ptr(),
            windows_sys::core::w!("EDID"),
            RRF_RT_REG_BINARY,
            null_mut(),
            data.as_mut_ptr().cast(),
            &mut len,
        )
    } != 0
    {
        return None;
    }
    fingerprint(data.get(..len as usize)?)
}
fn probe(m: HMONITOR) -> Option<(String, Probe)> {
    let mut info = MONITORINFOEXW::default();
    info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
    let mut device = DISPLAY_DEVICEW {
        cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
        ..Default::default()
    };
    // SAFETY: enumeration supplies a live HMONITOR, extended structures declare their sizes.
    unsafe {
        if GetMonitorInfoW(m, &mut info.monitorInfo) == 0
            || EnumDisplayDevicesW(info.szDevice.as_ptr(), 0, &mut device, 1) == 0
        {
            return None;
        }
        let path = String::from_utf16_lossy(
            &device.DeviceID[..device.DeviceID.iter().position(|&x| x == 0)?],
        );
        if path.is_empty() {
            return None;
        }
        let mut probe = Probe {
            fingerprint: edid_id(&path),
            input: InputStatus::Unknown,
        };
        let mut n = 0;
        let mut monitor = PHYSICAL_MONITOR::default();
        // Cloned outputs do not identify one unambiguous physical monitor.
        if GetNumberOfPhysicalMonitorsFromHMONITOR(m, &mut n) != 0
            && n == 1
            && GetPhysicalMonitorsFromHMONITOR(m, 1, &mut monitor) != 0
        {
            let mut value = 0;
            let mut max = 0;
            probe.input = if GetVCPFeatureAndVCPFeatureReply(
                monitor.hPhysicalMonitor,
                0x60,
                null_mut(),
                &mut value,
                &mut max,
            ) != 0
            {
                u16::try_from(value).map_or(InputStatus::Unknown, InputStatus::Source)
            } else if GetLastError() == ERROR_GRAPHICS_DDCCI_VCP_NOT_SUPPORTED as u32 {
                InputStatus::Unsupported
            } else {
                InputStatus::NoReply
            };
            DestroyPhysicalMonitors(1, &monitor);
        }
        Some((display_id(&path), probe))
    }
}
pub(super) fn read() -> Vec<(String, Probe)> {
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: isize) -> i32 {
        if let Some(item) = probe(m) {
            unsafe {
                (*(data as *mut Vec<(String, Probe)>)).push(item);
            }
        }
        1
    }
    let mut out = vec![];
    // SAFETY: enumeration is synchronous and the callback has exclusive access to out.
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(collect), (&raw mut out) as isize);
    }
    out
}
