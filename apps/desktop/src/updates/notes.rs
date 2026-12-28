//! Release notes use native text. Only explicit HTTPS links can leave the app.
use crate::{
    i18n::{Lang, Strings},
    theme,
    ui::{caption, line, pill},
};
use nsh_base::text_view::{
    Block, Document, Inline, MarkdownOptions, Parser, TextViewClasses, TextViewLinkPressEvent,
    text_view,
};
use nsh_core::prelude::*;

pub(super) fn locale(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "en",
        Lang::ZhHans => "zh-Hans",
        Lang::ZhHant => "zh-Hant",
        Lang::Ja => "ja",
        Lang::Ko => "ko",
    }
}

// Portable builds use NSH's equivalent lookup. Only call after signature validation.
#[cfg(any(windows, test))]
pub(super) fn localize(
    asset: &mut nsh_updater::Available,
    locale: &str,
    fetch: impl FnOnce(&str) -> Option<Vec<u8>>,
) {
    if let Some(file) = nsh_updater::notes_for(&asset.localized_notes, locale)
        && file.url.starts_with("https://")
        && let Some(bytes) = fetch(&file.url)
        && let Ok(notes) = nsh_updater::open_notes(file, bytes)
        && !notes.trim().is_empty()
    {
        asset.notes = Some(notes);
    }
}

fn inlines(nodes: &mut Vec<Inline>) {
    nodes.retain_mut(|node| match node {
        Inline::Text { .. } | Inline::Code { .. } | Inline::Break => true,
        Inline::Strong { content }
        | Inline::Emphasis { content }
        | Inline::Strikethrough { content }
        | Inline::Link { content, .. } => {
            inlines(content);
            if let Inline::Link { url, content, .. } = node
                && !url.starts_with("https://")
            {
                *node = Inline::Emphasis {
                    content: std::mem::take(content),
                };
            }
            true
        }
        _ => false,
    });
}

fn blocks(nodes: &mut Vec<Block>) {
    nodes.retain_mut(|node| {
        match node {
            Block::Heading { content, .. } | Block::Paragraph { content, .. } => inlines(content),
            Block::List { items, .. } => {
                for item in items {
                    blocks(&mut item.children);
                }
            }
            Block::Blockquote { children, .. } => blocks(children),
            _ => return false,
        }
        true
    });
}

fn document(source: &str) -> Document {
    let mut doc = Parser::new()
        .options(MarkdownOptions {
            html: false,
            ..Default::default()
        })
        .markdown(source);
    blocks(&mut doc.blocks);
    doc.footnotes.clear();
    doc
}

pub(super) fn body(
    source: &str,
    versions: &str,
    channel: &'static str,
    t: &'static Strings,
) -> View {
    let doc = document(source);
    let mut body = view().flex_col().gap(px(12.)).child(
        view()
            .flex_row()
            .items_center()
            .gap(px(8.))
            .child(pill(channel))
            .child(caption(versions.to_owned())),
    );
    if !doc.blocks.is_empty() {
        body = body
            .child(
                text_view()
                    .document(Some(doc))
                    .selectable(true)
                    .classes(TextViewClasses {
                        heading1: Some("text-base font-semibold".into()),
                        heading2: Some("text-sm font-semibold".into()),
                        heading3: Some("text-sm font-semibold".into()),
                        link: Some("text-blue-500 underline".into()),
                        ..Default::default()
                    })
                    .on_link_press(|e: &TextViewLinkPressEvent| {
                        if e.url.starts_with("https://") {
                            drop(open_url(e.url.to_string()));
                        }
                    })
                    .gap(px(4.))
                    .text_size(px(13.))
                    .text_color(theme::ink()),
            )
            .child(line());
    }
    body.child(caption(t.update_question))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renders_long_notes_without_active_content() {
        let doc = document(&format!(
            "## 更新\n\n- **修复** `key` [site](https://example.com)\n- [**![img](https://blocked.example/i)**](javascript:alert)\n\n<img src='https://blocked.example/x'>\n\n{}END",
            "文".repeat(600)
        ));
        let data = serde_json::to_string(&doc).unwrap();
        assert!(doc.plain_text().ends_with("END"));
        for kind in ["heading", "list", "strong", "code", "link"] {
            assert!(data.contains(kind), "{kind}");
        }
        assert!(!data.contains("javascript:") && !data.contains("\"type\":\"image\""));
    }
    #[test]
    fn app_languages_map_to_feed_keys() {
        assert_eq!(
            [Lang::En, Lang::ZhHans, Lang::ZhHant, Lang::Ja, Lang::Ko].map(locale),
            ["en", "zh-Hans", "zh-Hant", "ja", "ko"]
        );
    }
}

#[cfg(test)]
#[test]
fn msi_only_fetches_matching_verified_translation() {
    use serde_json::json;
    let data = "修正".as_bytes();
    let config = nsh_updater::Config::parse(
        json!({
            "id":"com.rikka.app", "name":"Rikka", "version":"1.0.0",
            "url":"https://example.org/beta/latest.json",
            "publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="
        })
        .to_string()
        .as_bytes(),
    )
    .unwrap();
    let manifest = json!({
        "id":"com.rikka.app", "version":"1.1.0-beta.2", "notes":"English",
        "localizedNotes":{"ja":{"url":"https://example.org/ja.md","sha256":nsh_updater::sha256(data)}},
        "platforms":{"windows-x86_64-msi":{"url":"https://example.org/app.msi","size":8,"sha256":nsh_updater::sha256(b"test msi")}}
    });
    let body = manifest.to_string();
    let sig = nsh_updater::sign(
        "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=",
        body.as_bytes(),
    )
    .unwrap();
    let check =
        |body: &str| super::installer::check(&config, body.as_bytes(), sig.as_bytes(), true);
    assert!(check(&body.replace("ja.md", "other.md")).is_err());
    let mut asset = check(&body).unwrap().unwrap();
    localize(&mut asset, "ko", |_| panic!());
    localize(&mut asset, "ja", |_| None);
    localize(&mut asset, "ja", |_| Some(b"wrong".to_vec()));
    assert_eq!(asset.notes.as_deref(), Some("English"));
    localize(&mut asset, "ja", |url| {
        assert_eq!(url, "https://example.org/ja.md");
        Some(data.to_vec())
    });
    assert_eq!(asset.notes.as_deref(), Some("修正"));
}
