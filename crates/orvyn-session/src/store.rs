//! Persistent SQLite store for local identity, trusted devices, topology, and settings.
use super::{Edge, Id, Result, ShareConfig};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

const DB_NAME: &str = "orvyn.db";
const SCHEMA_VERSION: i32 = 1;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct TrustedDevice {
    pub name: String,
    #[serde(default)]
    pub os: String,
    #[serde(default = "Edge::default_for_host")]
    pub edge: Edge,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Vault {
    secret: Vec<u8>,
    pub trusted: BTreeMap<Id, TrustedDevice>,
    pub share_enabled: bool,
    pub share_config: ShareConfig,
}

impl Vault {
    pub fn new() -> Result<Self> {
        let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "key generation failed")?;
        Ok(Self {
            secret: secret.as_ref().to_vec(),
            trusted: BTreeMap::new(),
            share_enabled: true,
            share_config: ShareConfig::default(),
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
    let conn = Connection::open(path)?;
    conn.pragma_update(None, "journal_mode", "WAL")?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    migrate(&conn)?;
    tighten_file_permissions(path);
    Ok(conn)
}

fn migrate(conn: &Connection) -> Result<()> {
    let version: i32 = conn.pragma_query_value(None, "user_version", |row| row.get(0))?;
    if version < 1 {
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (
                key   TEXT PRIMARY KEY,
                value BLOB NOT NULL
            );
            CREATE TABLE IF NOT EXISTS settings (
                key   TEXT PRIMARY KEY,
                value TEXT NOT NULL
            );
            CREATE TABLE IF NOT EXISTS devices (
                id           TEXT PRIMARY KEY,
                name         TEXT NOT NULL,
                os           TEXT NOT NULL DEFAULT '',
                edge         TEXT NOT NULL DEFAULT 'right',
                paired_at    INTEGER NOT NULL DEFAULT 0,
                last_seen_at INTEGER NOT NULL DEFAULT 0
            );",
        )?;
        conn.pragma_update(None, "user_version", SCHEMA_VERSION)?;
    }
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
        let vault = Vault::new()?;
        drop(conn);
        save_to_path(path, &vault)?;
        return Ok(vault);
    };

    let secret = unprotect_secret(&raw_secret)?;

    let mut share_enabled = true;
    let mut default_edge = Edge::default_for_host();
    let mut default_hz = ShareConfig::default().hz;

    let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
    let rows = stmt.query_map([], |row| {
        Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
    })?;
    for row in rows {
        let (k, v) = row?;
        match k.as_str() {
            "share_enabled" => share_enabled = v != "false",
            "default_edge" => default_edge = edge_from_str(&v),
            "default_hz" => {
                if let Ok(hz) = v.parse::<u32>()
                    && ShareConfig::new(default_edge, hz).is_ok()
                {
                    default_hz = hz;
                }
            }
            _ => {}
        }
    }
    let share_config = ShareConfig::new(default_edge, default_hz).unwrap_or_default();

    let mut trusted = BTreeMap::new();
    let mut stmt = conn.prepare("SELECT id, name, os, edge FROM devices")?;
    let rows = stmt.query_map([], |row| {
        Ok((
            row.get::<_, String>(0)?,
            row.get::<_, String>(1)?,
            row.get::<_, String>(2)?,
            row.get::<_, String>(3)?,
        ))
    })?;
    for row in rows {
        let (id, name, os, edge) = row?;
        trusted.insert(
            id,
            TrustedDevice {
                name,
                os,
                edge: edge_from_str(&edge),
            },
        );
    }

    Ok(Vault {
        secret,
        trusted,
        share_enabled,
        share_config,
    })
}

pub(crate) fn save_to_path(path: &Path, vault: &Vault) -> Result<()> {
    let mut conn = open_db(path)?;
    let protected = protect_secret(&vault.secret)?;
    let now = now_unix();

    let tx = conn.transaction()?;
    tx.execute(
        "INSERT INTO meta (key, value) VALUES ('identity_secret', ?1)
         ON CONFLICT(key) DO UPDATE SET value = excluded.value",
        params![protected],
    )?;

    for (k, v) in [
        (
            "share_enabled",
            if vault.share_enabled { "true" } else { "false" }.to_owned(),
        ),
        (
            "default_edge",
            edge_to_str(vault.share_config.edge).to_owned(),
        ),
        ("default_hz", vault.share_config.hz.to_string()),
    ] {
        tx.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![k, v],
        )?;
    }

    // Remove revoked devices first, then upsert all currently trusted devices.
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
        tx.execute(
            "INSERT INTO devices (id, name, os, edge, paired_at, last_seen_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?5)
             ON CONFLICT(id) DO UPDATE SET
                name = excluded.name,
                os = CASE WHEN excluded.os != '' THEN excluded.os ELSE devices.os END,
                edge = excluded.edge,
                last_seen_at = excluded.last_seen_at",
            params![id, device.name, device.os, edge_to_str(device.edge), now],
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
fn protect_secret(bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, true)
}

#[cfg(windows)]
fn unprotect_secret(bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, false)
}

#[cfg(not(windows))]
fn protect_secret(bytes: &[u8]) -> Result<Vec<u8>> {
    Ok(bytes.to_vec())
}

#[cfg(not(windows))]
fn unprotect_secret(bytes: &[u8]) -> Result<Vec<u8>> {
    Ok(bytes.to_vec())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ring::signature::KeyPair;

    #[test]
    fn sqlite_persists_identity_devices_edges_and_settings() -> Result<()> {
        let dir = tempfile::tempdir()?;
        let db = dir.path().join(DB_NAME);

        let mut vault = load_from_path(&db)?;
        let pubkey = vault.key()?.public_key().as_ref().to_vec();
        assert!(vault.trusted.is_empty());
        assert!(vault.share_enabled);

        vault.share_enabled = false;
        vault.share_config = ShareConfig::new(Edge::Top, 1000)?;
        vault.trusted.insert(
            "peer-1".into(),
            TrustedDevice {
                name: "StudioMac".into(),
                os: "macos".into(),
                edge: Edge::Left,
            },
        );
        vault.trusted.insert(
            "peer-2".into(),
            TrustedDevice {
                name: "GamingPC".into(),
                os: "windows".into(),
                edge: Edge::Bottom,
            },
        );
        save_to_path(&db, &vault)?;

        let reloaded = load_from_path(&db)?;
        assert_eq!(reloaded.key()?.public_key().as_ref(), pubkey.as_slice());
        assert!(!reloaded.share_enabled);
        assert_eq!(reloaded.share_config, ShareConfig::new(Edge::Top, 1000)?);
        assert_eq!(reloaded.trusted.len(), 2);
        assert_eq!(reloaded.trusted["peer-1"].name, "StudioMac");
        assert_eq!(reloaded.trusted["peer-1"].os, "macos");
        assert_eq!(reloaded.trusted["peer-1"].edge, Edge::Left);
        assert_eq!(reloaded.trusted["peer-2"].edge, Edge::Bottom);

        // Revoking a device deletes it from SQLite.
        let mut next = reloaded;
        next.trusted.remove("peer-1");
        save_to_path(&db, &next)?;
        let after_revoke = load_from_path(&db)?;
        assert_eq!(after_revoke.trusted.len(), 1);
        assert!(!after_revoke.trusted.contains_key("peer-1"));
        assert!(after_revoke.trusted.contains_key("peer-2"));
        Ok(())
    }
}
