//! Windows elevated autostart via Task Scheduler (`HighestAvailable`), allowing
//! Rikka's `WH_MOUSE_LL` hook to cross elevated foreground windows (such as game
//! launchers and Task Manager) without UAC prompts on login or a Session 0 service.

#[cfg(any(windows, test))]
const TASK_NAME: &str = "RikkaElevatedAutostart";

/// Build the `schtasks.exe` argument string for creating or deleting the
/// elevated task. When `autostart` is true, the task triggers on user logon;
/// otherwise it uses a never-firing custom event trigger so it only runs when
/// invoked manually via `schtasks /Run` (avoiding locale-dependent `/SD` dates).
#[cfg(any(windows, test))]
fn build_schtasks_args(enable: bool, autostart: bool, exe: &str) -> String {
    if enable {
        let escaped = exe.replace('"', "\\\"");
        if autostart {
            format!("/Create /F /RL HIGHEST /SC ONLOGON /TN {TASK_NAME} /TR \"\\\"{escaped}\\\"\"")
        } else {
            format!(
                "/Create /F /RL HIGHEST /SC ONEVENT /EC Application /MO \"*[System[Provider[@Name='RikkaManualOnly']]]\" /TN {TASK_NAME} /TR \"\\\"{escaped}\\\"\""
            )
        }
    } else {
        format!("/Delete /F /TN {TASK_NAME}")
    }
}

/// Decode `schtasks /Query /XML` output (which Windows emits as UTF-16LE with
/// BOM) and check whether the task has a `<LogonTrigger>`.
#[cfg(any(windows, test))]
fn xml_has_logon_trigger(bytes: &[u8]) -> bool {
    let text = if let Some(rest) = bytes.strip_prefix(&[0xFF, 0xFE]) {
        let units: Vec<u16> = rest
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&units)
    } else if bytes.iter().skip(1).step_by(2).take(16).any(|&b| b == 0) {
        let units: Vec<u16> = bytes
            .as_chunks::<2>()
            .0
            .iter()
            .map(|&c| u16::from_le_bytes(c))
            .collect();
        String::from_utf16_lossy(&units)
    } else {
        String::from_utf8_lossy(bytes).into_owned()
    };
    text.contains("<LogonTrigger>")
}

#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        Security::{GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation},
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    };
    let mut token: HANDLE = std::ptr::null_mut();
    // SAFETY: queries the current process token elevation status without mutating state.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) == 0 {
            return false;
        }
        let mut elev = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut len = 0u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            (&raw mut elev).cast(),
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &raw mut len,
        ) != 0;
        CloseHandle(token);
        ok && elev.TokenIsElevated != 0
    }
}

#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

#[cfg(windows)]
pub fn launch_via_task() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks.exe")
        .args(["/Run", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(windows))]
pub fn launch_via_task() -> bool {
    false
}

/// Relaunch the current executable at standard (Medium) integrity by delegating
/// to `explorer.exe`, which always runs non-elevated. Used when the user disables
/// elevated mode while currently running as Administrator.
#[cfg(windows)]
pub fn launch_unelevated() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    std::process::Command::new("explorer.exe")
        .arg(exe)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .spawn()
        .is_ok()
}

#[cfg(not(windows))]
pub fn launch_unelevated() -> bool {
    false
}

/// Called at GUI startup on Windows. Under the dual-process architecture,
/// `Rikka.exe` GUI must run at standard (Medium) integrity so Windows Explorer
/// OLE drag-and-drop works natively without UIPI blocks. If the app was launched
/// elevated (for example by an MSI upgrade or a legacy `RikkaElevatedAutostart`
/// scheduled task), clean up any legacy task and re-launch unelevated via
/// `explorer.exe`. A 10-second stamp file prevents any loop on UAC-disabled
/// Administrator accounts.
pub fn deelevate_if_needed() -> bool {
    #[cfg(windows)]
    {
        if !is_elevated() {
            return false;
        }
        let stamp = std::env::temp_dir().join("rikka-deelevate.stamp");
        let recent = std::fs::metadata(&stamp)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age < std::time::Duration::from_secs(10));
        if recent {
            return false;
        }
        if task_installed() {
            let _ = set_enabled(false, false);
        }
        let _ = std::fs::write(&stamp, b"1");
        if launch_unelevated() {
            return true;
        }
    }
    false
}

/// Called at process startup before acquiring the session lock. If the user
/// opted into elevated launch and manually started a non-elevated instance,
/// hand off to the pre-authorized Task Scheduler entry with zero UAC prompt.
pub fn handoff_if_needed() -> bool {
    #[cfg(windows)]
    {
        if !is_elevated() && task_installed() && launch_via_task() {
            return true;
        }
    }
    false
}

