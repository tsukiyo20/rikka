//! Cross-platform local screen locking for the Sync Lock feature.

/// Immediately lock the local workstation screen.
pub(crate) fn lock_local_screen() {
    #[cfg(target_os = "macos")]
    {
        use std::ffi::CStr;
        const LIB: &CStr =
            c"/System/Library/PrivateFrameworks/login.framework/Versions/Current/login";
        const SYM: &CStr = c"SACLockScreenImmediate";
        // SAFETY: dynamically resolves Apple's standard `SACLockScreenImmediate`
        // C entrypoint (`extern "C" fn()`) and falls back to `pmset displaysleepnow`.
        let locked = unsafe {
            let handle = libc::dlopen(LIB.as_ptr(), libc::RTLD_LAZY);
            if handle.is_null() {
                false
            } else {
                let sym = libc::dlsym(handle, SYM.as_ptr());
                if sym.is_null() {
                    libc::dlclose(handle);
                    false
                } else {
                    let func: unsafe extern "C" fn() = std::mem::transmute(sym);
                    func();
                    libc::dlclose(handle);
                    true
                }
            }
        };
        if !locked
            && let Err(err) = std::process::Command::new("/usr/bin/pmset")
                .arg("displaysleepnow")
                .status()
        {
            tracing::warn!(error = %err, "macOS fallback pmset displaysleepnow failed");
        }
    }

    #[cfg(windows)]
    {
        use windows_sys::Win32::System::Shutdown::LockWorkStation;
        // SAFETY: standard Win32 call to lock the interactive workstation desktop.
        if unsafe { LockWorkStation() } == 0 {
            let err = std::io::Error::last_os_error();
            tracing::warn!(error = %err, "Windows LockWorkStation failed");
        }
    }

    #[cfg(target_os = "linux")]
    {
        if let Err(err) = std::process::Command::new("loginctl")
            .arg("lock-session")
            .status()
        {
            tracing::warn!(error = %err, "Linux loginctl lock-session failed");
        }
    }
}
