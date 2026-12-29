//! Shell virtual file. Format enumeration and descriptor queries do no I/O.
use rikka_session::FilePromise;
use std::mem::ManuallyDrop;
use windows::{
    Win32::{
        Foundation::*,
        System::{Com::*, DataExchange::RegisterClipboardFormatW, Memory::*},
        UI::Shell::*,
    },
    core::{BOOL, HRESULT, HSTRING, Ref, Result},
};

#[windows::core::implement(IDataObject)]
struct VirtualFile {
    file: FilePromise,
    descriptor: u16,
    contents: u16,
}
pub(super) fn object(file: FilePromise) -> Result<IDataObject> {
    // SAFETY: `CFSTR_FILEDESCRIPTORW` and `CFSTR_FILECONTENTS` are static
    // NUL-terminated UTF-16 shell format names.
    let (descriptor, contents) = unsafe {
        (
            RegisterClipboardFormatW(CFSTR_FILEDESCRIPTORW) as u16,
            RegisterClipboardFormatW(CFSTR_FILECONTENTS) as u16,
        )
    };
    if descriptor == 0 || contents == 0 {
        return Err(E_FAIL.into());
    }
    Ok(VirtualFile {
        file,
        descriptor,
        contents,
    }
    .into())
}

impl VirtualFile_Impl {
    fn formats(&self) -> [FORMATETC; 2] {
        let format = |id, index, medium: TYMED| FORMATETC {
            cfFormat: id,
            dwAspect: DVASPECT_CONTENT.0,
            lindex: index,
            tymed: medium.0 as u32,
            ..Default::default()
        };
        [
            format(self.descriptor, -1, TYMED_HGLOBAL),
            format(self.contents, 0, TYMED_ISTREAM),
        ]
    }
    fn metadata(&self) -> Result<STGMEDIUM> {
        let mut name = [0u16; 260];
        for (out, c) in name[..259].iter_mut().zip(self.file.name().encode_utf16()) {
            *out = c;
        }
        let group = FILEGROUPDESCRIPTORW {
            cItems: 1,
            fgd: [FILEDESCRIPTORW {
                dwFlags: (FD_FILESIZE.0 | FD_PROGRESSUI.0 | FD_UNICODE.0) as u32,
                nFileSizeLow: self.file.size() as u32,
                nFileSizeHigh: (self.file.size() >> 32) as u32,
                cFileName: name,
                ..Default::default()
            }],
        };
        // SAFETY: Allocates a movable `HGLOBAL` big enough for `group`, writes
        // it while locked, unlocks it, and hands ownership to OLE via `STGMEDIUM`.
        unsafe {
            let mem = GlobalAlloc(GMEM_MOVEABLE, std::mem::size_of_val(&group))?;
            let data = GlobalLock(mem);
            if data.is_null() {
                let _ = GlobalFree(Some(mem));
                return Err(E_OUTOFMEMORY.into());
            }
            data.cast::<FILEGROUPDESCRIPTORW>().write_unaligned(group);
            let _ = GlobalUnlock(mem);
            Ok(STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: mem },
                ..Default::default()
            })
        }
    }
}

impl IDataObject_Impl for VirtualFile_Impl {
    fn QueryGetData(&self, p: *const FORMATETC) -> HRESULT {
        // SAFETY: COM supplies a borrowed `FORMATETC` pointer (possibly null)
        // for the duration of `QueryGetData`.
        let Some(f) = (unsafe { p.as_ref() }) else {
            return E_POINTER;
        };
        if self.formats().iter().any(|a| {
            a.cfFormat == f.cfFormat
                && a.dwAspect == f.dwAspect
                && a.tymed & f.tymed != 0
                && a.lindex == f.lindex
        }) {
            S_OK
        } else {
            DV_E_FORMATETC
        }
    }
    fn GetData(&self, p: *const FORMATETC) -> Result<STGMEDIUM> {
        self.QueryGetData(p).ok()?;
        // SAFETY: `QueryGetData(p)` succeeded, confirming `p` is non-null and
        // points to a valid `FORMATETC` for the duration of `GetData`.
        if unsafe { (*p).cfFormat } == self.descriptor {
            return self.metadata();
        }
        let path = self.file.materialize().ok_or(E_FAIL)?;
        // SAFETY: `HSTRING` provides a NUL-terminated UTF-16 path; `SHCreateStreamOnFileEx`
        // returns an owned COM `IStream` reference.
        let stream = unsafe {
            SHCreateStreamOnFileEx(
                &HSTRING::from(path.as_os_str()),
                STGM_SHARE_DENY_WRITE.0,
                0,
                false,
                None,
            )?
        };
        Ok(STGMEDIUM {
            tymed: TYMED_ISTREAM.0 as u32,
            u: STGMEDIUM_0 {
                pstm: ManuallyDrop::new(Some(stream)),
            },
            ..Default::default()
        })
    }
    fn EnumFormatEtc(&self, direction: u32) -> Result<IEnumFORMATETC> {
        if direction != DATADIR_GET.0 as u32 {
            return Err(E_NOTIMPL.into());
        }
        // SAFETY: `self.formats()` is a valid stack slice copied by `SHCreateStdEnumFmtEtc`.
        unsafe { SHCreateStdEnumFmtEtc(&self.formats()) }
    }
    fn GetDataHere(&self, _: *const FORMATETC, _: *mut STGMEDIUM) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn GetCanonicalFormatEtc(&self, _: *const FORMATETC, _: *mut FORMATETC) -> HRESULT {
        E_NOTIMPL
    }
    fn SetData(&self, _: *const FORMATETC, _: *const STGMEDIUM, _: BOOL) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
    fn DAdvise(&self, _: *const FORMATETC, _: u32, _: Ref<IAdviseSink>) -> Result<u32> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn DUnadvise(&self, _: u32) -> Result<()> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
    fn EnumDAdvise(&self) -> Result<IEnumSTATDATA> {
        Err(OLE_E_ADVISENOTSUPPORTED.into())
    }
}
