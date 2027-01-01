//! Persistent SQLite store for local identity, trusted devices, 2D topology, and settings.
use super::{Edge, Id, Result, ShareConfig};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

mod identity;
#[cfg(not(windows))]
use identity::ENVELOPE;
use identity::{protect_secret, unprotect_secret};
const DB_NAME: &str = "rikka.db";
const SCHEMA_VERSION: i32 = 2;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum LanguagePref {
    #[default]
    System,
    En,
    ZhHans,
    ZhHant,
    Ja,
    Ko,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Probe {
    // Local discovery hint. Only the resolved DisplayInfo name is advertised.
    #[serde(skip)]
    pub model: Option<String>,
    /// Manufacturer code from the display, never inferred from a product name.
    #[serde(skip)]
    pub vendor: Option<String>,
    /// Unrotated physical dimensions. Orient using the current desktop bounds.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mm: Option<(u16, u16)>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rotation: Option<u16>,
    pub fingerprint: Option<String>,
    pub input: InputStatus,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum InputStatus {
    #[default]
    Unknown,
    NoReply,
    Unsupported,
    Source(u16),
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct DisplayInfo {
    #[serde(default)]
    pub probe: Probe,
    pub id: String,
    pub name: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub scale: f32,
    pub primary: bool,
    #[serde(default)]
    pub hidden: bool,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub name: String,
    #[serde(default)]
    pub os: String,
    #[serde(default = "Edge::default_for_host")]
    pub edge: Edge,
    #[serde(default)]
    pub pos: Option<(i32, i32)>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub displays: Vec<DisplayInfo>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Vault {
    secret: Vec<u8>,
    pub trusted: BTreeMap<Id, TrustedDevice>,
    #[serde(default)]
    pub keyboard: bool,
    #[serde(default)]
    pub options: super::Options,
    pub mac_shortcuts: bool,
    pub share_enabled: bool,
    pub share_config: ShareConfig,
    #[serde(default)]
    pub hide_offline: bool,
    #[serde(default)]
    pub panels: BTreeMap<Id, super::PanelPlan>,
    #[serde(default)]
    pub relay: Option<Id>,
    #[serde(default)]
    pub relay_outputs: BTreeSet<Id>,
    #[serde(default)]
    pub presets: BTreeMap<String, super::presets::Preset>,
    #[serde(default)]
    pub local_hidden_displays: BTreeSet<String>,
    #[serde(default)]
    pub beta_updates: bool,
    pub cli_enabled: bool,
    pub verbose_input: bool,
    #[serde(default)]
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub language: LanguagePref,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Vault")
            .field("secret", &"[redacted]")
            .field("trusted_count", &self.trusted.len())
            .field("keyboard", &self.keyboard)
            .field("share_enabled", &self.share_enabled)
            .field("share_config", &self.share_config)
            .finish_non_exhaustive()
    }
}

impl Vault {
    pub fn new() -> Result<Self> {
        let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "key generation failed")?;
        Ok(Self {
            secret: secret.as_ref().to_vec(),
            trusted: BTreeMap::new(),
            keyboard: true,
            options: Default::default(),
            mac_shortcuts: true,
            share_enabled: true,
            share_config: ShareConfig::default(),
            hide_offline: false,
            relay: None,
            relay_outputs: Default::default(),
            presets: Default::default(),
            panels: Default::default(),
            local_hidden_displays: BTreeSet::new(),
            beta_updates: false,
            cli_enabled: false,
            verbose_input: false,
            theme_mode: ThemeMode::System,
            language: LanguagePref::System,
        })
    }

    pub fn key(&self) -> Result<Ed25519KeyPair> {
        Ed25519KeyPair::from_pkcs8(&self.secret).map_err(|_| "invalid identity".into())
    }

    pub fn load() -> Result<(File, Self)> {
        let dir = directory()?;
        let guard = open_lock(&dir)?;
        let vault = load_from_path(&dir.join(DB_NAME))?;
        Ok((guard, vault))
    }

    pub fn save(&self) -> Result<()> {
        let dir = directory()?;
        ensure_private_dir(&dir)?;
        save_to_path(&dir.join(DB_NAME), self)
    }
}

pub(crate) fn open_lock(dir: &Path) -> Result<File> {
    ensure_private_dir(dir)?;
    let guard = File::options()
        .create(true)
        .truncate(false)
        .read(true)
        .write(true)
        .open(dir.join("session.lock"))?;
    guard.try_lock().map_err(|_| "rikka is already running")?;
    Ok(guard)
}

pub(crate) fn audio_guard_path() -> Option<PathBuf> {
    directory().ok().map(|dir| dir.join("audio-init.guard"))
}

pub(crate) fn directory() -> Result<PathBuf> {
    let root = dirs::data_local_dir().ok_or("no application data directory")?;
    let id = crate::application_id();
    let current = root.join(id);
    if id != "com.rikka.app" {
        return Ok(current);
    }
    // Keep existing databases, identity keys and the single-instance lock together.
    let previous = root.join("dev.rikka.desktop");
    if !current.join(DB_NAME).try_exists()? && previous.join(DB_NAME).try_exists()? {
        return Ok(previous);
    }
    Ok(current)
}

fn now_unix() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

fn edge_to_str(edge: Edge) -> &'static str {
    match edge {
        Edge::Left => "left",
        Edge::Right => "right",
        Edge::Top => "top",
        Edge::Bottom => "bottom",
    }
}

fn edge_from_str(s: &str) -> Edge {
    match s {
        "left" => Edge::Left,
        "right" => Edge::Right,
        "top" => Edge::Top,
        "bottom" => Edge::Bottom,
        _ => Edge::default_for_host(),
    }
}

fn theme_to_str(mode: ThemeMode) -> &'static str {
    match mode {
        ThemeMode::System => "system",
        ThemeMode::Light => "light",
        ThemeMode::Dark => "dark",
    }
}