#[cfg(windows)]
pub fn task_installed() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME])
        .creation_flags(CREATE_NO_WINDOW)
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[cfg(not(windows))]
pub fn task_installed() -> bool {
    false
}

/// Returns true when the elevated Task Scheduler entry is installed AND
/// configured to start automatically at Windows logon (`<LogonTrigger>`).
#[cfg(windows)]
pub fn autostart_enabled() -> bool {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    std::process::Command::new("schtasks.exe")
        .args(["/Query", "/TN", TASK_NAME, "/XML"])
        .creation_flags(CREATE_NO_WINDOW)
        .stderr(std::process::Stdio::null())
        .output()
        .is_ok_and(|o| o.status.success() && xml_has_logon_trigger(&o.stdout))
}

#[cfg(not(windows))]
pub fn autostart_enabled() -> bool {
    false
}

/// Enable or disable the elevated task (optionally with an `ONLOGON` trigger).
/// Prompts UAC once via `runas` when the current process is not already elevated.
#[cfg(windows)]
pub fn set_enabled(enable: bool, autostart: bool) -> Result<(), String> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::{
        Foundation::{CloseHandle, WAIT_OBJECT_0},
        System::Threading::{GetExitCodeProcess, WaitForSingleObject},
        UI::{
            Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_HIDE,
        },
    };
    use windows::core::PCWSTR;

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let params = build_schtasks_args(enable, autostart, &exe);

    let wide = |s: &str| -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    };
    let verb = if is_elevated() {
        None
    } else {
        Some(wide("runas"))
    };
    let file = wide("schtasks.exe");
    let args = wide(&params);

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: verb.as_ref().map_or(PCWSTR::null(), |v| PCWSTR(v.as_ptr())),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: all wide string buffers outlive `ShellExecuteExW`, and `hProcess`
    // is closed before returning.
    unsafe {
        if let Err(e) = ShellExecuteExW(&raw mut info) {
            tracing::warn!(enable, error = %e, "ShellExecuteExW for schtasks failed");
            return Err(e.to_string());
        }
        if !info.hProcess.is_invalid() {
            let wait = WaitForSingleObject(info.hProcess, 20_000);
            let mut exit_code = 1u32;
            let got_code = GetExitCodeProcess(info.hProcess, &raw mut exit_code).is_ok();
            let _ = CloseHandle(info.hProcess);
            if wait != WAIT_OBJECT_0 || !got_code || exit_code != 0 {
                tracing::warn!(enable, exit_code, "schtasks elevated task update failed");
                return Err(format!("schtasks failed (exit {exit_code})"));
            }
        }
    }
    tracing::info!(enable, "updated Windows elevated Task Scheduler entry");
    Ok(())
}

#[cfg(not(windows))]
pub fn set_enabled(_enable: bool, _autostart: bool) -> Result<(), String> {
    Err("Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quoted_schtasks_args_for_autostart_and_manual_only() {
        let onlogon = build_schtasks_args(true, true, r"C:\Program Files\Rikka\Rikka.exe");
        assert!(onlogon.contains("/Create /F /RL HIGHEST /SC ONLOGON /TN RikkaElevatedAutostart"));
        assert!(onlogon.contains(r#"/TR "\"C:\Program Files\Rikka\Rikka.exe\"""#));

        let manual = build_schtasks_args(true, false, r"C:\Program Files\Rikka\Rikka.exe");
        assert!(manual.contains("/Create /F /RL HIGHEST /SC ONEVENT"));
        assert!(!manual.contains("/SC ONLOGON"));
        assert!(manual.contains(r#"/TR "\"C:\Program Files\Rikka\Rikka.exe\"""#));

        let delete = build_schtasks_args(false, false, r"C:\Program Files\Rikka\Rikka.exe");
        assert_eq!(delete, "/Delete /F /TN RikkaElevatedAutostart");
    }

    #[test]
    fn detects_logon_trigger_in_utf8_and_utf16le_task_xml() {
        let logon_xml = "<Task><Triggers><LogonTrigger><Enabled>true</Enabled></LogonTrigger></Triggers></Task>";
        let event_xml = "<Task><Triggers><EventTrigger><Enabled>true</Enabled></EventTrigger></Triggers></Task>";
        assert!(xml_has_logon_trigger(logon_xml.as_bytes()));
        assert!(!xml_has_logon_trigger(event_xml.as_bytes()));

        let mut utf16 = vec![0xFFu8, 0xFEu8];
        for unit in logon_xml.encode_utf16() {
            utf16.extend_from_slice(&unit.to_le_bytes());
        }
        assert!(xml_has_logon_trigger(&utf16));
    }
}
