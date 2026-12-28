//! Shared by the running app and the out-of-process Windows Installer worker.
use nsh_updater::{Available, Config, Download};
use std::io::{Read, Write};

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;
pub const PLATFORM: &str = "windows-x86_64-msi";
const MAX_SIZE: u64 = 512 * 1024 * 1024;

#[cfg(any(windows, test))]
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

pub const MIN_STABLE: semver::Version = semver::Version::new(1, 2, 10);

/// Separate from check(): neither an automatic check nor an ordinary update
/// may opt in. The MSI helper repeats this policy with its own embedded key.
pub fn stable_target(
    config: &Config,
    manifest: &[u8],
    signature: &[u8],
    platform: &str,
) -> Result<Option<Available>> {
    let current = semver::Version::parse(&config.version)?;
    if !current
        .pre
        .as_str()
        .strip_prefix("beta.")
        .is_some_and(|n| n.parse::<u64>().is_ok())
    {
        return Err("Only Beta builds may return to Stable".into());
    }
    nsh_updater::verify(
        config.public_key.as_deref().ok_or("No signing key")?,
        manifest,
        signature,
    )?;
    let data: serde_json::Value = serde_json::from_slice(manifest)?;
    let target = semver::Version::parse(data["version"].as_str().ok_or("Missing version")?)?;
    if data["id"] != "com.rikka.app" || !target.pre.is_empty() || !target.build.is_empty() {
        return Err("Not a Rikka stable release".into());
    }
    if target >= current
        || target < MIN_STABLE
        || data["returnToStable"]["protocol"] != 1
        || data["returnToStable"]["schema"] != 2
    {
        return Ok(None);
    }
    // NSH filters by precedence before resolving the platform. Only after
    // verifying the signed target and floor, resolve this exact stable version
    // relative to its own prerelease. Never mutate the normal updater config.
    let mut resolver = config.clone();
    resolver.version = format!("{target}-0");
    let asset = resolver
        .check(manifest, Some(signature), platform)?
        .ok_or("No compatible release")?;
    let suffix = match platform {
        PLATFORM => ".msi",
        "windows-x86_64" => ".zip",
        "macos-aarch64" | "macos-x86_64" => ".tar.gz",
        _ => return Err("Unsupported platform".into()),
    };
    if asset.version != target.to_string()
        || !asset.url.starts_with("https://")
        || !asset
            .url
            .ends_with(&format!("/Rikka-{target}-{platform}{suffix}"))
        || !asset.size.is_some_and(|n| (1..=MAX_SIZE).contains(&n))
        || !asset
            .sha256
            .as_ref()
            .is_some_and(|v| v.len() == 64 && v.bytes().all(|c| c.is_ascii_hexdigit()))
    {
        return Err("Invalid stable artifact".into());
    }
    Ok(Some(asset))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn installer_has_an_independent_signed_asset_and_exact_length() {
        use serde_json::json;
        let data = b"fixture";
        let key = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";
        let config = Config::parse(json!({"id":"com.rikka.app","name":"Rikka","version":"0.1.6-beta.2",
            "url":"https://example.org/latest.json","publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="}).to_string().as_bytes()).unwrap();
        let mut manifest = json!({"id":"com.rikka.app","version":"0.1.6-beta.3","platforms":{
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
    fn fixture(version: &str, platform: &str, suffix: &str) -> serde_json::Value {
        serde_json::json!({
            "id":"com.rikka.app", "version":version,
            "returnToStable":{"protocol":1, "schema":2},
            "platforms":{(platform):{
                "url":format!("https://example.org/v{version}/Rikka-{version}-{platform}{suffix}"),
                "size":7, "sha256":nsh_updater::sha256(b"fixture")
            }}
        })
    }

    fn config(version: &str) -> Config {
        Config::parse(serde_json::json!({"id":"com.rikka.app","name":"Rikka","version":version,
            "url":"https://example.org/stable/latest.json","publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="}).to_string().as_bytes()).unwrap()
    }
    fn signed(data: &serde_json::Value) -> (Vec<u8>, String) {
        let body = serde_json::to_vec(data).unwrap();
        let sig = nsh_updater::sign("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", &body).unwrap();
        (body, sig)
    }

    #[test]
    fn signed_returns_are_explicit_and_platform_specific() {
        for (platform, suffix) in [
            (PLATFORM, ".msi"),
            ("windows-x86_64", ".zip"),
            ("macos-aarch64", ".tar.gz"),
            ("macos-x86_64", ".tar.gz"),
        ] {
            let c = config("1.2.11-beta.2");
            let (body, sig) = signed(&fixture("1.2.10", platform, suffix));
            assert!(
                c.check(&body, Some(sig.as_bytes()), platform)
                    .unwrap()
                    .is_none()
            );
            let asset = stable_target(&c, &body, sig.as_bytes(), platform)
                .unwrap()
                .unwrap();
            assert_eq!(asset.version, "1.2.10");
            assert_eq!(c.version, "1.2.11-beta.2");
            copy_verified(&asset, &b"fixture"[..], std::io::sink(), |_| {}).unwrap();
            assert!(copy_verified(&asset, &b"altered"[..], std::io::sink(), |_| {}).is_err());
            assert!(stable_target(&c, &body, sig.as_bytes(), "wrong").is_err());
            assert!(stable_target(&c, &body, b"invalid", platform).is_err());
            assert!(stable_target(&config("1.2.11"), &body, sig.as_bytes(), platform).is_err());
        }
    }

    #[test]
    fn only_compatible_stable_targets_may_move_backwards() {
        let c = config("1.2.11-beta.1");
        let resolve = |data: &serde_json::Value| {
            let (body, sig) = signed(data);
            stable_target(&c, &body, sig.as_bytes(), PLATFORM)
        };
        for version in ["1.2.9", "1.2.11", "1.3.0"] {
            assert!(
                resolve(&fixture(version, PLATFORM, ".msi"))
                    .unwrap()
                    .is_none()
            );
        }
        for version in ["1.2.10-beta.1", "1.2.10+metadata", "broken"] {
            assert!(resolve(&fixture(version, PLATFORM, ".msi")).is_err());
        }
        let mut data = fixture("1.2.10", PLATFORM, ".msi");
        data["returnToStable"]["schema"] = 3.into();
        assert!(resolve(&data).unwrap().is_none());
        data.as_object_mut().unwrap().remove("returnToStable");
        assert!(resolve(&data).unwrap().is_none());
        let mut data = fixture("1.2.10", PLATFORM, ".zip");
        assert!(resolve(&data).is_err());
        data["id"] = "com.other".into();
        assert!(resolve(&data).is_err());
    }

    #[test]
    fn regular_msi_upgrades_still_include_final_and_beta_opt_in() {
        for (from, to, beta) in [
            ("1.2.10", "1.2.11-beta.1", true),
            ("1.2.11-beta.1", "1.2.11-beta.2", true),
            ("1.2.11-beta.2", "1.2.11", false),
        ] {
            let (body, sig) = signed(&fixture(to, PLATFORM, ".msi"));
            assert_eq!(
                check(&config(from), &body, sig.as_bytes(), beta)
                    .unwrap()
                    .unwrap()
                    .version,
                to
            );
        }
    }
}
