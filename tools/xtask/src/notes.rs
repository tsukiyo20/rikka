//! Build and verify immutable translated Markdown release notes.
use crate::{Result, sha256_hex};
use serde_json::{Map, Value, json};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};

pub const LOCALES: &[&str] = &["zh-Hans", "zh-Hant", "ja", "ko"];
pub const LIMIT: usize = 64 * 1024;

pub fn filename(locale: &str) -> String {
    format!("notes.{locale}.md")
}

pub fn read(path: &Path) -> Result<Vec<u8>> {
    let data = fs::read(path)?;
    if data.is_empty() || data.len() > LIMIT || data.contains(&0) {
        return Err(format!(
            "Expected nonempty UTF-8 Markdown up to {LIMIT} bytes: {}",
            path.display()
        )
        .into());
    }
    let text = std::str::from_utf8(&data).map_err(|_| {
        format!(
            "Expected nonempty UTF-8 Markdown up to {LIMIT} bytes: {}",
            path.display()
        )
    })?;
    if text.trim().is_empty() {
        return Err(format!(
            "Expected nonempty UTF-8 Markdown up to {LIMIT} bytes: {}",
            path.display()
        )
        .into());
    }
    Ok(data)
}

pub fn prepare(source: &Path, output: &Path, base: &str) -> Result<Map<String, Value>> {
    let english = String::from_utf8(read(source)?)?;
    let mut fields = Map::new();
    fields.insert("notes".into(), Value::String(english));

    let mut translated = BTreeMap::new();
    for &locale in LOCALES {
        let mut path = source.to_path_buf();
        path.set_extension(format!("{locale}.md"));
        if !path.exists() {
            continue;
        }
        let data = read(&path)?;
        let name = filename(locale);
        fs::write(output.join(&name), &data)?;
        translated.insert(
            locale.to_string(),
            json!({
                "url": format!("{base}/{name}"),
                "sha256": sha256_hex(&data),
            }),
        );
    }
    if !translated.is_empty() {
        fields.insert(
            "localizedNotes".into(),
            Value::Object(translated.into_iter().collect()),
        );
    }
    Ok(fields)
}

pub fn verify(folder: &Path, require_all: bool) -> Result<BTreeSet<String>> {
    let manifest_bytes = fs::read(folder.join("latest.json"))?;
    let manifest: Value = serde_json::from_slice(&manifest_bytes)?;
    let files = manifest
        .get("localizedNotes")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();

    if require_all {
        let keys: BTreeSet<&str> = files.keys().map(String::as_str).collect();
        let expected: BTreeSet<&str> = LOCALES.iter().copied().collect();
        if keys != expected {
            return Err(
                "Publication requires Simplified and Traditional Chinese, Japanese and Korean notes"
                    .into(),
            );
        }
    }

    let mut names = BTreeSet::new();
    for (locale, spec) in &files {
        if !LOCALES.contains(&locale.as_str()) {
            return Err("Unknown release notes language".into());
        }
        let name = filename(locale);
        let url = spec.get("url").and_then(Value::as_str).unwrap_or("");
        let sha = spec.get("sha256").and_then(Value::as_str).unwrap_or("");
        if !url.ends_with(&format!("/{name}")) || sha256_hex(&read(&folder.join(&name))?) != sha {
            return Err(format!("Invalid translated notes: {name}").into());
        }
        names.insert(name);
    }
    Ok(names)
}

pub fn cli(args: &[String]) -> Result<()> {
    let mut require_all = false;
    let mut dir: Option<PathBuf> = None;
    for arg in args {
        if arg == "--require-all" {
            require_all = true;
        } else if dir.is_none() {
            dir = Some(PathBuf::from(arg));
        } else {
            return Err(format!("unexpected argument: {arg}").into());
        }
    }
    let dir = dir.ok_or("usage: cargo xtask verify-notes <dir> [--require-all]")?;
    verify(&dir, require_all)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prepares_and_verifies_localized_notes() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let src = dir.path().join("notes.md");
        fs::write(&src, "English notes\n")?;
        for &loc in LOCALES {
            fs::write(
                dir.path().join(format!("notes.{loc}.md")),
                format!("{loc} notes\n"),
            )?;
        }
        let out = dir.path().join("out");
        fs::create_dir(&out)?;
        let fields = prepare(&src, &out, "https://example.com/v1.0.0")?;
        fs::write(
            out.join("latest.json"),
            serde_json::to_vec_pretty(&Value::Object(fields))?,
        )?;
        let names = verify(&out, true)?;
        assert_eq!(names.len(), LOCALES.len());
        Ok(())
    }
}
