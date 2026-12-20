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

const DB_NAME: &str = "orvyn.db";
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

#[derive(Clone, Debug, Serialize, Deserialize)]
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
    pub theme_mode: ThemeMode,
    #[serde(default)]
    pub language: LanguagePref,
}

impl Vault {
    pub fn new() -> Result<Self> {
        let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "key generation failed")?;
        Ok(Self {
            secret: secret.as_ref().to_vec(),
            trusted: BTreeMap::new(),
            keyboard: false,
            options: Default::default(),
            mac_shortcuts: false,
            share_enabled: true,
            share_config: ShareConfig::default(),
            hide_offline: false,
            relay: None,
            relay_outputs: Default::default(),
            presets: Default::default(),
            panels: Default::default(),
            local_hidden_displays: BTreeSet::new(),
            theme_mode: ThemeMode::System,
            language: LanguagePref::System,
        })
    }

    pub fn key(&self) -> Result<Ed25519KeyPair> {
        Ed25519KeyPair::from_pkcs8(&self.secret).map_err(|_| "invalid identity".into())
    }

    pub fn load() -> Result<(File, Self)> {
        let dir = directory()?;
        ensure_private_dir(&dir)?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("session.lock"))?;
        guard.try_lock().map_err(|_| "Orvyn is already running")?;
        let vault = load_from_path(&dir.join(DB_NAME))?;
        Ok((guard, vault))
    }

    pub fn save(&self) -> Result<()> {
        let dir = directory()?;
        ensure_private_dir(&dir)?;
        save_to_path(&dir.join(DB_NAME), self)
    }
}

fn directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or("no application data directory")?
        .join("dev.orvyn.desktop"))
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
        return Err("unsupported Orvyn database version".into());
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
    let mut keyboard = false;
    let mut mac_shortcuts = false;
    let mut share_enabled = true;
    let mut default_edge = Edge::default_for_host();
    let mut default_hz = ShareConfig::default().hz;
    let mut hide_offline = false;
    let mut relay = None;
    let mut relay_outputs = BTreeSet::new();
    let mut presets = BTreeMap::new();
    let mut panels: BTreeMap<Id, super::PanelPlan> = BTreeMap::new();
    let mut local_hidden_displays = BTreeSet::new();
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
    options.block_receive.retain(|id| trusted.contains_key(id));
    options.block_send.retain(|id| trusted.contains_key(id));
    options.game.retain(|id| trusted.contains_key(id));
    options
        .drop_destinations
        .retain(|id, _| trusted.contains_key(id));
    options.direct_files = options.direct_files.filter(|id| trusted.contains_key(id));
    options.clipboard.retain(|id| trusted.contains_key(id));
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

