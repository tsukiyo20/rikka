//! Only manual checks resolve rollback candidates and fetch localized notes.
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

pub(super) const DOWNLOAD_TIMEOUT: Timeouts = Timeouts {
    connect: 15,
    read: 30,
    global: 1800,
};

pub(super) fn agent(timeouts: Timeouts) -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(timeouts.connect)))
        .timeout_recv_response(Some(Duration::from_secs(timeouts.read)))
        .timeout_per_read(Some(Duration::from_secs(timeouts.read)))
        .timeout_global(Some(Duration::from_secs(timeouts.global)))
        .build()
        .new_agent()
}

pub(super) fn get(url: &str, timeouts: Timeouts) -> Result<impl Read> {
    Ok(agent(timeouts).get(url).call()?.into_body().into_reader())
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
    Ok(portable(&config, &manifest, &signature, beta)?.map(|a| a.version))
}

fn portable(
    config: &nsh_updater::Config,
    manifest: &[u8],
    signature: &[u8],
    beta: bool,
) -> Result<Option<nsh_updater::Available>> {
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
    Ok(offer)
}

pub(super) struct Offer {
    pub asset: nsh_updater::Available,
    #[cfg(windows)]
    pub manifest: Vec<u8>,
    #[cfg(windows)]
    pub signature: Vec<u8>,
    #[cfg(windows)]
    pub msi: bool,
}

pub(super) enum Check {
    Current,
    Upgrade(Offer),
    Return(Offer),
}

pub(super) fn manual(beta: bool, locale: &str) -> Result<Check> {
    let (config, manifest, signature) = signed(beta)?;
    resolve(
        config,
        manifest,
        signature,
        beta,
        locale,
        super::channels(),
        #[cfg(windows)]
        super::msi::installed(),
    )
}

fn resolve(
    config: nsh_updater::Config,
    manifest: Vec<u8>,
    signature: Vec<u8>,
    beta: bool,
    locale: &str,
    channels: bool,
    #[cfg(windows)] msi: bool,
) -> Result<Check> {
    let platform = nsh_updater::platform();
    #[cfg(windows)]
    let platform = if msi {
        super::installer::PLATFORM.into()
    } else {
        platform
    };
    let wrap = |asset| Offer {
        asset,
        #[cfg(windows)]
        manifest: manifest.clone(),
        #[cfg(windows)]
        signature: signature.clone(),
        #[cfg(windows)]
        msi,
    };
    if channels
        && super::rollback::eligible(false, beta, &config.version)
        && let Some(asset) =
            super::installer::stable_target(&config, &manifest, &signature, &platform)?
    {
        return Ok(Check::Return(wrap(asset)));
    }
    let resolve = || portable(&config, &manifest, &signature, beta);
    #[cfg(windows)]
    let resolve = || {
        if msi {
            super::installer::check(&config, &manifest, &signature, beta)
        } else {
            resolve()
        }
    };
    let Some(mut asset) = resolve()? else {
        // NSH also returns None for a newer release without a matching asset.
        // Never claim success for an incomplete or misrouted signed feed.
        let data: serde_json::Value = serde_json::from_slice(&manifest)?;
        let target = semver::Version::parse(data["version"].as_str().ok_or("Missing version")?)?;
        if (!beta && !target.pre.is_empty())
            || target
                .cmp_precedence(&semver::Version::parse(&config.version)?)
                .is_gt()
        {
            return Err("No compatible update for this platform".into());
        }
        return Ok(Check::Current);
    };
    if !asset.size.is_some_and(|n| n > 0)
        || !asset
            .sha256
            .as_ref()
            .is_some_and(|h| h.len() == 64 && h.bytes().all(|b| b.is_ascii_hexdigit()))
    {
        return Err("Missing update integrity metadata".into());
    }
    super::notes::localize(&mut asset, locale, |url| metadata(url, 64 * 1024).ok());
    Ok(Check::Upgrade(wrap(asset)))
}

pub(super) fn transient(error: &(dyn std::error::Error + Send + Sync + 'static)) -> bool {
    use std::io::ErrorKind::*;
    let network_io = |e: &std::io::Error| {
        matches!(
            e.kind(),
            TimedOut
                | ConnectionReset
                | ConnectionAborted
                | ConnectionRefused
                | BrokenPipe
                | UnexpectedEof
        )
    };
    if let Some(e) = error.downcast_ref::<ureq::Error>() {
        return match e {
            ureq::Error::Io(io) => network_io(io),
            ureq::Error::Timeout(_)
            | ureq::Error::ConnectionFailed
            | ureq::Error::StatusCode(408 | 429 | 500..=599) => true,
            _ => false,
        };
    }
    error
        .downcast_ref::<std::io::Error>()
        .is_some_and(network_io)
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
        portable(&config, &bytes, sig.as_bytes(), beta).map(|a| a.map(|a| a.version))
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
#[test]
fn only_transient_transfer_errors_are_retried() {
    assert!(transient(&ureq::Error::StatusCode(503)));
    assert!(transient(&std::io::Error::from(
        std::io::ErrorKind::ConnectionReset
    )));
    assert!(!transient(&ureq::Error::StatusCode(403)));
    assert!(!transient(&std::io::Error::from(
        std::io::ErrorKind::StorageFull
    )));
    assert!(!transient(&std::io::Error::from(
        std::io::ErrorKind::InvalidData
    )));
}

#[test]
fn manual_results_require_a_valid_signed_release_for_this_platform() {
    use serde_json::json;
    let config = nsh_updater::Config::parse(json!({
        "id":"com.rikka.app","name":"Rikka","version":"1.0.0",
        "url":"https://example.org/latest.json","publicKey":"O2onvM62pC1io6jQKm8Nc2UyFXcd4kOmOsBIoYtZ2ik="
    }).to_string().as_bytes()).unwrap();
    let check = |version: &str, platform: String, tamper: bool| {
        let mut bytes=json!({"id":"com.rikka.app","version":version,"platforms":{
            (platform):{"url":"https://example.org/app.zip","size":4,"sha256":nsh_updater::sha256(b"test")}
        }}).to_string().into_bytes();
        let sig =
            nsh_updater::sign("AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=", &bytes).unwrap();
        if tamper {
            bytes.push(b' ');
        }
        resolve(
            config.clone(),
            bytes,
            sig.into_bytes(),
            false,
            "zh-Hans",
            true,
            #[cfg(windows)]
            false,
        )
    };
    let here = nsh_updater::platform;
    assert!(matches!(check("1.0.0", here(), false), Ok(Check::Current)));
    assert!(matches!(
        check("1.1.0", here(), false),
        Ok(Check::Upgrade(_))
    ));
    assert!(check("1.0.0", here(), true).is_err());
    assert!(check("1.1.0", "other".into(), false).is_err());
    assert!(check("1.1.0-beta.1", here(), false).is_err());
}
