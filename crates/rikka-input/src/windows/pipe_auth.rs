//! Authorize the active console logon and the installed Rikka executable.
//! The service and desktop are entry points in the same binary.
use std::{mem::size_of_val, ptr::null_mut};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree},
    Security::{
        Authorization::{ConvertSidToStringSidW, GetSecurityInfo, SE_KERNEL_OBJECT},
        GetTokenInformation, IsWellKnownSid, OWNER_SECURITY_INFORMATION, PSECURITY_DESCRIPTOR,
        PSID, TOKEN_GROUPS, TokenLogonSid, WinLocalSystemSid,
    },
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        RemoteDesktop::{ProcessIdToSessionId, WTSGetActiveConsoleSessionId, WTSQueryUserToken},
        Threading::{
            GetCurrentProcessId, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

pub(super) fn descriptor(access: &str) -> Option<Vec<u16>> {
    // SAFETY: only the SYSTEM worker queries the current console token. Token
    // data is pointer-aligned and retained through SID conversion.
    unsafe {
        let mut token = null_mut();
        if WTSQueryUserToken(WTSGetActiveConsoleSessionId(), &mut token) == 0 {
            return None;
        }
        let mut groups = [0usize; 128];
        let mut len = 0;
        let ok = GetTokenInformation(
            token,
            TokenLogonSid,
            groups.as_mut_ptr().cast(),
            size_of_val(&groups) as u32,
            &mut len,
        );
        CloseHandle(token);
        if ok == 0 {
            return None;
        }
        let logon = &*groups.as_ptr().cast::<TOKEN_GROUPS>();
        let mut sid = null_mut();
        if logon.GroupCount != 1 || ConvertSidToStringSidW(logon.Groups[0].Sid, &mut sid) == 0 {
            return None;
        }
        let mut sddl: Vec<u16> = format!("D:P(A;;GA;;;SY)(A;;{access};;;")
            .encode_utf16()
            .collect();
        let mut ptr = sid;
        while *ptr != 0 {
            sddl.push(*ptr);
            ptr = ptr.add(1);
        }
        LocalFree(sid.cast());
        sddl.extend([b')' as u16, 0]);
        Some(sddl)
    }
}

pub(super) fn peer(pipe: HANDLE, client: bool) -> Option<u32> {
    let mut pid = 0;
    let mut session = 0;
    let mut own = 0;
    let mut path = vec![0u16; 32768];
    let mut len = path.len() as u32;
    // SAFETY: the caller keeps the pipe open. Query-only process handle is
    // closed before returning and the path buffer includes space for NUL.
    unsafe {
        let ok = if client {
            GetNamedPipeClientProcessId(pipe, &mut pid)
        } else {
            GetNamedPipeServerProcessId(pipe, &mut pid)
        };
        if ok == 0
            || pid == 0
            || ProcessIdToSessionId(pid, &mut session) == 0
            || ProcessIdToSessionId(GetCurrentProcessId(), &mut own) == 0
            || session != own
            || session != WTSGetActiveConsoleSessionId()
        {
            return None;
        }
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            // A standard (Medium-integrity) desktop client cannot OpenProcess a
            // LocalSystem worker PID (ERROR_ACCESS_DENIED). In that case, verify
            // that the open Named Pipe kernel object is owned by NT AUTHORITY\SYSTEM.
            if !client {
                let mut owner: PSID = null_mut();
                let mut sd: PSECURITY_DESCRIPTOR = null_mut();
                let status = GetSecurityInfo(
                    pipe,
                    SE_KERNEL_OBJECT,
                    OWNER_SECURITY_INFORMATION,
                    &raw mut owner,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    &raw mut sd,
                );
                let is_system = status == ERROR_SUCCESS
                    && !owner.is_null()
                    && IsWellKnownSid(owner, WinLocalSystemSid) != 0;
                if !sd.is_null() {
                    LocalFree(sd);
                }
                if is_system {
                    return Some(pid);
                }
                tracing::warn!(pid, status, "pipe server is not owned by LocalSystem");
            } else {
                let err = std::io::Error::last_os_error();
                tracing::warn!(pid, error = %err, "pipe client OpenProcess failed");
            }
            return None;
        }
        let ok = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut len);
        CloseHandle(process);
        if ok == 0 {
            return None;
        }
    }
    use std::os::windows::ffi::OsStrExt;
    std::env::current_exe()
        .ok()?
        .as_os_str()
        .encode_wide()
        .eq(path[..len as usize].iter().copied())
        .then_some(pid)
}