fn theme_from_str(s: &str) -> ThemeMode {
    match s {
        "light" => ThemeMode::Light,
        "dark" => ThemeMode::Dark,
        _ => ThemeMode::System,
    }
}

fn lang_to_str(lang: LanguagePref) -> &'static str {
    match lang {
        LanguagePref::System => "system",
        LanguagePref::En => "en",
        LanguagePref::ZhHans => "zh-Hans",
        LanguagePref::ZhHant => "zh-Hant",
        LanguagePref::Ja => "ja",
        LanguagePref::Ko => "ko",
    }
}

fn lang_from_str(s: &str) -> LanguagePref {
    match s {
        "en" => LanguagePref::En,
        "zh-Hans" => LanguagePref::ZhHans,
        "zh-Hant" => LanguagePref::ZhHant,
        "ja" => LanguagePref::Ja,
        "ko" => LanguagePref::Ko,
        _ => LanguagePref::System,
    }
}

fn ensure_private_dir(dir: &Path) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))?;
    }
    Ok(())
}

fn tighten_file_permissions(path: &Path) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        if path.exists() {
            let _ = std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600));
        }
    }
    #[cfg(not(unix))]
    {
        let _ = path;
    }
}

fn open_db(path: &Path) -> Result<Connection> {
    let mut conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&mut conn)?;
    tighten_file_permissions(path);
    Ok(conn)
}

fn migrate(conn: &mut Connection) -> Result<()> {
    let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if !(0..=SCHEMA_VERSION).contains(&version) {
        return Err("unsupported rikka database version".into());
    }
    if version == SCHEMA_VERSION {
        return Ok(());
    }
    let tx = conn.transaction()?;
    if version < 1 {
        tx.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (
                key   TEXT PRIMARY KEY,
                value BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS devices (
                id            TEXT PRIMARY KEY,
                name          TEXT NOT NULL,
                os            TEXT NOT NULL DEFAULT '',
                edge          TEXT NOT NULL DEFAULT 'right',
                paired_at     INTEGER NOT NULL DEFAULT 0,
                last_seen_at  INTEGER NOT NULL DEFAULT 0,
                pos_x         INTEGER,
                pos_y         INTEGER,
                hidden        INTEGER NOT NULL DEFAULT 0,
                displays_json TEXT NOT NULL DEFAULT '[]'
            );",
        )?;
    } else {
        tx.execute_batch(
            "ALTER TABLE devices ADD COLUMN pos_x INTEGER;
             ALTER TABLE devices ADD COLUMN pos_y INTEGER;
             ALTER TABLE devices ADD COLUMN hidden INTEGER NOT NULL DEFAULT 0;
             ALTER TABLE devices ADD COLUMN displays_json TEXT NOT NULL DEFAULT '[]';",
        )?;
    }
    tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    tx.commit()?;
    Ok(())
}

