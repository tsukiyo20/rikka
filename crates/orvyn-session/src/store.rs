//! Keep both the identity and the trust database under the OS account.
use super::{Id, Result};
use ring::{rand::SystemRandom, signature::Ed25519KeyPair};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, fs::File, path::PathBuf};

#[derive(Clone, Serialize, Deserialize)]
pub struct Vault {
    secret: Vec<u8>,
    pub trusted: BTreeMap<Id, String>,
}
impl Vault {
    pub fn new() -> Result<Self> {
        let secret = Ed25519KeyPair::generate_pkcs8(&SystemRandom::new())
            .map_err(|_| "key generation failed")?;
        Ok(Self {
            secret: secret.as_ref().to_vec(),
            trusted: BTreeMap::new(),
        })
    }
    pub fn key(&self) -> Result<Ed25519KeyPair> {
        Ed25519KeyPair::from_pkcs8(&self.secret).map_err(|_| "invalid identity".into())
    }
    pub fn load() -> Result<(File, Self)> {
        let dir = directory()?;
        std::fs::create_dir_all(&dir)?;
        let guard = File::options()
            .create(true)
            .truncate(false)
            .write(true)
            .open(dir.join("session.lock"))?;
        guard.try_lock().map_err(|_| "Orvyn is already running")?;
        let vault = match read()? {
            Some(bytes) => serde_json::from_slice(&bytes)?,
            None => {
                let v = Self::new()?;
                v.save()?;
                v
            }
        };
        Ok((guard, vault))
    }
    pub fn save(&self) -> Result<()> {
        write(&serde_json::to_vec(self)?)
    }
}
fn directory() -> Result<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or("no application data directory")?
        .join("dev.orvyn.desktop"))
}

#[cfg(target_os = "macos")]
fn read() -> Result<Option<Vec<u8>>> {
    match security_framework::passwords::get_generic_password("dev.orvyn.desktop", "trust-v1") {
        Ok(data) => Ok(Some(data)),
        Err(e) if e.code() == -25300 => Ok(None),
        Err(e) => Err(e.into()),
    }
}
#[cfg(target_os = "macos")]
fn write(data: &[u8]) -> Result<()> {
    Ok(security_framework::passwords::set_generic_password(
        "dev.orvyn.desktop",
        "trust-v1",
        data,
    )?)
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
fn read() -> Result<Option<Vec<u8>>> {
    match std::fs::read(directory()?.join("trust-v1.bin")) {
        Ok(data) => Ok(Some(dpapi(&data, false)?)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
#[cfg(windows)]
fn write(bytes: &[u8]) -> Result<()> {
    use std::io::Write;
    let dir = directory()?;
    let mut file = tempfile::NamedTempFile::new_in(&dir)?;
    file.write_all(&dpapi(bytes, true)?)?;
    file.as_file().sync_all()?;
    file.persist(dir.join("trust-v1.bin"))?;
    Ok(())
}
#[cfg(not(any(windows, target_os = "macos")))]
fn read() -> Result<Option<Vec<u8>>> {
    Err("secure storage requires Mac or Windows".into())
}
#[cfg(not(any(windows, target_os = "macos")))]
fn write(_: &[u8]) -> Result<()> {
    Err("secure storage unavailable".into())
}
