//! Save clipboard images or text directly as local files ("Paste as File").
use crate::Result;
use clipboard_rs::{Clipboard, ClipboardContext, ContentFormat, common::RustImage};
use std::{
    fs::OpenOptions,
    io::Write,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

fn unique_file_path(dir: &Path, stem: &str, ext: &str) -> Result<PathBuf> {
    if !dir.is_dir() {
        return Err("target directory does not exist".into());
    }
    for i in 1..=1000 {
        let name = if i == 1 {
            format!("{stem}.{ext}")
        } else {
            format!("{stem} ({i}).{ext}")
        };
        let candidate = dir.join(name);
        if !candidate.exists() {
            return Ok(candidate);
        }
    }
    Err("too many file name collisions".into())
}

fn write_unique(dir: &Path, stem: &str, ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    let path = unique_file_path(dir, stem, ext)?;
    let mut file = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&path)?;
    file.write_all(bytes)?;
    file.flush()?;
    Ok(path)
}

fn timestamp_stem() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    format!("rikka-Clipboard-{secs}")
}

/// Save raw clipboard bytes (e.g. PNG or UTF-8 text from a cached remote
/// clipboard) into Downloads with a unique filename.
pub(crate) fn save_bytes_as_file(ext: &str, bytes: &[u8]) -> Result<PathBuf> {
    let dir = dirs::download_dir()
        .or_else(dirs::desktop_dir)
        .ok_or("Downloads directory unavailable")?;
    let stem = timestamp_stem();
    write_unique(&dir, &stem, ext, bytes)
}

/// Write the current clipboard image (as `.png`), text (as `.txt`), or HTML
/// (as `.html`) directly into `target_dir` and return the created file path.
pub fn paste_clipboard_as_file(target_dir: &Path) -> Result<PathBuf> {
    let board = ClipboardContext::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    let stem = timestamp_stem();

    let has_image = board.has(ContentFormat::Image);
    let plain_text = if board.has(ContentFormat::Text) {
        board.get_text().unwrap_or_default()
    } else {
        String::new()
    };

    if has_image && plain_text.trim().is_empty() {
        let img = board
            .get_image()
            .map_err(|e| format!("failed to read clipboard image: {e}"))?;
        let png = img
            .to_png()
            .map_err(|e| format!("failed to encode clipboard image as PNG: {e}"))?;
        return write_unique(target_dir, &stem, "png", png.get_bytes());
    }

    if !plain_text.is_empty() {
        return write_unique(target_dir, &stem, "txt", plain_text.as_bytes());
    }

    if has_image {
        let img = board
            .get_image()
            .map_err(|e| format!("failed to read clipboard image: {e}"))?;
        let png = img
            .to_png()
            .map_err(|e| format!("failed to encode clipboard image as PNG: {e}"))?;
        return write_unique(target_dir, &stem, "png", png.get_bytes());
    }

    if board.has(ContentFormat::Html)
        && let Ok(html) = board.get_html()
        && !html.trim().is_empty()
    {
        return write_unique(target_dir, &stem, "html", html.as_bytes());
    }

    Err("clipboard does not contain an image or text".into())
}

/// Save the current clipboard image/text into the user's Downloads folder and
/// place that file onto the OS clipboard so `Cmd+V` / `Ctrl+V` pastes it as a
/// file in Finder, Explorer, chat apps, or browser upload dialogs.
pub fn clipboard_to_file_on_pasteboard() -> Result<PathBuf> {
    let dir = dirs::download_dir()
        .or_else(dirs::desktop_dir)
        .ok_or("Downloads directory unavailable")?;
    let path = paste_clipboard_as_file(&dir)?;
    let board = ClipboardContext::new().map_err(|e| format!("clipboard unavailable: {e}"))?;
    let uri = path.to_string_lossy().into_owned();
    board
        .set_files(vec![uri])
        .map_err(|e| format!("failed to place file on clipboard: {e}"))?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn write_unique_avoids_collisions_and_writes_bytes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let p1 = write_unique(dir.path(), "rikka-Clipboard-1", "txt", b"first")?;
        let p2 = write_unique(dir.path(), "rikka-Clipboard-1", "txt", b"second")?;
        assert_eq!(p1.file_name().unwrap(), "rikka-Clipboard-1.txt");
        assert_eq!(p2.file_name().unwrap(), "rikka-Clipboard-1 (2).txt");
        assert_eq!(std::fs::read(&p1)?, b"first");
        assert_eq!(std::fs::read(&p2)?, b"second");
        Ok(())
    }
}
