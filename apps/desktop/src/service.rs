//! Windows Service Control Manager integration for the optional
//! `RikkaInputService` (`LocalSystem`) helper that enables remote mouse and
//! keyboard input on the Windows Lock Screen and UAC prompts.

#[cfg(any(windows, test))]
pub const FLAG_SERVICE: &str = "--input-service";
#[cfg(any(windows, test))]
pub const FLAG_WORKER: &str = "--input-worker";
#[cfg(any(windows, test))]
pub const FLAG_INSTALL: &str = "--install-service";
#[cfg(any(windows, test))]
pub const FLAG_UNINSTALL: &str = "--uninstall-service";
#[cfg(any(windows, test))]
pub const FLAG_STOP: &str = "--stop-service";
#[cfg(any(windows, test))]
pub const FLAG_START: &str = "--start-service";

#[cfg(any(windows, test))]
fn build_service_binary_path(exe: &str) -> String {
    let trimmed = exe.trim_matches('"');
    format!("\"{trimmed}\" {FLAG_SERVICE}")
}

/// Handle service-specific CLI modes before GUI initialization.
/// Returns `Some(exit_code)` if the process was launched in a service/helper
/// mode and should exit immediately with that code.
pub fn handle_cli_args() -> Option<i32> {
    #[cfg(windows)]
    {
        let arg = std::env::args().nth(1)?;
        match arg.as_str() {
            FLAG_SERVICE => return Some(rikka_session::run_windows_input_service()),
            FLAG_WORKER => return Some(rikka_session::run_windows_input_worker()),
            FLAG_INSTALL => return Some(if install_direct().is_ok() { 0 } else { 1 }),
            FLAG_UNINSTALL => return Some(if uninstall_direct().is_ok() { 0 } else { 1 }),
            FLAG_STOP => return Some(if stop_direct().is_ok() { 0 } else { 1 }),
            FLAG_START => return Some(if start_direct().is_ok() { 0 } else { 1 }),
            _ => {}
        }
    }
    None
}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

/// Returns `(installed, running)` for `RikkaInputService`.
#[cfg(windows)]
pub fn status() -> (bool, bool) {
    use std::ptr::null;
    use windows_sys::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };

    let svc_name = wide(rikka_session::WINDOWS_INPUT_SERVICE_NAME);
    // SAFETY: read-only SCM status query; handles are always closed before returning.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return (false, false);
        }
        let svc = OpenServiceW(scm, svc_name.as_ptr(), SERVICE_QUERY_STATUS);
        if svc.is_null() {
            CloseServiceHandle(scm);
            return (false, false);
        }
        let mut st: SERVICE_STATUS = std::mem::zeroed();
        let running = QueryServiceStatus(svc, &raw mut st) != 0
            && st.dwCurrentState == SERVICE_RUNNING
            && rikka_session::windows_input_helper_available();
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        (true, running)
    }
}

#[cfg(not(windows))]
pub fn status() -> (bool, bool) {
    (false, false)
}

