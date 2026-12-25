//! Windows elevated autostart via Task Scheduler (`HighestAvailable`), allowing
//! Rikka's `WH_MOUSE_LL` hook to cross elevated foreground windows (such as game
//! launchers and Task Manager) without UAC prompts on login or a Session 0 service.

#[cfg(any(windows, test))]
const TASK_NAME: &str = "RikkaElevatedAutostart";

/// Build the `schtasks.exe` argument string for creating or deleting the
/// elevated logon task. Escapes double quotes inside `exe` cleanly.
#[cfg(any(windows, test))]
fn build_schtasks_args(enable: bool, exe: &str) -> String {
    if enable {
        let escaped = exe.replace('"', "\\\"");
        format!("/Create /F /RL HIGHEST /SC ONLOGON /TN {TASK_NAME} /TR \"\\\"{escaped}\\\"\"")
    } else {
        format!("/Delete /F /TN {TASK_NAME}")
    }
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

/// Enable or disable the elevated logon task. Prompts UAC once via `runas` when
/// the current process is not already elevated.
#[cfg(windows)]
pub fn set_enabled(enable: bool) -> Result<(), String> {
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
    let params = build_schtasks_args(enable, &exe);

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
        ShellExecuteExW(&raw mut info).map_err(|e| e.to_string())?;
        if !info.hProcess.is_invalid() {
            let wait = WaitForSingleObject(info.hProcess, 20_000);
            let mut exit_code = 1u32;
            let got_code = GetExitCodeProcess(info.hProcess, &raw mut exit_code).is_ok();
            let _ = CloseHandle(info.hProcess);
            if wait != WAIT_OBJECT_0 || !got_code || exit_code != 0 {
                return Err(format!("schtasks failed (exit {exit_code})"));
            }
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set_enabled(_enable: bool) -> Result<(), String> {
    Err("Windows only".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quoted_schtasks_args_for_paths_with_spaces() {
        let create = build_schtasks_args(true, r"C:\Program Files\Rikka\Rikka.exe");
        assert!(create.contains("/Create /F /RL HIGHEST /SC ONLOGON /TN RikkaElevatedAutostart"));
        assert!(create.contains(r#"/TR "\"C:\Program Files\Rikka\Rikka.exe\"""#));

        let delete = build_schtasks_args(false, r"C:\Program Files\Rikka\Rikka.exe");
        assert_eq!(delete, "/Delete /F /TN RikkaElevatedAutostart");
    }
}
