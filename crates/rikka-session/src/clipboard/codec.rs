//! Bounded rich text and PNG conversion.
use super::{Clipboard, ClipboardContext, Content, Format, LIMIT, Result};

use clipboard_rs::{RustImageData, common::RustImage};
use std::time::{SystemTime, UNIX_EPOCH};
const TEXT: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RemoteClipKind {
    Text,
    RichText,
    Image { width: u32, height: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RemoteClipPreview {
    pub kind: RemoteClipKind,
    /// Single-line truncated preview for text/rich text; empty for images.
    pub preview: String,
    pub bytes: usize,
    pub updated_at_ms: u64,
}

fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

fn compact_preview(text: &str) -> String {
    let mut out = String::new();
    let mut prev_ws = false;
    let mut count = 0usize;
    for ch in text.trim().chars() {
        if ch.is_whitespace() {
            if !prev_ws {
                out.push(' ');
                prev_ws = true;
                count += 1;
            }
        } else if !ch.is_control() {
            out.push(ch);
            prev_ws = false;
            count += 1;
        }
        if count >= 80 {
            out.push('…');
            break;
        }
    }
    out
}

pub(super) fn summarize(data: &[u8]) -> Result<RemoteClipPreview> {
    match data.split_first() {
        Some((0, body)) if data.len() <= 3 * TEXT => {
            let r: Rich = serde_json::from_slice(body)?;
            if !r.valid() {
                return Err("invalid text".into());
            }
            let has_rich = r.html.is_some() || r.rtf.is_some();
            let preview_src = if !r.text.is_empty() {
                r.text.as_str()
            } else {
                r.html.as_deref().unwrap_or("")
            };
            Ok(RemoteClipPreview {
                kind: if has_rich {
                    RemoteClipKind::RichText
                } else {
                    RemoteClipKind::Text
                },
                preview: compact_preview(preview_src),
                bytes: data.len(),
                updated_at_ms: now_ms(),
            })
        }
        Some((1, body)) if data.len() <= LIMIT => {
            let reader = image::ImageReader::with_format(
                std::io::Cursor::new(body),
                image::ImageFormat::Png,
            );
            let (width, height) = reader.into_dimensions()?;
            dimensions((width, height))?;
            Ok(RemoteClipPreview {
                kind: RemoteClipKind::Image { width, height },
                preview: String::new(),
                bytes: data.len(),
                updated_at_ms: now_ms(),
            })
        }
        _ => Err("invalid clipboard payload".into()),
    }
}

pub(super) fn decode_plain_text(data: &[u8]) -> Result<String> {
    let Some((0, body)) = data.split_first() else {
        return Err("payload is not text".into());
    };
    if data.len() > 3 * TEXT {
        return Err("text too large".into());
    }
    let r: Rich = serde_json::from_slice(body)?;
    if !r.valid() || r.text.is_empty() {
        return Err("no plain text available".into());
    }
    #[cfg(windows)]
    let text = r.text.replace("\r\n", "\n").replace('\n', "\r\n");
    #[cfg(not(windows))]
    let text = r.text;
    Ok(text)
}

pub(super) fn raw_file_payload(data: &[u8]) -> Result<(&'static str, Vec<u8>)> {
    match data.split_first() {
        Some((1, body)) if data.len() <= LIMIT => {
            let reader = image::ImageReader::with_format(
                std::io::Cursor::new(body),
                image::ImageFormat::Png,
            );
            dimensions(reader.into_dimensions()?)?;
            Ok(("png", body.to_vec()))
        }
        Some((0, body)) if data.len() <= 3 * TEXT => {
            let r: Rich = serde_json::from_slice(body)?;
            if !r.valid() {
                return Err("invalid text".into());
            }
            if !r.text.is_empty() {
                Ok(("txt", r.text.into_bytes()))
            } else if let Some(html) = r.html {
                Ok(("html", html.into_bytes()))
            } else {
                Err("empty text payload".into())
            }
        }
        _ => Err("invalid clipboard payload".into()),
    }
}
#[derive(serde::Serialize, serde::Deserialize, Debug, PartialEq)]
struct Rich {
    text: String,
    html: Option<String>,
    rtf: Option<String>,
}
impl Rich {
    fn valid(&self) -> bool {
        [
            &self.text,
            self.html.as_deref().unwrap_or(""),
            self.rtf.as_deref().unwrap_or(""),
        ]
        .iter()
        .all(|s| s.len() <= TEXT && !s.contains('\0'))
            && (!self.text.is_empty() || self.html.is_some() || self.rtf.is_some())
    }
}
/// Browsers and chat apps often place an HTML `<img>` wrapper alongside a PNG
/// with empty plain text. Prefer the image payload in that case so copied
/// images are not degraded into an empty/broken HTML snippet.
fn prefer_image(has_image: bool, plain_text: &str, has_rtf: bool) -> bool {
    has_image && plain_text.trim().is_empty() && !has_rtf
}

pub(super) fn encode(board: &ClipboardContext) -> Result<Vec<u8>> {
    let mut bytes = vec![0];
    let has_image = board.has(Format::Image);
    let plain_text = if board.has(Format::Text) {
        board.get_text().unwrap_or_default().replace("\r\n", "\n")
    } else {
        String::new()
    };
    let has_rtf = board.has(Format::Rtf);
    let has_text_like = board.has(Format::Text) || board.has(Format::Html) || has_rtf;
    if has_text_like && !prefer_image(has_image, &plain_text, has_rtf) {
        let content = Rich {
            text: plain_text,
            html: board
                .get_html()
                .ok()
                .map(|s| s.trim_end_matches('\0').into()),
            rtf: board
                .get_rich_text()
                .ok()
                .map(|s| s.trim_end_matches('\0').into()),
        };
        if !content.valid() {
            return Err("invalid text".into());
        }
        serde_json::to_writer(&mut bytes, &content)?;
        if bytes.len() > 3 * TEXT {
            return Err("text too large".into());
        }
    } else {
        let image = board.get_image()?;
        dimensions(image.get_size())?;
        bytes[0] = 1;
        bytes.extend_from_slice(image.to_png()?.get_bytes());
    }
    if bytes.len() > LIMIT {
        return Err("clipboard too large".into());
    }
    Ok(bytes)
}
fn dimensions((w, h): (u32, u32)) -> Result<()> {
    if w == 0 || h == 0 || w > 8192 || h > 8192 || u64::from(w) * u64::from(h) > 16_777_216 {
        return Err("invalid image dimensions".into());
    }
    Ok(())
}
pub(super) fn decode(data: &[u8]) -> Result<Vec<Content>> {
    match data.split_first() {
        Some((0, body)) if data.len() <= 3 * TEXT => {
            let r: Rich = serde_json::from_slice(body)?;
            if !r.valid() {
                return Err("invalid text".into());
            }
            let mut items = vec![];
            if !r.text.is_empty() {
                #[cfg(windows)]
                let text = r.text.replace("\r\n", "\n").replace('\n', "\r\n");
                #[cfg(not(windows))]
                let text = r.text;
                items.push(Content::Text(text));
            }
            if let Some(html) = r.html {
                items.push(Content::Html(html))
            }
            if let Some(rtf) = r.rtf {
                items.push(Content::Rtf(rtf))
            }
            Ok(items)
        }
        Some((1, body)) if data.len() <= LIMIT => {
            let reader = || {
                image::ImageReader::with_format(std::io::Cursor::new(body), image::ImageFormat::Png)
            };
            dimensions(reader().into_dimensions()?)?;
            let mut limits = image::Limits::default();
            limits.max_alloc = Some(128 * 1024 * 1024);
            let mut png = reader();
            png.limits(limits);
            Ok(vec![Content::Image(RustImageData::from_dynamic_image(
                png.decode()?,
            ))])
        }
        _ => Err("invalid clipboard payload".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unicode_html_rtf_and_png_are_bounded() -> Result<()> {
        let rich = Rich {
            text: "多行\n👋".into(),
            html: Some("<b>多行</b>".into()),
            rtf: Some(r"{\rtf1 test}".into()),
        };
        let mut bytes = vec![0];
        serde_json::to_writer(&mut bytes, &rich)?;
        let parts = decode(&bytes)?;
        assert!(matches!(&parts[0],Content::Text(s) if s.replace("\r\n","\n")==rich.text));
        assert!(matches!(&parts[1], Content::Html(_)));
        assert!(matches!(&parts[2], Content::Rtf(_)));
        let mut png = vec![1];
        png.extend_from_slice(
            RustImageData::from_dynamic_image(image::DynamicImage::new_rgba8(8, 4))
                .to_png()?
                .get_bytes(),
        );
        assert!(matches!(&decode(&png)?[0],Content::Image(img) if img.get_size()==(8,4)));
        assert!(dimensions((8192, 8192)).is_err());
        assert!(decode(&[1, 0, 1]).is_err());
        assert!(decode(&[5]).is_err());
        assert!(
            !Rich {
                text: "bad\0".into(),
                html: None,
                rtf: None
            }
            .valid()
        );
        assert!(prefer_image(true, "", false));
        assert!(prefer_image(true, "   \n", false));
        assert!(!prefer_image(true, "hello", false));
        assert!(!prefer_image(true, "", true));
        assert!(!prefer_image(false, "", false));
        Ok(())
    }
}
