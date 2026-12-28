//! Silent checks only validate metadata. They cannot present UI or start installation.
use std::{io::Read, time::Duration};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error + Send + Sync>>;

pub(super) struct Timeouts {
    connect: u64,
    read: u64,
    global: u64,
}

const METADATA_TIMEOUT: Timeouts = Timeouts {
    connect: 10,
    read: 15,
    global: 20,
};

#[cfg(windows)]
pub(super) const DOWNLOAD_TIMEOUT: Timeouts = Timeouts {
    connect: 15,
    read: 30,
    global: 1800,
};

pub(super) fn get(url: &str, timeouts: Timeouts) -> Result<impl Read> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(timeouts.connect)))
        .timeout_recv_response(Some(Duration::from_secs(timeouts.read)))
        .timeout_per_read(Some(Duration::from_secs(timeouts.read)))
        .timeout_global(Some(Duration::from_secs(timeouts.global)))
        .build()
        .new_agent();
    Ok(agent.get(url).call()?.into_body().into_reader())
}

pub(super) fn metadata(url: &str, max: u64) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    get(url, METADATA_TIMEOUT)?
        .take(max + 1)
        .read_to_end(&mut data)?;
    if data.len() as u64 > max {
        return Err("Update metadata is too large".into());
    }
    Ok(data)
}

pub(super) fn signed(beta: bool) -> Result<(nsh_updater::Config, Vec<u8>, Vec<u8>)> {
    let value = super::expected().ok_or("Missing release settings")?;
    let mut config = nsh_updater::Config::parse(&serde_json::to_vec(&value)?)?;
    if beta {
        config = config.channel("beta")?;
    }
    let manifest = metadata(&config.manifest_url(), 1024 * 1024)?;
    let signature = metadata(&config.signature_url().ok_or("Missing key")?, 1024)?;
    Ok((config, manifest, signature))
}

pub(super) fn latest(beta: bool) -> Result<Option<String>> {
    let (config, manifest, signature) = signed(beta)?;
    #[cfg(windows)]
    if super::msi::installed() {
        return Ok(
            super::installer::check(&config, &manifest, &signature, beta)?.map(|a| a.version),
        );
    }
    portable(&config, &manifest, &signature, beta)
}

fn portable(
    config: &nsh_updater::Config,
    manifest: &[u8],
    signature: &[u8],
    beta: bool,
) -> Result<Option<String>> {
    let offer = config.check(manifest, Some(signature), &nsh_updater::platform())?;
    if !beta
        && offer.as_ref().is_some_and(|a| {
            a.version
                .split('+')
                .next()
                .unwrap_or_default()
                .contains('-')
        })
    {
        return Err("Pre-release in stable feed".into());
    }
    Ok(offer.map(|a| a.version))
}

#[test]
fn silent_checks_only_report_verified_newer_versions_for_this_platform() {
    use serde_json::json;
    let config = nsh_updater::Config::parse(json!({
        "id":"com.rikka.app","name":"Rikka","version":"1.0.0",
        "url":"https://example.org/latest.json","publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="
    }).to_string().as_bytes()).unwrap();
    let check = |version: &str, platform: String, beta: bool, tamper: bool| {
        let mut bytes=json!({"id":"com.rikka.app","version":version,"platforms":{
            (platform):{"url":"https://example.org/app.zip","size":4,"sha256":nsh_updater::sha256(b"test")}
        }}).to_string().into_bytes();
        let sig =
            nsh_updater::sign("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", &bytes).unwrap();
        if tamper {
            bytes.push(b' ');
        }
        portable(&config, &bytes, sig.as_bytes(), beta)
    };
    let here = nsh_updater::platform;
    assert!(check("1.1.0", here(), false, true).is_err());
    assert!(check("1.1.0-beta.1", here(), false, false).is_err());
    assert_eq!(
        check("1.1.0-beta.1", here(), true, false)
            .unwrap()
            .as_deref(),
        Some("1.1.0-beta.1")
    );
    assert_eq!(check("1.0.0", here(), false, false).unwrap(), None);
    assert_eq!(check("1.1.0", "other".into(), false, false).unwrap(), None);
}
