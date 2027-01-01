//! Runs outside INSTALLDIR so Windows Installer can replace the entire product.
#![cfg_attr(windows, windows_subsystem = "windows")]
#[cfg(windows)]
mod installer;

#[cfg(windows)]
fn main() {
    if let Err(error) = worker::run() {
        worker::report(&error.to_string());
    }
}

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod worker {
    use super::installer::{self, Result};
    use std::{
        ffi::{OsStr, OsString},
        fs,
        io::{self, Write},
        os::windows::{
            ffi::{OsStrExt, OsStringExt},
            fs::OpenOptionsExt,
            io::{AsRawHandle, FromRawHandle, OwnedHandle},
            process::CommandExt,
        },
        path::PathBuf,
        process::Command,
    };
    use windows_sys::Win32::{
        Foundation::WAIT_OBJECT_0,
        System::{SystemInformation::GetSystemDirectoryW, Threading::*},
        UI::WindowsAndMessaging::*,
    };

    pub fn report(message: &str) {
        let wide: Vec<_> = message.encode_utf16().chain([0]).collect();
        // SAFETY: both strings are NUL terminated and live through the modal call.
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                wide.as_ptr(),
                windows_sys::w!("rikka Update"),
                MB_ICONWARNING | MB_OK,
            );
        }
    }

    fn parent(pid: u32) -> Result<(OwnedHandle, PathBuf)> {
        let mut buf = vec![0; 32768];
        let mut n = buf.len() as u32;
        // SAFETY: take ownership of a real process handle and bound the output buffer.
        unsafe {
            let h = OpenProcess(
                PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
                0,
                pid,
            );
            if h.is_null() {
                return Err(io::Error::last_os_error().into());
            }
            let handle = OwnedHandle::from_raw_handle(h);
            if QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut n) == 0 {
                return Err(io::Error::last_os_error().into());
            }
            let exe = PathBuf::from(OsString::from_wide(&buf[..n as usize]));
            if exe.file_name() != Some(OsStr::new("Rikka.exe"))
                || !exe.with_file_name("RikkaUpdate.exe").is_file()
            {
                return Err("Start the update from an installed copy of rikka.".into());
            }
            Ok((handle, exe))
        }
    }

    fn msiexec() -> Result<PathBuf> {
        let mut buf = vec![0; 32768];
        // SAFETY: the Windows system directory is read into the supplied buffer.
        let n = unsafe { GetSystemDirectoryW(buf.as_mut_ptr(), buf.len() as u32) } as usize;
        if n == 0 || n >= buf.len() {
            return Err(io::Error::last_os_error().into());
        }
        Ok(PathBuf::from(OsString::from_wide(&buf[..n])).join("msiexec.exe"))
    }

    pub fn run() -> Result<()> {
        let mut args = std::env::args_os().skip(1);
        let Some(pid) = args.next() else {
            return Ok(());
        };
        let (process, app) = parent(pid.to_string_lossy().parse()?)?;
        let mode = args.next().ok_or("Missing update mode")?;
        let returning = mode == OsStr::new("return-stable");
        let beta = mode == OsStr::new("beta");
        if !returning && !beta && mode != OsStr::new("stable") {
            return Err("Unknown update mode".into());
        }
        let work = std::env::current_dir()?;
        let cache = dirs::data_local_dir()
            .ok_or("Missing app data")?
            .join("com.rikka.app/updates");
        if work.parent() != Some(cache.as_path())
            || !work
                .file_name()
                .is_some_and(|v| v.to_string_lossy().starts_with("msi-"))
        {
            return Err("Invalid update folder".into());
        }
        let package = work.join("Rikka.msi");
        let config=nsh_updater::Config::parse(serde_json::json!({
            "id":"com.rikka.app","name":"rikka","version":env!("CARGO_PKG_VERSION"),
            "url":"https://github.com/","publicKey":option_env!("RIKKA_UPDATE_PUBLIC_KEY").ok_or("Missing public key")?
        }).to_string().as_bytes())?;
        let manifest = fs::read("latest.json")?;
        let signature = fs::read("latest.json.sig")?;
        let update = if returning {
            installer::stable_target(&config, &manifest, &signature, installer::PLATFORM)?
        } else {
            installer::check(&config, &manifest, &signature, beta)?
        }
        .ok_or("Installer unavailable")?;
        // Hold the verified file open, denying writes and deletion until msiexec exits.
        let mut file = fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&package)?;
        installer::copy_verified(&update, &mut file, io::sink(), |_| {})?;
        // msiexec parses PROPERTY="value with spaces" itself. Command::arg
        // would quote the entire assignment and open the installer help window.
        let directory = app.parent().ok_or("No install directory")?;
        let wide: Vec<u16> = directory.as_os_str().encode_wide().collect();
        if wide.is_empty() || wide.iter().any(|c| matches!(c, 0..=31 | 34)) {
            return Err("Invalid installation path".into());
        }
        let mut location = OsString::from("INSTALLDIR=\"");
        location.push(directory);
        // Double trailing backslashes so they do not escape the closing quote in msiexec.
        for _ in wide.iter().rev().take_while(|&&c| c == b'\\' as u16) {
            location.push("\\");
        }
        location.push("\"");
        let mut cmd = Command::new(msiexec()?);
        cmd.arg("/i")
            .arg(&package)
            .args(["/passive", "/norestart"])
            .raw_arg(location);
        if returning {
            cmd.arg("RIKKA_RETURN_STABLE=1");
        }
        io::stdout().write_all(b"READY\n")?;
        io::stdout().flush()?;
        // SAFETY: the handle refers to the original running process, even if its PID is reused.
        let exited =
            unsafe { WaitForSingleObject(process.as_raw_handle(), 60_000) } == WAIT_OBJECT_0;
        std::env::set_current_dir(cache)?;
        let status = exited.then(|| cmd.status());
        drop(file);
        for name in ["Rikka.msi", "latest.json", "latest.json.sig"] {
            let _ = fs::remove_file(work.join(name));
        }
        let _ = fs::remove_dir(&work);
        let Some(status) = status else {
            return Err("rikka did not exit. The update was cancelled.".into());
        };
        let code = status.ok().and_then(|s| s.code());
        if super::needs_restart(code) {
            report("Restart Windows to finish updating rikka.");
            return Ok(());
        }
        // After MSI rolls back a failed installation, reopen the existing app
        // before any modal dialog. Its recovery banner offers a new signed check.
        if !app.is_file() || Command::new(&app).current_dir(directory).spawn().is_err() {
            return Err(format!("rikka could not reopen after Windows Installer ({code:?}). Run the MSI from GitHub Releases to repair the installation.").into());
        }
        Ok(())
    }
}

#[cfg(any(windows, test))]
fn needs_restart(code: Option<i32>) -> bool {
    matches!(code, Some(3010 | 1641))
}
#[test]
fn only_reboot_statuses_defer_relaunch() {
    for code in [Some(0), Some(1602), Some(1603), None] {
        assert!(!needs_restart(code));
    }
    assert!(needs_restart(Some(3010)));
    assert!(needs_restart(Some(1641)));
}