#[cfg(windows)]
pub fn install_direct() -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{
        Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_EXISTS, GetLastError},
        System::Services::{
            ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, CreateServiceW,
            OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, SC_MANAGER_CREATE_SERVICE,
            SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION,
            SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL, SERVICE_NO_CHANGE,
            SERVICE_WIN32_OWN_PROCESS, StartServiceW,
        },
    };

    let exe = std::env::current_exe()
        .map_err(|e| e.to_string())?
        .to_string_lossy()
        .into_owned();
    let bin_str = build_service_binary_path(&exe);
    tracing::info!(bin_path = %bin_str, "installing Windows RikkaInputService");
    let bin_path = wide(&bin_str);
    let svc_name = wide(rikka_session::WINDOWS_INPUT_SERVICE_NAME);
    let display_name = wide("Rikka Input Service");
    let mut description = wide(
        "Allows Rikka remote mouse and keyboard input on the Windows Lock Screen and UAC prompts.",
    );

    // SAFETY: all wide buffers outlive the Win32 SCM calls and all handles are closed.
    unsafe {
        let scm = OpenSCManagerW(
            null(),
            null(),
            SC_MANAGER_CONNECT | SC_MANAGER_CREATE_SERVICE,
        );
        if scm.is_null() {
            return Err(format!("OpenSCManagerW failed ({})", GetLastError()));
        }

        let mut svc = CreateServiceW(
            scm,
            svc_name.as_ptr(),
            display_name.as_ptr(),
            SERVICE_ALL_ACCESS,
            SERVICE_WIN32_OWN_PROCESS,
            SERVICE_AUTO_START,
            SERVICE_ERROR_NORMAL,
            bin_path.as_ptr(),
            null(),
            null_mut(),
            null(),
            null(),
            null(),
        );

        if svc.is_null() {
            let err = GetLastError();
            if err == ERROR_SERVICE_EXISTS {
                svc = OpenServiceW(scm, svc_name.as_ptr(), SERVICE_ALL_ACCESS);
                if svc.is_null() {
                    let open_err = GetLastError();
                    CloseServiceHandle(scm);
                    return Err(format!("OpenServiceW failed ({open_err})"));
                }
                let _ = ChangeServiceConfigW(
                    svc,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    bin_path.as_ptr(),
                    null(),
                    null_mut(),
                    null(),
                    null(),
                    null(),
                    display_name.as_ptr(),
                );
            } else {
                CloseServiceHandle(scm);
                return Err(format!("CreateServiceW failed ({err})"));
            }
        }

        let mut desc = SERVICE_DESCRIPTIONW {
            lpDescription: description.as_mut_ptr(),
        };
        let _ = ChangeServiceConfig2W(svc, SERVICE_CONFIG_DESCRIPTION, (&raw mut desc).cast());

        let started =
            StartServiceW(svc, 0, null()) != 0 || GetLastError() == ERROR_SERVICE_ALREADY_RUNNING;
        let start_err = if started { 0 } else { GetLastError() };

        CloseServiceHandle(svc);
        CloseServiceHandle(scm);

        if !started {
            tracing::warn!(
                win32_err = start_err,
                "StartServiceW for RikkaInputService failed"
            );
            return Err(format!("StartServiceW failed ({start_err})"));
        }
        tracing::info!("RikkaInputService installed and started");
        // Keep `SERVICE_NO_CHANGE` referenced so unused-import lints stay clean.
        let _ = SERVICE_NO_CHANGE;
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn install_direct() -> Result<(), String> {
    Err("Windows only".into())
}

#[cfg(windows)]
pub fn uninstall_direct() -> Result<(), String> {
    use std::ptr::null;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
        Storage::FileSystem::DELETE,
        System::Services::{
            CloseServiceHandle, ControlService, DeleteService, OpenSCManagerW, OpenServiceW,
            QueryServiceStatus, SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS,
            SERVICE_STATUS, SERVICE_STOP, SERVICE_STOPPED,
        },
    };

    let svc_name = wide(rikka_session::WINDOWS_INPUT_SERVICE_NAME);
    // SAFETY: stops and deletes our own registered service, closing all handles.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err(format!("OpenSCManagerW failed ({})", GetLastError()));
        }
        let svc = OpenServiceW(
            scm,
            svc_name.as_ptr(),
            SERVICE_STOP | SERVICE_QUERY_STATUS | DELETE,
        );
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            if err == ERROR_SERVICE_DOES_NOT_EXIST {
                return Ok(());
            }
            return Err(format!("OpenServiceW failed ({err})"));
        }

        let mut st: SERVICE_STATUS = std::mem::zeroed();
        let _ = ControlService(svc, SERVICE_CONTROL_STOP, &raw mut st);
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if QueryServiceStatus(svc, &raw mut st) != 0 && st.dwCurrentState == SERVICE_STOPPED {
                break;
            }
            std::thread::sleep(Duration::from_millis(100));
        }

        let deleted = DeleteService(svc) != 0;
        let del_err = if deleted { 0 } else { GetLastError() };
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);

        if !deleted {
            return Err(format!("DeleteService failed ({del_err})"));
        }
    }

    Ok(())
}

