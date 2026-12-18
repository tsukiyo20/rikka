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

fn edid(path: &str) -> Option<Vec<u8>> {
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
    Some(data.get(..len as usize)?.to_vec())
}
type Names = std::collections::BTreeMap<String, String>;
fn probe(m: HMONITOR, names: &Names, change: Option<&mut Change>) -> Option<(String, Probe)> {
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
        let id = display_id(&path);
        if change.as_ref().is_some_and(|job| job.screen != id) {
            return None;
        }
        let block = edid(&path);
        let mut probe = Probe {
            model: names
                .get(&path.to_ascii_lowercase())
                .cloned()
                .or_else(|| block.as_deref().and_then(model_name)),
            fingerprint: block.as_deref().and_then(fingerprint),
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
            if let Some(job) = change.filter(|j| j.permits(&id, probe.input)) {
                job.attempted = true;
                SetVCPFeature(monitor.hPhysicalMonitor, 0x60, job.target.into());
            }
            DestroyPhysicalMonitors(1, &monitor);
        }
        Some((id, probe))
    }
}
pub(super) fn read() -> Vec<(String, Probe)> {
    scan(None)
}
pub(super) fn scan(change: Option<&mut Change>) -> Vec<(String, Probe)> {
    type Scan<'a, 'b> = (Names, Vec<(String, Probe)>, Option<&'a mut Change<'b>>);
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, data: isize) -> i32 {
        let (names, out, change) = unsafe { &mut *(data as *mut Scan) };
        if let Some(item) = probe(m, names, change.as_deref_mut()) {
            out.push(item)
        }
        1
    }
    let mut names = Names::new();
    resolve_names(&mut names);
    let mut out = (names, Vec::<(String, Probe)>::new(), change);
    // SAFETY: enumeration is synchronous and the callback has exclusive access to out.
    unsafe {
        EnumDisplayMonitors(null_mut(), null(), Some(collect), (&raw mut out) as isize);
    }
    out.1
}

fn resolve_names(names: &mut Names) {
    fn text(buf: &[u16]) -> String {
        String::from_utf16_lossy(&buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())])
    }
    let (mut np, mut nm) = (0, 0);
    // SAFETY: the API supplies array sizes. A concurrent mode change can
    // invalidate them, in which case we retain the names from NSH.
    unsafe {
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) != 0
            || np > 512
            || nm > 2048
        {
            return;
        }
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut np,
            paths.as_mut_ptr(),
            &mut nm,
            modes.as_mut_ptr(),
            null_mut(),
        ) != 0
        {
            return;
        }
        for p in paths.iter().take(np as usize) {
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME {
                header: DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                    size: size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32,
                    adapterId: p.targetInfo.adapterId,
                    id: p.targetInfo.id,
                },
                ..Default::default()
            };
            if DisplayConfigGetDeviceInfo(&mut target.header) != 0 {
                continue;
            }
            let path = text(&target.monitorDevicePath);
            let friendly = text(&target.monitorFriendlyDeviceName);
            if !generic(friendly.trim()) && !friendly.chars().any(char::is_control) {
                names.insert(path.to_ascii_lowercase(), friendly.trim().to_owned());
            }
        }
    }
}
