//! Receiver-local policy. No destination path travels over the wire.
use super::*;
use std::{io, path::Path};

#[derive(Clone, Default, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum DropDestination {
    #[default]
    Downloads,
    Desktop,
    Folder(PathBuf),
    Application,
    Continuous,
}

impl DropDestination {
    pub(super) fn directory(&self, downloads: Option<PathBuf>) -> Result<PathBuf> {
        match self {
            Self::Desktop => dirs::desktop_dir(),
            Self::Folder(p) => Some(p.clone()),
            Self::Continuous | Self::Downloads | Self::Application => {
                downloads.or_else(dirs::download_dir)
            }
        }
        .filter(|p| p.is_absolute())
        .ok_or_else(|| "drop destination unavailable".into())
    }

    // Move every received root directly into the target directory (never wrap
    // in an extra generated subfolder), auto-renaming on name collisions.
    // When `keep_in_place` is true (an active continuous OS drag is still
    // holding the staged paths), keep the staging directory intact so the
    // receiving app can read the exact URLs on drop.
    pub(super) fn publish(
        &self,
        dir: tempfile::TempDir,
        roots: Vec<PathBuf>,
        keep_in_place: bool,
    ) -> Result<(PathBuf, Vec<PathBuf>)> {
        #[cfg(any(windows, target_os = "macos"))]
        if !keep_in_place {
            let base = dir.path().parent().ok_or("invalid destination")?.to_owned();
            let mut published = Vec::with_capacity(roots.len());
            for root in &roots {
                let src = dir.path().join(root);
                let stem = root.file_stem().ok_or("missing name")?.to_string_lossy();
                let ext = root
                    .extension()
                    .map(|e| format!(".{}", e.to_string_lossy()))
                    .unwrap_or_default();
                let mut placed = None;
                for i in 1..=1000 {
                    let path = if i == 1 {
                        base.join(root)
                    } else {
                        base.join(format!("{stem} ({i}){ext}"))
                    };
                    match move_new(&src, &path) {
                        Ok(()) => {
                            placed = Some(path);
                            break;
                        }
                        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                        Err(e) => return Err(e.into()),
                    }
                }
                published.push(placed.ok_or("too many name conflicts")?);
            }
            drop(dir);
            return Ok((base, published));
        }
        let folder = dir.keep();
        let paths = roots.iter().map(|r| folder.join(r)).collect();
        Ok((folder, paths))
    }
}

#[cfg(target_os = "macos")]
fn move_new(src: &Path, dst: &Path) -> io::Result<()> {
    use std::{ffi::CString, os::unix::ffi::OsStrExt};
    let src = CString::new(src.as_os_str().as_bytes())?;
    let dst = CString::new(dst.as_os_str().as_bytes())?;
    // SAFETY: Both NUL-terminated paths outlive this synchronous, exclusive rename.
    if unsafe { libc::renamex_np(src.as_ptr(), dst.as_ptr(), libc::RENAME_EXCL) } == 0 {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(windows)]
fn move_new(src: &Path, dst: &Path) -> io::Result<()> {
    use std::os::windows::ffi::OsStrExt;
    let wide = |p: &Path| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>();
    let (src, dst) = (wide(src), wide(dst));
    // SAFETY: Both UTF-16 NUL-terminated paths outlive this synchronous Win32
    // `MoveFileW` call, which refuses existing destinations.
    if unsafe { windows_sys::Win32::Storage::FileSystem::MoveFileW(src.as_ptr(), dst.as_ptr()) }
        != 0
    {
        Ok(())
    } else {
        Err(io::Error::last_os_error())
    }
}

#[cfg(not(any(windows, target_os = "macos")))]
fn move_new(_: &Path, _: &Path) -> io::Result<()> {
    Err(io::ErrorKind::Unsupported.into())
}

#[cfg(test)]
#[cfg(any(windows, target_os = "macos"))]
mod tests {
    use super::*;
    #[test]
    fn multi_selection_keeps_only_selected_roots_in_order() -> Result<()> {
        let base = tempfile::tempdir()?;
        let stage = tempfile::tempdir_in(base.path())?;
        std::fs::create_dir(stage.path().join("project"))?;
        std::fs::write(stage.path().join("project/data"), "inside")?;
        std::fs::write(stage.path().join("photo.png"), "photo")?;
        std::fs::write(stage.path().join(".DS_Store"), "local metadata")?;
        let (folder, paths) = DropDestination::Folder(base.path().into()).publish(
            stage,
            vec!["project".into(), "photo.png".into()],
            false,
        )?;
        assert_eq!(
            paths,
            vec![base.path().join("project"), base.path().join("photo.png")]
        );
        assert_eq!(std::fs::read(paths[0].join("data"))?, b"inside");
        assert_eq!(folder, base.path());
        Ok(())
    }

    #[test]
    fn collisions_keep_existing_files_and_export_only_received_paths() -> Result<()> {
        let base = tempfile::tempdir()?;
        let original = base.path().join("a.txt");
        std::fs::write(&original, "existing")?;
        let stage = tempfile::tempdir_in(base.path())?;
        std::fs::write(stage.path().join("a.txt"), "new")?;
        let (_, paths) = DropDestination::Desktop.publish(stage, vec!["a.txt".into()], false)?;
        assert_eq!(paths, vec![base.path().join("a (2).txt")]);
        assert_eq!(std::fs::read(original)?, b"existing");
        assert_eq!(std::fs::read(&paths[0])?, b"new");
        Ok(())
    }
}