#[cfg(not(windows))]
pub fn uninstall_direct() -> Result<(), String> {
    Err("Windows only".into())
}

/// Enable or disable `RikkaInputService`. Uses direct SCM calls when already
/// elevated, or triggers a single UAC elevation of the current executable with
/// `--install-service` / `--uninstall-service`.
#[cfg(windows)]
pub fn set_enabled(enable: bool) -> Result<(), String> {
    if crate::elevated::is_elevated() {
        return if enable {
            install_direct()
        } else {
            uninstall_direct()
        };
    }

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
    let verb = wide("runas");
    let file = wide(&exe);
    let args = wide(if enable { FLAG_INSTALL } else { FLAG_UNINSTALL });

    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS,
        lpVerb: PCWSTR(verb.as_ptr()),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(args.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: wide buffers outlive `ShellExecuteExW`, and `hProcess` is closed.
    unsafe {
        if let Err(e) = ShellExecuteExW(&raw mut info) {
            tracing::warn!(enable, error = %e, "ShellExecuteExW for input service failed");
            return Err(e.to_string());
        }
        if !info.hProcess.is_invalid() {
            let wait = WaitForSingleObject(info.hProcess, 20_000);
            let mut exit_code = 1u32;
            let got_code = GetExitCodeProcess(info.hProcess, &raw mut exit_code).is_ok();
            let _ = CloseHandle(info.hProcess);
            if wait != WAIT_OBJECT_0 || !got_code || exit_code != 0 {
                tracing::warn!(enable, exit_code, "elevated service toggle failed");
                return Err(format!("service update failed (exit {exit_code})"));
            }
        }
    }
    tracing::info!(enable, "updated Windows RikkaInputService");
    Ok(())
}

#[cfg(not(windows))]
pub fn set_enabled(_enable: bool) -> Result<(), String> {
    Err("Windows only".into())
}

#[cfg(windows)]
pub fn stop_direct() -> Result<(), String> {
    use std::ptr::null;
    use std::time::{Duration, Instant};
    use windows_sys::Win32::{
        Foundation::{ERROR_SERVICE_DOES_NOT_EXIST, ERROR_SERVICE_NOT_ACTIVE, GetLastError},
        System::Services::{
            CloseServiceHandle, ControlService, OpenSCManagerW, OpenServiceW, QueryServiceStatus,
            SC_MANAGER_CONNECT, SERVICE_CONTROL_STOP, SERVICE_QUERY_STATUS, SERVICE_STATUS,
            SERVICE_STOP, SERVICE_STOPPED,
        },
    };
    let svc_name = wide(rikka_session::WINDOWS_INPUT_SERVICE_NAME);
    // SAFETY: stops our registered service and waits up to 5s for it to release Rikka.exe.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err(format!("OpenSCManagerW failed ({})", GetLastError()));
        }
        let svc = OpenServiceW(scm, svc_name.as_ptr(), SERVICE_STOP | SERVICE_QUERY_STATUS);
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            if err == ERROR_SERVICE_DOES_NOT_EXIST {
                return Ok(());
            }
            return Err(format!("OpenServiceW failed ({err})"));
        }
        let mut st: SERVICE_STATUS = std::mem::zeroed();
        let stopped = ControlService(svc, SERVICE_CONTROL_STOP, &raw mut st) != 0
            || GetLastError() == ERROR_SERVICE_NOT_ACTIVE;
        if stopped {
            let deadline = Instant::now() + Duration::from_secs(5);
            while Instant::now() < deadline {
                if QueryServiceStatus(svc, &raw mut st) != 0 && st.dwCurrentState == SERVICE_STOPPED
                {
                    break;
                }
                std::thread::sleep(Duration::from_millis(100));
            }
        }
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn stop_direct() -> Result<(), String> {
    Ok(())
}