#[cfg(windows)]
fn dpapi(bytes: &[u8], encrypt: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::{Foundation::LocalFree, Security::Cryptography::*};
    let input = CRYPT_INTEGER_BLOB {
        cbData: bytes.len().try_into()?,
        pbData: bytes.as_ptr().cast_mut(),
    };
    let mut out = CRYPT_INTEGER_BLOB::default();
    // SAFETY: input lives through the call. DPAPI allocates the result with LocalAlloc.
    unsafe {
        let ok = if encrypt {
            CryptProtectData(
                &input,
                null(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        } else {
            CryptUnprotectData(
                &input,
                null_mut(),
                null(),
                null(),
                null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut out,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let data = std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec();
        LocalFree(out.pbData.cast());
        Ok(data)
    }
}

#[cfg(windows)]
fn protect_secret(_: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, true)
}

#[cfg(windows)]
fn unprotect_secret(_: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, false)
}

#[cfg(not(windows))]
const ENVELOPE: &[u8] = b"Orvyn-identity-v1";

#[cfg(not(windows))]
fn local_key(path: &Path, create: bool) -> Result<ring::aead::LessSafeKey> {
    use ring::{aead, rand::SecureRandom};
    use std::{
        io::{Read, Write},
        os::unix::fs::{OpenOptionsExt, PermissionsExt},
    };
    let file = path.with_extension("identity-key");
    let mut key = [0; 32];
    if create && !file.try_exists()? {
        SystemRandom::new()
            .fill(&mut key)
            .map_err(|_| "random key unavailable")?;
        let mut f = File::options()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&file)?;
        f.write_all(&key)?;
        f.sync_all()?;
        File::open(file.parent().ok_or("invalid key path")?)?.sync_all()?;
    }
    let meta = file.symlink_metadata()?;
    if !meta.is_file() || meta.len() != 32 || meta.permissions().mode() & 0o077 != 0 {
        return Err("invalid identity key or permissions".into());
    }
    File::open(file)?.read_exact(&mut key)?;
    Ok(aead::LessSafeKey::new(
        aead::UnboundKey::new(&aead::AES_256_GCM, &key).map_err(|_| "invalid wrapping key")?,
    ))
}

#[cfg(not(windows))]
fn protect_secret(path: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    use ring::{aead, rand::SecureRandom};
    let mut nonce = [0; 12];
    SystemRandom::new()
        .fill(&mut nonce)
        .map_err(|_| "random nonce unavailable")?;
    let mut data = bytes.to_vec();
    local_key(path, true)?
        .seal_in_place_append_tag(
            aead::Nonce::assume_unique_for_key(nonce),
            aead::Aad::from(ENVELOPE),
            &mut data,
        )
        .map_err(|_| "cannot seal identity")?;
    Ok([ENVELOPE, &nonce, &data].concat())
}

#[cfg(not(windows))]
fn unprotect_secret(path: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    use ring::aead;
    let Some(body) = bytes.strip_prefix(ENVELOPE) else {
        // Legacy PKCS#8 must validate before the migration writes anything.
        return Ok(bytes.to_vec());
    };
    let (nonce, ciphertext) = body.split_at_checked(12).ok_or("truncated identity")?;
    let mut data = ciphertext.to_vec();
    Ok(local_key(path, false)?
        .open_in_place(
            aead::Nonce::try_assume_unique_for_key(nonce).map_err(|_| "invalid nonce")?,
            aead::Aad::from(ENVELOPE),
            &mut data,
        )
        .map_err(|_| "cannot authenticate identity")?
        .to_vec())
}

#[cfg(all(test, unix))]
#[test]
fn migrate_identity_and_reject_damage() -> Result<()> {
    use ring::signature::KeyPair;
    let dir = tempfile::tempdir()?;
    let db = dir.path().join(DB_NAME);
    let v = Vault::new()?;
    open_db(&db)?.execute("INSERT INTO meta VALUES('identity_secret',?1)", [&v.secret])?;
    assert_eq!(
        load_from_path(&db)?.key()?.public_key().as_ref(),
        v.key()?.public_key().as_ref()
    );
    let mut blob: Vec<u8> = open_db(&db)?.query_row(
        "SELECT value FROM meta WHERE key='identity_secret'",
        [],
        |r| r.get(0),
    )?;
    assert!(blob.starts_with(ENVELOPE));
    assert!(
        !std::fs::read(&db)?
            .windows(v.secret.len())
            .any(|w| w == v.secret)
    );
    *blob.last_mut().unwrap() ^= 1;
    assert!(unprotect_secret(&db, &blob).is_err());
    std::fs::remove_file(db.with_extension("identity-key"))?;
    assert!(load_from_path(&db).is_err());
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    #[test]
    fn sqlite_persists_identity_devices_2d_positions_displays_and_settings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join(DB_NAME);

        let mut vault = load_from_path(&db)?;
        let pubkey = vault.key()?.public_key().as_ref().to_vec();
        assert!(vault.trusted.is_empty());
        assert!(vault.share_enabled);
        assert!(!vault.hide_offline);

        assert!(!vault.keyboard);
        vault.keyboard = true;
        assert!(!vault.mac_shortcuts);
        vault.mac_shortcuts = true;
        vault.options.block_send.insert("peer-1".into());
        vault.options.block_receive.insert("peer-1".into());
        vault.options.game.insert("peer-1".into());
        vault.options.direct_files = Some("peer-1".into());
        vault
            .options
            .drop_destinations
            .insert("peer-1".into(), crate::DropDestination::Desktop);
        vault.options.clipboard.insert("peer-1".into());
        vault.options.speed.insert("peer-1".into(), 125);
        vault.options.fullscreen = true;
        vault.options.corners = true;
        vault.share_enabled = false;
        vault.hide_offline = true;
        vault.theme_mode = ThemeMode::Dark;
        vault.language = LanguagePref::Ja;
        vault.local_hidden_displays.insert("disp-2".into());
        vault.share_config = ShareConfig::new(Edge::Top, 1000)?;
        vault.trusted.insert(
            "peer-1".into(),
            TrustedDevice {
                name: "StudioMac".into(),
                os: "macos".into(),
                edge: Edge::Left,
                pos: Some((-1440, 240)),
                hidden: false,
                displays: vec![DisplayInfo {
                    probe: Default::default(),
                    id: "d1".into(),
                    name: "Built-in Retina".into(),
                    x: 0,
                    y: 0,
                    width: 1440,
                    height: 900,
                    scale: 2.0,
                    primary: true,
                    hidden: false,
                }],
            },
        );
        vault.trusted.insert(
            "peer-2".into(),
            TrustedDevice {
                name: "GamingPC".into(),
                os: "windows".into(),
                edge: Edge::Bottom,
                pos: Some((0, 1440)),
                hidden: true,
                displays: vec![],
            },
        );
        save_to_path(&db, &vault)?;

        let reloaded = load_from_path(&db)?;
        assert_eq!(reloaded.key()?.public_key().as_ref(), pubkey.as_slice());
        assert!(!reloaded.share_enabled);
        assert!(reloaded.keyboard);
        assert_eq!(vault.options, reloaded.options);
        assert!(reloaded.mac_shortcuts);
        assert!(reloaded.hide_offline);
        assert_eq!(reloaded.theme_mode, ThemeMode::Dark);
        assert_eq!(reloaded.language, LanguagePref::Ja);
        assert!(reloaded.local_hidden_displays.contains("disp-2"));
        assert_eq!(reloaded.share_config, ShareConfig::new(Edge::Top, 1000)?);
        assert_eq!(reloaded.trusted["peer-1"].pos, Some((-1440, 240)));
        assert_eq!(reloaded.trusted["peer-1"].displays.len(), 1);
        assert!(reloaded.trusted["peer-2"].hidden);

        let mut next = reloaded;
        next.trusted.remove("peer-1");
        save_to_path(&db, &next)?;
        let after_revoke = load_from_path(&db)?;
        assert!(after_revoke.options.direct_files.is_none());
        assert!(after_revoke.options.drop_destinations.is_empty());
        assert!(after_revoke.options.game.is_empty());
        assert!(
            after_revoke.options.block_send.is_empty()
                && after_revoke.options.block_receive.is_empty()
        );
        assert!(after_revoke.options.clipboard.is_empty() && after_revoke.options.speed.is_empty());
        assert_eq!(after_revoke.trusted.len(), 1);
        assert!(!after_revoke.trusted.contains_key("peer-1"));
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn damaged_settings_or_missing_identity_cannot_reset_grants() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join(DB_NAME);
    let vault = load_from_path(&path)?;
    for key in ["options", "share_enabled"] {
        open_db(&path)?.execute("UPDATE settings SET value='broken' WHERE key=?1", [key])?;
        assert!(load_from_path(&path).is_err());
        save_to_path(&path, &vault)?;
    }
    open_db(&path)?.execute("DELETE FROM meta WHERE key='identity_secret'", [])?;
    assert!(load_from_path(&path).is_err());
    assert!(load_from_path(&path).is_err());
    Ok(())
}

#[cfg(test)]
#[test]
fn migrations_roll_back_and_reject_newer_versions() -> Result<()> {
    let mut conn = Connection::open_in_memory()?;
    conn.execute_batch("CREATE TABLE devices(id TEXT, pos_y INTEGER); PRAGMA user_version=1;")?;
    assert!(migrate(&mut conn).is_err());
    assert!(conn.prepare("SELECT pos_x FROM devices").is_err());
    conn.pragma_update(None, "user_version", SCHEMA_VERSION + 1)?;
    assert!(migrate(&mut conn).is_err());
    Ok(())
}
