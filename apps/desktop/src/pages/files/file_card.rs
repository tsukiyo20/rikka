//! Draggable file preview cards with real image thumbnails, file-type icons,
//! real basenames, and multi-file stack badges.
use super::native_drag;
use crate::theme;
use nsh_core::{element::ImageSrc, prelude::*};
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CardTone {
    /// Deep obsidian dark-glass styling for Rikka Island.
    Obsidian,
    /// Standard light/dark adaptive styling for desktop pages.
    Adaptive,
}

fn is_image_ext(ext: &str) -> bool {
    matches!(
        ext,
        "png" | "jpg" | "jpeg" | "webp" | "gif" | "bmp" | "heic" | "tiff" | "tif"
    )
}

fn is_media_ext(ext: &str) -> bool {
    matches!(
        ext,
        "mp4" | "mov" | "mkv" | "webm" | "avi" | "mp3" | "wav" | "flac" | "m4a" | "aac" | "ogg"
    )
}

fn is_archive_ext(ext: &str) -> bool {
    matches!(ext, "zip" | "tar" | "gz" | "7z" | "rar" | "dmg" | "xz")
}

pub fn file_display_name(path: &Path) -> String {
    path.file_name()
        .and_then(|n| n.to_str())
        .filter(|s| !s.is_empty())
        .map(ToOwned::to_owned)
        .unwrap_or_else(|| path.to_string_lossy().into_owned())
}

fn file_icon_for(path: &Path) -> &'static str {
    if path.is_dir() {
        return crate::ui::FILE_FOLDER;
    }
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    if is_image_ext(&ext) {
        crate::ui::FILE_IMAGE
    } else if is_media_ext(&ext) {
        crate::ui::FILE_MEDIA
    } else if is_archive_ext(&ext) {
        crate::ui::FILE_ARCHIVE
    } else {
        crate::ui::FILE_DOC
    }
}

fn preview_thumb(path: &Path, tone: CardTone) -> View {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .unwrap_or_default();
    let (thumb_bg, icon_fg) = match tone {
        CardTone::Obsidian => (theme::island_slot_hover(), theme::island_accent()),
        CardTone::Adaptive => (theme::quiet_bg(), theme::accent()),
    };

    if is_image_ext(&ext) && path.is_file() {
        let uri = path.to_string_lossy().into_owned();
        return view()
            .w(px(30.))
            .h(px(30.))
            .flex_shrink_0()
            .rounded(px(7.))
            .overflow_hidden()
            .bg(thumb_bg)
            .child(image(ImageSrc::from(uri)).w(px(30.)).h(px(30.)));
    }

    view()
        .w(px(30.))
        .h(px(30.))
        .flex_shrink_0()
        .flex_row()
        .items_center()
        .justify_center()
        .rounded(px(7.))
        .bg(thumb_bg)
        .child(crate::ui::glyph(file_icon_for(path), 16., icon_fg))
}

/// Renders a draggable file preview card. Grabbing anywhere on the card initiates
/// a native OS file drag for all `paths`.
pub fn draggable_file_card(
    paths: Vec<PathBuf>,
    tone: CardTone,
    trailing: Option<AnyElement>,
) -> View {
    let primary = paths
        .first()
        .cloned()
        .unwrap_or_else(|| PathBuf::from("file"));
    let label = file_display_name(&primary);
    let extra = paths.len().saturating_sub(1);

    let (bg, border, ink, badge_bg, badge_fg) = match tone {
        CardTone::Obsidian => (
            theme::island_slot_bg(),
            theme::island_slot_border(),
            theme::island_ink(),
            theme::island_drop_active(),
            theme::island_accent(),
        ),
        CardTone::Adaptive => (
            theme::pin_bg(),
            theme::card_border(),
            theme::ink(),
            theme::accent_tint(),
            theme::accent(),
        ),
    };

    let drag_paths = paths;
    let mut name_row = view()
        .flex_1()
        .min_w(px(0.))
        .flex_row()
        .items_center()
        .gap(px(5.))
        .child(
            text(label)
                .flex_1()
                .min_w(px(0.))
                .truncate()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ink),
        );
    if extra > 0 {
        name_row = name_row.child(
            view()
                .flex_shrink_0()
                .px(px(5.))
                .py(px(1.))
                .rounded(px(999.))
                .bg(badge_bg)
                .child(
                    text(format!("+{extra}"))
                        .text_size(px(10.5))
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(badge_fg),
                ),
        );
    }

    let mut card = view()
        .flex_1()
        .min_w(px(136.))
        .flex_row()
        .items_center()
        .gap(px(8.))
        .px(px(7.))
        .py(px(5.))
        .rounded(px(12.))
        .bg(bg)
        .border_1()
        .border_color(border)
        .child(preview_thumb(&primary, tone))
        .child(name_row)
        .on_pan_start(move |_: &PanEvent| native_drag::start(drag_paths.clone()));

    if let Some(actions) = trailing {
        card = card.child(actions);
    }
    card
}
