//! Per-user Windows Explorer right-click context menu ("Paste as File")
//! backed by `HKCU\Software\Classes` (requires zero UAC elevation).

#[cfg(any(windows, test))]
pub const FLAG_PASTE_AS_FILE: &str = "--paste-as-file";

#[cfg(any(windows, test))]
fn build_command_value(exe: &str, placeholder: &str) -> String {
    let trimmed = exe.trim_matches('"');
    format!("\"{trimmed}\" {FLAG_PASTE_AS_FILE} \"{placeholder}\"")
}

/// Handle `--paste-as-file <dir>` before GUI initialization so right-clicking
/// in Windows Explorer saves the clipboard file immediately and exits.
pub fn handle_cli_args() -> Option<i32> {
    let mut args = std::env::args().skip(1);
    let flag = args.next()?;
    if flag != "--paste-as-file" {
        return None;
    }
    let dir = args.next()?;
    let target = std::path::PathBuf::from(dir);
    match rikka_session::paste_clipboard_as_file(&target) {
        Ok(_) => Some(0),
        Err(_) => Some(1),
    }
}

#[cfg(windows)]
const BG_KEY: &str = r"Software\Classes\Directory\Background\shell\RikkaPasteAsFile";
#[cfg(windows)]
const DIR_KEY: &str = r"Software\Classes\Directory\shell\RikkaPasteAsFile";

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    OsStr::new(s)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

#[cfg(windows)]
pub fn is_installed() -> bool {
    use std::ptr::null_mut;
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_READ, RegCloseKey, RegOpenKeyExW,
    };
    let sub = wide(BG_KEY);
    let mut hkey: HKEY = null_mut();
    // SAFETY: read-only per-user registry key existence check.
    unsafe {
        if RegOpenKeyExW(HKEY_CURRENT_USER, sub.as_ptr(), 0, KEY_READ, &raw mut hkey) == 0 {
            RegCloseKey(hkey);
            true
        } else {
            false
        }
    }
}

#[cfg(not(windows))]
pub fn is_installed() -> bool {
    false
}

#[cfg(windows)]
fn write_reg_sz(subkey: &str, value_name: Option<&str>, data: &str) -> Result<(), String> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::System::Registry::{
        HKEY, HKEY_CURRENT_USER, KEY_WRITE, REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey,
        RegCreateKeyExW, RegSetValueExW,
    };
    let sub = wide(subkey);
    let name = value_name.map(wide);
    let val = wide(data);
    let mut hkey: HKEY = null_mut();
    // SAFETY: writes a UTF-16LE NUL-terminated string under HKCU.
    unsafe {
        let rc = RegCreateKeyExW(
            HKEY_CURRENT_USER,
            sub.as_ptr(),
            0,
            null(),
            REG_OPTION_NON_VOLATILE,
            KEY_WRITE,
            null(),
            &raw mut hkey,
            null_mut(),
        );
        if rc != 0 {
            return Err(format!("RegCreateKeyExW failed ({rc})"));
        }
        let rc2 = RegSetValueExW(
            hkey,
            name.as_ref().map_or(null(), |v| v.as_ptr()),
            0,
            REG_SZ,
            val.as_ptr().cast(),
            (val.len() * std::mem::size_of::<u16>()) as u32,
        );
        RegCloseKey(hkey);
        if rc2 != 0 {
            return Err(format!("RegSetValueExW failed ({rc2})"));
        }
    }
    Ok(())
}

#[cfg(windows)]
pub fn set_enabled(enable: bool, label: &str) -> Result<(), String> {
    use windows_sys::Win32::System::Registry::{HKEY_CURRENT_USER, RegDeleteTreeW};
    if enable {
        let exe = std::env::current_exe()
            .map_err(|e| e.to_string())?
            .to_string_lossy()
            .into_owned();
        let icon = format!("\"{}\",0", exe.trim_matches('"'));
        for (base, placeholder) in [(BG_KEY, "%V"), (DIR_KEY, "%1")] {
            write_reg_sz(base, None, label)?;
            write_reg_sz(base, Some("Icon"), &icon)?;
            write_reg_sz(
                &format!(r"{base}\command"),
                None,
                &build_command_value(&exe, placeholder),
            )?;
        }
        Ok(())
    } else {
        for base in [BG_KEY, DIR_KEY] {
            let sub = wide(base);
            // SAFETY: deletes our own per-user Explorer shell key under HKCU.
            unsafe {
                let _ = RegDeleteTreeW(HKEY_CURRENT_USER, sub.as_ptr());
            }
        }
        Ok(())
    }
}

#[cfg(not(windows))]
pub fn set_enabled(_enable: bool, _label: &str) -> Result<(), String> {
    Err("Windows only".into())
}

/// Silently refresh the Explorer right-click command path on startup if the
/// user enabled Paste as File, preventing stale paths after upgrades or moves.
pub fn refresh_path_if_installed() {
    #[cfg(windows)]
    if is_installed() {
        let Ok(exe) = std::env::current_exe() else {
            return;
        };
        let exe = exe.to_string_lossy().into_owned();
        let icon = format!("\"{}\",0", exe.trim_matches('"'));
        for (base, placeholder) in [(BG_KEY, "%V"), (DIR_KEY, "%1")] {
            if let Err(err) = write_reg_sz(base, Some("Icon"), &icon) {
                tracing::warn!(key = base, error = %err, "failed to refresh Paste-as-File icon");
            }
            if let Err(err) = write_reg_sz(
                &format!(r"{base}\command"),
                None,
                &build_command_value(&exe, placeholder),
            ) {
                tracing::warn!(key = base, error = %err, "failed to refresh Paste-as-File command");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_quoted_explorer_command_values() {
        assert_eq!(
            build_command_value(r"C:\Program Files\Rikka\Rikka.exe", "%V"),
            r#""C:\Program Files\Rikka\Rikka.exe" --paste-as-file "%V""#
        );
        assert_eq!(
            build_command_value(r#""C:\Program Files\Rikka\Rikka.exe""#, "%1"),
            r#""C:\Program Files\Rikka\Rikka.exe" --paste-as-file "%1""#
        );
    }
}
