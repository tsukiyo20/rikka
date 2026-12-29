//! Portable preferences. Never serialize a Vault, a device grant or an identity here.
use super::*;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{Read, Write},
    path::Path,
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BackupStatus {
    #[default]
    Idle,
    Busy,
    Confirm,
    Saved,
    Restored,
    Failed,
}

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Preferences {
    version: u8,
    theme: ThemeMode,
    language: LanguagePref,
    mac_shortcuts: bool,
    share_config: ShareConfig,
    hide_offline: bool,
    corners: bool,
    fullscreen: bool,
}

impl Preferences {
    pub(super) fn from_vault(v: &Vault) -> Self {
        Self {
            version: 1,
            theme: v.theme_mode,
            language: v.language,
            mac_shortcuts: v.mac_shortcuts,
            share_config: v.share_config,
            hide_offline: v.hide_offline,
            corners: v.options.corners,
            fullscreen: v.options.fullscreen,
        }
    }

    pub(super) fn apply(self, v: &mut Vault) {
        v.theme_mode = self.theme;
        v.language = self.language;
        v.mac_shortcuts = self.mac_shortcuts;
        v.share_config = self.share_config;
        v.hide_offline = self.hide_offline;
        v.options.corners = self.corners;
        v.options.fullscreen = self.fullscreen;
    }

    pub(super) fn save(&self, path: &Path) -> Result<()> {
        if !path
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("json"))
        {
            return Err("expected a .json file".into());
        }
        let mut file =
            tempfile::NamedTempFile::new_in(path.parent().ok_or("invalid destination")?)?;
        file.write_all(&serde_json::to_vec_pretty(self)?)?;
        file.as_file().sync_all()?;
        file.persist(path)?;
        Ok(())
    }

    pub(super) fn load(path: &Path) -> Result<Self> {
        const LIMIT: u64 = 65536;
        let info = fs::symlink_metadata(path)?;
        if !info.is_file() || info.len() > LIMIT {
            return Err("invalid file".into());
        }
        let mut bytes = Vec::new();
        fs::File::open(path)?
            .take(LIMIT + 1)
            .read_to_end(&mut bytes)?;
        if bytes.len() as u64 > LIMIT {
            return Err("oversize".into());
        }
        let prefs: Self = serde_json::from_slice(&bytes)?;
        if prefs.version != 1 {
            return Err("unsupported version".into());
        }
        let c = prefs.share_config;
        if c.hz != 0 {
            ShareConfig::new(c.edge, c.hz)?;
        }
        Ok(prefs)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn portable_only() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let path = dir.path().join("backup.json");
        let mut v = Vault::new()?;
        v.theme_mode = ThemeMode::Dark;
        v.cli_enabled = true;
        v.options.clipboard.insert("private-peer".into());
        Preferences::from_vault(&v).save(&path)?;
        let raw = fs::read_to_string(&path)?;
        for key in [
            "secret",
            "private-peer",
            "trusted",
            "keyboard",
            "share_enabled",
            "cli_enabled",
        ] {
            assert!(!raw.contains(key))
        }
        let mut dst = Vault::new()?;
        dst.options.block_receive.insert("other".into());
        Preferences::load(&path)?.apply(&mut dst);
        assert!(!dst.cli_enabled);
        dst.cli_enabled = true;
        Preferences::load(&path)?.apply(&mut dst);
        assert!(dst.cli_enabled);
        assert_eq!(dst.theme_mode, ThemeMode::Dark);
        assert!(dst.options.block_receive.contains("other"));
        assert!(dst.options.clipboard.is_empty());
        for bad in [
            raw.replace("\"version\": 1", "\"version\": 2"),
            raw.replacen('{', "{\"keyboard\":true,", 1),
            raw.replacen('{', "{\"cli_enabled\":true,", 1),
            " ".repeat(65537),
        ] {
            fs::write(&path, bad)?;
            assert!(Preferences::load(&path).is_err());
        }
        Ok(())
    }
}