#[cfg(windows)]
pub fn start_direct() -> Result<(), String> {
    use std::ptr::null;
    use windows_sys::Win32::{
        Foundation::{ERROR_SERVICE_ALREADY_RUNNING, ERROR_SERVICE_DOES_NOT_EXIST, GetLastError},
        System::Services::{
            CloseServiceHandle, OpenSCManagerW, OpenServiceW, SC_MANAGER_CONNECT, SERVICE_START,
            StartServiceW,
        },
    };
    let svc_name = wide(rikka_session::WINDOWS_INPUT_SERVICE_NAME);
    // SAFETY: starts our already-registered service if stopped.
    unsafe {
        let scm = OpenSCManagerW(null(), null(), SC_MANAGER_CONNECT);
        if scm.is_null() {
            return Err(format!("OpenSCManagerW failed ({})", GetLastError()));
        }
        let svc = OpenServiceW(scm, svc_name.as_ptr(), SERVICE_START);
        if svc.is_null() {
            let err = GetLastError();
            CloseServiceHandle(scm);
            if err == ERROR_SERVICE_DOES_NOT_EXIST {
                return Ok(());
            }
            return Err(format!("OpenServiceW failed ({err})"));
        }
        let ok =
            StartServiceW(svc, 0, null()) != 0 || GetLastError() == ERROR_SERVICE_ALREADY_RUNNING;
        let err = if ok { 0 } else { GetLastError() };
        CloseServiceHandle(svc);
        CloseServiceHandle(scm);
        if !ok {
            return Err(format!("StartServiceW failed ({err})"));
        }
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn start_direct() -> Result<(), String> {
    Ok(())
}

/// Gracefully stop `RikkaInputService` before an in-place MSI upgrade so
/// Windows Installer can replace `Rikka.exe` without requiring a system reboot.
pub fn stop_for_update() {
    #[cfg(windows)]
    {
        let (installed, running) = status();
        if !installed || !running {
            return;
        }
        if crate::elevated::is_elevated() {
            let _ = stop_direct();
            return;
        }
        use windows::Win32::{
            Foundation::CloseHandle,
            System::Threading::WaitForSingleObject,
            UI::{
                Shell::{SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW, ShellExecuteExW},
                WindowsAndMessaging::SW_HIDE,
            },
        };
        use windows::core::PCWSTR;
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let verb = wide("runas");
        let file = wide(&exe.to_string_lossy());
        let args = wide(FLAG_STOP);
        let mut info = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            fMask: SEE_MASK_NOCLOSEPROCESS,
            lpVerb: PCWSTR(verb.as_ptr()),
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: PCWSTR(args.as_ptr()),
            nShow: SW_HIDE.0,
            ..Default::default()
        };
        // SAFETY: wide buffers outlive `ShellExecuteExW` and `hProcess` is closed.
        unsafe {
            if ShellExecuteExW(&raw mut info).is_ok() && !info.hProcess.is_invalid() {
                let _ = WaitForSingleObject(info.hProcess, 15_000);
                let _ = CloseHandle(info.hProcess);
            }
        }
    }
}

/// On startup, if `RikkaInputService` is installed (e.g. stopped briefly during
/// an online update) and not currently running, restart it if we have permission.
pub fn ensure_running_if_installed() {
    #[cfg(windows)]
    std::thread::spawn(|| {
        let (installed, running) = status();
        if installed && !running {
            let _ = start_direct();
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quotes_service_binary_path_with_flag() {
        assert_eq!(
            build_service_binary_path(r"C:\Program Files\Rikka\Rikka.exe"),
            r#""C:\Program Files\Rikka\Rikka.exe" --input-service"#
        );
        assert_eq!(
            build_service_binary_path(r#""C:\Program Files\Rikka\Rikka.exe""#),
            r#""C:\Program Files\Rikka\Rikka.exe" --input-service"#
        );
    }
}
