//! Wrap the identity using the platform's local protection mechanism.
#[cfg(not(windows))]
use super::{File, SystemRandom};
use super::{Path, Result};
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
        let data = if out.pbData.is_null() {
            Vec::new()
        } else {
            let bytes = if out.cbData == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(out.pbData, out.cbData as usize).to_vec()
            };
            LocalFree(out.pbData.cast());
            bytes
        };
        Ok(data)
    }
}

#[cfg(windows)]
pub(super) fn protect_secret(_: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, true)
}

#[cfg(windows)]
pub(super) fn unprotect_secret(_: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
    dpapi(bytes, false)
}

#[cfg(not(windows))]
pub(super) const ENVELOPE: &[u8] = b"Rikka-identity-v1";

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
pub(super) fn protect_secret(path: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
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
pub(super) fn unprotect_secret(path: &Path, bytes: &[u8]) -> Result<Vec<u8>> {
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
