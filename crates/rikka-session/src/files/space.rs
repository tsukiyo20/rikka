//! Check both staging and destination volumes, accounting for resumed bytes.
use std::{io, path::Path};
#[derive(Clone, Copy)]
struct Volume {
    id: u64,
    free: u64,
}

#[cfg(unix)]
fn volume(path: &Path) -> io::Result<Volume> {
    use std::os::unix::{ffi::OsStrExt, fs::MetadataExt};
    let id = path.metadata()?.dev();
    let path = std::ffi::CString::new(path.as_os_str().as_bytes())?;
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: the path remains terminated and statvfs initializes info on success.
    let info = unsafe {
        if libc::statvfs(path.as_ptr(), info.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        info.assume_init()
    };
    Ok(Volume {
        id,
        free: (info.f_bavail as u128 * info.f_frsize as u128).min(u64::MAX as u128) as u64,
    })
}
#[cfg(windows)]
fn volume(path: &Path) -> io::Result<Volume> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDiskFreeSpaceExW, GetVolumeInformationW};
    let mut path: Vec<_> = path.canonicalize()?.as_os_str().encode_wide().collect();
    if path.last() != Some(&92) {
        path.push(92);
    }
    path.push(0);
    let mut free = 0;
    let mut serial = 0;
    let null = std::ptr::null_mut();
    // SAFETY: terminated directory path and writable outputs. Unused outputs are optional.
    unsafe {
        if GetDiskFreeSpaceExW(path.as_ptr(), &mut free, null, null) == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut root = vec![0u16; 32768];
        if windows_sys::Win32::Storage::FileSystem::GetVolumePathNameW(
            path.as_ptr(),
            root.as_mut_ptr(),
            root.len() as u32,
        ) == 0
            || GetVolumeInformationW(
                root.as_ptr(),
                std::ptr::null_mut(),
                0,
                &mut serial,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                0,
            ) == 0
        {
            return Err(io::Error::last_os_error());
        }
    }
    Ok(Volume {
        id: serial.into(),
        free,
    })
}
fn check(free: u64, need: u64) -> io::Result<()> {
    if free < need {
        return Err(io::ErrorKind::StorageFull.into());
    }
    Ok(())
}
fn budget(temp: Volume, dest: Volume, total: u64, done: u64) -> io::Result<()> {
    let remaining = total.saturating_sub(done);
    if temp.id == dest.id {
        check(temp.free.min(dest.free), remaining.saturating_add(total))
    } else {
        check(temp.free, remaining)?;
        check(dest.free, total)
    }
}
pub(super) fn single(path: &Path, bytes: u64) -> io::Result<()> {
    check(volume(path)?.free, bytes)
}
pub(super) fn receive(base: &Path, total: u64, done: u64) -> io::Result<()> {
    budget(volume(&std::env::temp_dir())?, volume(base)?, total, done)
}
#[test]
fn staging_and_output_share_space_only_on_the_same_volume() {
    let a = Volume { id: 1, free: 150 };
    let b = Volume { id: 2, free: 100 };
    assert_eq!(
        budget(a, a, 100, 0).unwrap_err().kind(),
        io::ErrorKind::StorageFull
    );
    assert!(budget(a, a, 100, 50).is_ok());
    assert!(budget(a, b, 100, 0).is_ok());
    assert!(budget(a, b, 101, 100).is_err());
    assert!(budget(b, Volume { free: 200, ..a }, 101, 0).is_err());
}
