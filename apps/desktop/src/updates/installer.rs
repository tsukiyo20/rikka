//! Shared by the running app and the out-of-process Windows Installer worker.
use nsh_updater::{Available, Config, Download};
use std::io::{Read, Write};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const PLATFORM: &str = "windows-x86_64-msi";
const MAX_SIZE: u64 = 512 * 1024 * 1024;

pub fn check(
    config: &Config,
    manifest: &[u8],
    signature: &[u8],
    beta: bool,
) -> Result<Option<Available>> {
    let Some(update) = config.check(manifest, Some(signature), PLATFORM)? else {
        return Ok(None);
    };
    if !beta
        && update
            .version
            .split('+')
            .next()
            .unwrap_or_default()
            .contains('-')
    {
        return Err("Beta release in the stable feed".into());
    }
    if !update.url.ends_with(".msi")
        || !update.size.is_some_and(|n| (1..=MAX_SIZE).contains(&n))
        || !update
            .sha256
            .as_ref()
            .is_some_and(|v| v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Invalid installer metadata".into());
    }
    Ok(Some(update))
}

pub fn copy_verified(
    update: &Available,
    mut source: impl Read,
    mut dest: impl Write,
    mut progress: impl FnMut(u64),
) -> Result<()> {
    let mut hash = Download::new(
        update.sha256.as_deref().ok_or("Missing SHA-256")?,
        update.size,
    );
    let mut chunk = [0; 64 * 1024];
    loop {
        let n = source.read(&mut chunk)?;
        if n == 0 {
            break;
        }
        let total = hash.update(&chunk[..n])?;
        dest.write_all(&chunk[..n])?;
        progress(total);
    }
    hash.finish()?;
    dest.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installer_has_an_independent_signed_asset_and_exact_length() {
        use serde_json::json;
        let data = b"fixture";
        let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        let config = Config::parse(json!({"id":"dev.rikka.desktop","name":"Rikka","version":"0.1.6-beta.2",
            "url":"https://example.org/latest.json","publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="}).to_string().as_bytes()).unwrap();
        let mut manifest = json!({"id":"dev.rikka.desktop","version":"0.1.6-beta.3","platforms":{
            "windows-x86_64":{"url":"https://example.org/app.zip"},
            (PLATFORM):{"url":"https://example.org/app.msi","size":data.len(),"sha256":nsh_updater::sha256(data)}}});
        let body = manifest.to_string();
        let sig = nsh_updater::sign(key, body.as_bytes()).unwrap();
        let get = |beta| check(&config, body.as_bytes(), sig.as_bytes(), beta);
        assert!(get(false).is_err());
        let update = get(true).unwrap().unwrap();
        assert!(update.url.ends_with(".msi"));
        for bad in [&b"fixtur"[..], b"fixture!", b"changed"] {
            assert!(copy_verified(&update, bad, std::io::sink(), |_| {}).is_err());
        }
        copy_verified(&update, &data[..], std::io::sink(), |_| {}).unwrap();
        manifest["platforms"]
            .as_object_mut()
            .unwrap()
            .remove(PLATFORM);
        let newer = manifest.to_string();
        assert!(check(&config, newer.as_bytes(), sig.as_bytes(), true).is_err());
        let sig = nsh_updater::sign(key, newer.as_bytes()).unwrap();
        assert!(
            check(&config, newer.as_bytes(), sig.as_bytes(), true)
                .unwrap()
                .is_none()
        );
    }
}