pub(crate) fn load_from_path(path: &Path) -> Result<Vault> {
    let conn = open_db(path)?;
    let raw_secret: Option<Vec<u8>> = conn
        .query_row(
            "SELECT value FROM meta WHERE key = 'identity_secret'",
            [],
            |row| row.get(0),
        )
        .optional()?;

    let Some(raw_secret) = raw_secret else {
        let existing: bool = conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM devices) OR EXISTS(SELECT 1 FROM settings)",
            [],
            |r| r.get(0),
        )?;
        if existing {
            return Err("missing identity in existing database".into());
        }
        let vault = Vault::new()?;
        drop(conn);
        save_to_path(path, &vault)?;
        return Ok(vault);
    };

    let secret = unprotect_secret(path, &raw_secret)?;
    Ed25519KeyPair::from_pkcs8(&secret).map_err(|_| "invalid identity")?;
    #[cfg(not(windows))]
    if !raw_secret.starts_with(ENVELOPE) {
        let sealed = protect_secret(path, &secret)?;
        conn.pragma_update(None, "secure_delete", true)?;
        conn.execute(
            "UPDATE meta SET value=?1 WHERE key='identity_secret'",
            [sealed],
        )?;
        conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    }

    let mut options = super::Options::default();
    let mut keyboard = true;
    let mut mac_shortcuts = true;
    let mut share_enabled = true;
    let mut default_edge = Edge::default_for_host();
    let mut default_hz = ShareConfig::default().hz;
    let mut hide_offline = false;
    let mut relay = None;
    let mut relay_outputs = BTreeSet::new();
    let mut presets = BTreeMap::new();
    let mut panels: BTreeMap<Id, super::PanelPlan> = BTreeMap::new();
    let mut local_hidden_displays = BTreeSet::new();
    let mut beta_updates = false;
    let mut cli_enabled = false;
    let mut verbose_input = false;
    let mut theme_mode = ThemeMode::System;
    let mut language = LanguagePref::System;

    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (k, v) = row?;
        match k.as_str() {
            // Defaulting malformed settings would silently remove input blocks.
            "options" => options = serde_json::from_str(&v)?,
            "mac_shortcuts" => mac_shortcuts = v == "true",
            "keyboard" => keyboard = v == "true",
            "share_enabled" => share_enabled = v.parse()?,
            "default_edge" => default_edge = edge_from_str(&v),
            "default_hz" => {
                if let Ok(hz) = v.parse::<u32>()
                    && (hz == 0 || ShareConfig::new(default_edge, hz).is_ok())
                {
                    default_hz = hz;
                }
            }
            "hide_offline" => hide_offline = v == "true",
            "relay_outputs" => relay_outputs = serde_json::from_str(&v)?,
            "relay" => relay = serde_json::from_str(&v)?,
            "presets" => presets = serde_json::from_str(&v)?,
            "panels" => panels = serde_json::from_str(&v)?,
            "local_hidden_displays" => {
                if let Ok(ids) = serde_json::from_str::<BTreeSet<String>>(&v) {
                    local_hidden_displays = ids;
                }
            }
            "beta_updates" => beta_updates = v == "true",
            "cli_enabled" => cli_enabled = v == "true",
            "verbose_input" => verbose_input = v == "true",
            "theme_mode" => theme_mode = theme_from_str(&v),
            "language" => language = lang_from_str(&v),
            _ => {}
        }
    }
    let share_config = ShareConfig {
        edge: default_edge,
        hz: default_hz,
    };

    let mut trusted = BTreeMap::new();
    let mut stmt = conn
        .prepare("SELECT id, name, os, edge, pos_x, pos_y, hidden, displays_json FROM devices")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
            row.get::<_, Option<i32>>(4)?,
            row.get::<_, Option<i32>>(5)?,
            row.get::<_, i32>(6)?,
            row.get::<_, String>(7)?,
        ))
    })?;
    for row in rows {
        let (id, name, os, edge, pos_x, pos_y, hidden, displays_json) = row?;
        let pos = pos_x.zip(pos_y);
        let displays = serde_json::from_str::<Vec<DisplayInfo>>(&displays_json).unwrap_or_default();
        trusted.insert(
            id,
            TrustedDevice {
                name,
                os,
                edge: edge_from_str(&edge),
                pos,
                hidden: hidden != 0,
                displays,
            },
        );
    }

    panels.retain(|id, p| trusted.contains_key(id) && p.valid());
    options.block_lock.retain(|id| trusted.contains_key(id));
    options.block_receive.retain(|id| trusted.contains_key(id));
    options.block_send.retain(|id| trusted.contains_key(id));
    options.game.retain(|id| trusted.contains_key(id));
    options.invert_scroll.retain(|id| trusted.contains_key(id));
    options
        .drop_destinations
        .retain(|id, _| trusted.contains_key(id));
    // The retired per-device switch must never leave a hidden eager send grant.
    options.direct_files = None;
    options.clipboard.retain(|id| trusted.contains_key(id));
    options
        .peer_shortcuts
        .retain(|id, _| trusted.contains_key(id));
    options.ddc_grants.retain(|id, _| trusted.contains_key(id));
    options.ddc_blocked.retain(|id, _| trusted.contains_key(id));
    options
        .speed
        .retain(|id, v| trusted.contains_key(id) && (50..=200).contains(v));
    Ok(Vault {
        options,
        relay_outputs,
        relay: relay.filter(|id| trusted.contains_key(id)),
        presets,
        panels,
        secret,
        trusted,
        keyboard,
        mac_shortcuts,
        share_enabled,
        share_config,
        hide_offline,
        local_hidden_displays,
        beta_updates,
        cli_enabled,
        verbose_input,
        theme_mode,
        language,
    })
}

