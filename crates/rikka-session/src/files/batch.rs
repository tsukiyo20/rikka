//! Portable manifests. Source paths stay local. Only regular files and
//! explicitly listed directories are materialized in a fresh batch directory.
use super::*;
use ring::digest::{Context, SHA256};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    io::{Read, Seek, Write},
    path::Path,
};

const MAX_ENTRIES: usize = 8192;
const MAX_BYTES: u64 = 8 * 1024 * 1024 * 1024;
#[derive(Serialize, Deserialize, Debug, PartialEq)]
pub(super) struct Item {
    path: String,
    size: u64,
    hash: Option<[u8; 32]>,
}

pub(super) fn valid_name(s: &str) -> bool {
    let base = s
        .split('.')
        .next()
        .unwrap_or_default()
        .trim_end()
        .to_uppercase();
    !s.is_empty()
        && s.len() <= 240
        && !s.ends_with([' ', '.'])
        && !s.contains(['\\', ':', '*', '?', '"', '<', '>', '|'])
        && !s
            .chars()
            .any(|c| c.is_control() || matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && !matches!(
            base.as_str(),
            "CON" | "AUX" | "NUL" | "PRN" | "CONIN$" | "CONOUT$"
        )
        && !["COM", "LPT"].iter().any(|p| {
            base.strip_prefix(p)
                .is_some_and(|v| v.chars().count() == 1 && "0123456789¹²³".contains(v))
        })
}
pub(super) fn roots(items: &[Item]) -> Vec<PathBuf> {
    items
        .iter()
        .filter(|i| !i.path.contains('/'))
        .map(|i| PathBuf::from(&i.path))
        .collect()
}

pub(super) fn describe(items: &[Item], state: &mut Transfer) -> Result<()> {
    if items.is_empty() || items.len() > MAX_ENTRIES {
        return Err("invalid count".into());
    }
    let mut seen = BTreeMap::new();
    let mut total = 0u64;
    for item in items {
        let path = &item.path;
        if path.len() > 1024
            || path.split('/').count() > 32
            || !path.split('/').all(valid_name)
            || path
                .rsplit_once('/')
                .is_some_and(|(p, _)| seen.get(&p.to_lowercase()) != Some(&true))
            || seen
                .insert(path.to_lowercase(), item.hash.is_none())
                .is_some()
            || item.hash.is_none() && item.size != 0
            || item.size > MAX_BYTES - total
        {
            return Err("invalid file list".into());
        }
        total += item.size;
    }
    state.total = total;
    state.count = items.len();
    state.name = items
        .iter()
        .filter(|i| !i.path.contains('/'))
        .take(4)
        .map(|i| i.path.as_str())
        .collect::<Vec<_>>()
        .join("  ·  ");
    Ok(())
}

fn digest(
    input: &mut impl Read,
    mut output: impl Write,
    size: u64,
    halt: &AtomicBool,
) -> Result<[u8; 32]> {
    let mut hash = Context::new(&SHA256);
    let mut buf = vec![0; CHUNK];
    let mut left = size;
    while left > 0 {
        if halt.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        let n = left.min(CHUNK as u64) as usize;
        input.read_exact(&mut buf[..n])?;
        hash.update(&buf[..n]);
        output.write_all(&buf[..n])?;
        left -= n as u64;
    }
    Ok(hash.finish().as_ref().try_into()?)
}
pub(super) struct Source {
    pub items: Vec<Item>,
    pub data: std::fs::File,
    total: u64,
    limit: u64,
}
impl Source {
    pub fn scan(paths: Vec<PathBuf>, halt: &AtomicBool, automatic: bool) -> Result<Self> {
        let mut batch = Self {
            items: vec![],
            data: tempfile::tempfile()?,
            total: 0,
            limit: if automatic { AUTO_LIMIT } else { MAX_BYTES },
        };
        for path in paths {
            #[cfg(windows)]
            if !matches!(path.components().next(),Some(std::path::Component::Prefix(p)) if matches!(p.kind(),std::path::Prefix::Disk(_)|std::path::Prefix::VerbatimDisk(_)))
            {
                return Err("local drives only".into());
            }
            if !path.is_absolute() {
                return Err("expected local path".into());
            }
            batch.add(&path, "", halt)?;
        }
        Ok(batch)
    }
    fn add(&mut self, path: &Path, parent: &str, halt: &AtomicBool) -> Result<()> {
        if halt.load(Ordering::Acquire) || self.items.len() >= MAX_ENTRIES {
            return Err("batch unavailable".into());
        }
        let name = path
            .file_name()
            .and_then(|v| v.to_str())
            .filter(|v| valid_name(v))
            .ok_or("invalid name")?;
        let rel = format!("{parent}{name}");
        if rel.len() > 1024 || rel.split('/').count() > 32 {
            return Err("too deep".into());
        }
        let meta = path.symlink_metadata()?;
        #[cfg(windows)]
        if std::os::windows::fs::MetadataExt::file_attributes(&meta) & 0x400 != 0 {
            return Err("reparse point".into());
        }
        if meta.is_dir() {
            self.items.push(Item {
                path: rel.clone(),
                size: 0,
                hash: None,
            });
            let mut children = std::fs::read_dir(path)?
                .take(MAX_ENTRIES + 1)
                .map(|e| e.map(|v| v.path()))
                .collect::<std::io::Result<Vec<_>>>()?;
            if children.len() > MAX_ENTRIES - self.items.len() {
                return Err("too many files".into());
            }
            children.sort();
            for child in children {
                self.add(&child, &format!("{rel}/"), halt)?;
            }
        } else if meta.is_file() && meta.len() <= self.limit - self.total {
            let size = meta.len();
            super::space::single(&std::env::temp_dir(), size)?;
            let mut file = std::fs::File::open(path)?;
            // Send the exact bytes selected, even if the source is edited
            // while the recipient is reading the offer.
            let hash = digest(&mut file, &mut self.data, size, halt)?;
            self.items.push(Item {
                path: rel,
                size,
                hash: Some(hash),
            });
            self.total += size;
        } else {
            return Err("unsupported file".into());
        }
        Ok(())
    }
}

pub(super) fn unpack(
    mut file: std::fs::File,
    items: &[Item],
    base: &Path,
    halt: &AtomicBool,
) -> Result<tempfile::TempDir> {
    file.rewind()?;
    super::space::single(base, items.iter().map(|i| i.size).sum())?;
    let dir = tempfile::Builder::new().prefix("Rikka-").tempdir_in(base)?;
    for item in items {
        if halt.load(Ordering::Acquire) {
            return Err("cancelled".into());
        }
        let path = dir.path().join(&item.path);
        if let Some(hash) = item.hash {
            let mut out = std::fs::File::create_new(path)?;
            if digest(&mut file, &mut out, item.size, halt)? != hash {
                return Err("file changed or corrupt".into());
            }
            out.sync_all()?;
        } else {
            std::fs::create_dir(path)?;
        }
    }
    Ok(dir)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rejects_ambiguous_and_escaping_paths() {
        let dir = |name: &str| Item {
            path: name.into(),
            size: 0,
            hash: None,
        };
        for name in [
            "../escape",
            "/abs",
            "a/b",
            "x\\..\\secret",
            "NUL.txt",
            "COM1",
            "x:ads",
            "..",
            "a.",
            "a ",
            "/",
            "",
            "a\u{202e}txt",
        ] {
            assert!(
                describe(&[dir(name)], &mut Transfer::default()).is_err(),
                "{name}"
            );
        }
        assert!(describe(&[dir("Foo"), dir("foo")], &mut Transfer::default()).is_err());
        assert!(
            describe(
                &[Item {
                    path: "a".into(),
                    size: MAX_BYTES + 1,
                    hash: Some([0; 32])
                }],
                &mut Transfer::default()
            )
            .is_err()
        );
    }
    #[test]
    fn failed_digest_cleans_destination_and_preserves_existing_files() -> Result<()> {
        let d = tempfile::tempdir()?;
        let path = d.path().join("saved");
        std::fs::write(&path, b"keep")?;
        let mut data = tempfile::tempfile()?;
        data.write_all(b"oops")?;
        let item = Item {
            path: "saved".into(),
            size: 4,
            hash: Some([0; 32]),
        };
        assert!(unpack(data, &[item], d.path(), &AtomicBool::default()).is_err());
        assert_eq!(std::fs::read(path)?, b"keep");
        assert_eq!(std::fs::read_dir(d.path())?.count(), 1);
        Ok(())
    }
    #[cfg(unix)]
    #[test]
    fn refuses_symlinks() -> Result<()> {
        let d = tempfile::tempdir()?;
        std::os::unix::fs::symlink(d.path(), d.path().join("loop"))?;
        assert!(Source::scan(vec![d.path().into()], &AtomicBool::default(), false).is_err());
        Ok(())
    }
}