pub(crate) fn save_to_path(path: &Path, vault: &Vault) -> Result<()> {
    let mut conn = open_db(path)?;
    let protected = protect_secret(path, &vault.secret)?;
    let now = now_unix();
    let local_hidden_json = serde_json::to_string(&vault.local_hidden_displays)?;

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('identity_secret', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![protected],
    )?;

    for (k, v) in [
        ("options", serde_json::to_string(&vault.options)?),
        ("keyboard", vault.keyboard.to_string()),
        ("mac_shortcuts", vault.mac_shortcuts.to_string()),
        (
            "share_enabled",
            if vault.share_enabled { "true" } else { "false" }.to_owned(),
        ),
        (
            "default_edge",
            edge_to_str(vault.share_config.edge).to_owned(),
        ),
        ("default_hz", vault.share_config.hz.to_string()),
        (
            "hide_offline",
            if vault.hide_offline { "true" } else { "false" }.to_owned(),
        ),
        (
            "relay_outputs",
            serde_json::to_string(&vault.relay_outputs)?,
        ),
        ("relay", serde_json::to_string(&vault.relay)?),
        ("presets", serde_json::to_string(&vault.presets)?),
        ("panels", serde_json::to_string(&vault.panels)?),
        ("local_hidden_displays", local_hidden_json),
        ("beta_updates", vault.beta_updates.to_string()),
        ("cli_enabled", vault.cli_enabled.to_string()),
        ("verbose_input", vault.verbose_input.to_string()),
        ("theme_mode", theme_to_str(vault.theme_mode).to_owned()),
        ("language", lang_to_str(vault.language).to_owned()),
    ] {
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )?;
    }

    let existing: Vec<String> = {
        let mut stmt = tx.prepare("SELECT id FROM devices")?;
        let rows = stmt.query_map([], |row| row.get(0))?;
        rows.collect::<std::result::Result<Vec<_>, _>>()?
    };
    for id in existing {
        if !vault.trusted.contains_key(&id) {
            tx.execute("DELETE FROM devices WHERE id = ?1", params![id])?;
        }
    }

    for (id, device) in &vault.trusted {
        let (pos_x, pos_y) = match device.pos {
            Some((x, y)) => (Some(x), Some(y)),
            None => (None, None),
        };
        let displays_json = serde_json::to_string(&device.displays)?;
        tx.execute(
            "INSERT INTO devices (id, name, os, edge, paired_at, last_seen_at, pos_x, pos_y, hidden, displays_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5, ?6, ?7, ?8, ?9)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                os = CASE WHEN excluded.os != '' THEN excluded.os ELSE devices.os END,
                edge = excluded.edge,
                last_seen_at = excluded.last_seen_at,
                pos_x = excluded.pos_x,
                pos_y = excluded.pos_y,
                hidden = excluded.hidden,
                displays_json = excluded.displays_json",
            params![
                id,
                device.name,
                device.os,
                edge_to_str(device.edge),
                now,
                pos_x,
                pos_y,
                i32::from(device.hidden),
                displays_json
            ],
        )?;
    }

    tx.commit()?;
    tighten_file_permissions(path);
    Ok(())
}

/// Snapshot the live WAL database without exporting credentials to plaintext.
/// Older releases may only open the schema covered by return protocol 1.
pub fn backup_before_stable_return() -> Result<()> {
    backup_for_return(&directory()?)
}

fn backup_for_return(dir: &Path) -> Result<()> {
    let db = Connection::open_with_flags(
        dir.join(DB_NAME),
        rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
    )?;
    let schema: i32 = db.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if schema != 2 || schema != SCHEMA_VERSION {
        return Err("Incompatible settings schema".into());
    }
    let tmp = tempfile::NamedTempFile::new_in(dir)?;
    db.execute(
        "VACUUM INTO ?1",
        [tmp.path().to_str().ok_or("Invalid settings path")?],
    )?;
    tmp.as_file().sync_all()?;
    tmp.persist(dir.join("before-stable.db"))?;
    Ok(())
}

#[cfg(test)]
mod tests;
