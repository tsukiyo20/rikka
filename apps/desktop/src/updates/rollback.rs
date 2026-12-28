//! An explicit, foreground-only return to Stable. Never called by discovery.
use super::{
    installer::{self, Result},
    progress, recovery,
};
use crate::{
    i18n::Strings,
    ui::{Kind, confirm_dialog},
};
use nsh_core::element::{blocking, desktop, timer};
use nsh_updater::{Available, Config, install::Installation};
use std::{
    fs,
    io::Read,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
    time::Duration,
};

pub(super) fn eligible(quiet: bool, beta_channel: bool, version: &str) -> bool {
    !quiet
        && !beta_channel
        && semver::Version::parse(version)
            .is_ok_and(|v| v > installer::MIN_STABLE && v.pre.as_str().starts_with("beta."))
}

fn download_url(url: &str, seconds: u64) -> Result<impl Read> {
    let agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(10)))
        .timeout_per_read(Some(Duration::from_secs(30)))
        .timeout_global(Some(Duration::from_secs(seconds)))
        .build()
        .new_agent();
    Ok(agent.get(url).call()?.into_body().into_reader())
}

fn metadata(url: &str, max: u64) -> Result<Vec<u8>> {
    let mut bytes = Vec::new();
    download_url(url, 20)?
        .take(max + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > max {
        return Err("Oversized stable manifest".into());
    }
    Ok(bytes)
}

struct Offer {
    asset: Available,
    #[cfg(windows)]
    manifest: Vec<u8>,
    #[cfg(windows)]
    signature: Vec<u8>,
}

fn find() -> Result<Option<Offer>> {
    let config = Config::parse(&serde_json::to_vec(
        &super::expected().ok_or("No release config")?,
    )?)?;
    let manifest = metadata(&config.manifest_url(), 1024 * 1024)?;
    let signature = metadata(&config.signature_url().ok_or("No signing key")?, 1024)?;
    let platform = nsh_updater::platform();
    #[cfg(windows)]
    let platform = if super::msi::installed() {
        installer::PLATFORM.into()
    } else {
        platform
    };
    Ok(
        installer::stable_target(&config, &manifest, &signature, &platform)?.map(|asset| Offer {
            asset,
            #[cfg(windows)]
            manifest,
            #[cfg(windows)]
            signature,
        }),
    )
}

enum Ready {
    Package(nsh_updater::install::Staged),
    #[cfg(windows)]
    Msi(tempfile::TempDir),
}

fn prepare(offer: Offer, counter: Arc<AtomicU64>) -> Result<Ready> {
    #[cfg(windows)]
    let work = if offer.asset.url.ends_with(".msi") {
        let cache = dirs::data_local_dir()
            .ok_or("Missing cache")?
            .join("com.rikka.app/updates");
        fs::create_dir_all(&cache)?;
        let work = tempfile::Builder::new().prefix("msi-").tempdir_in(cache)?;
        fs::write(work.path().join("latest.json"), offer.manifest)?;
        fs::write(work.path().join("latest.json.sig"), offer.signature)?;
        Some(work)
    } else {
        None
    };
    #[cfg(windows)]
    let mut payload = match &work {
        Some(dir) => tempfile::NamedTempFile::new_in(dir.path())?,
        None => tempfile::NamedTempFile::new()?,
    };
    #[cfg(not(windows))]
    let mut payload = tempfile::NamedTempFile::new()?;
    installer::copy_verified(
        &offer.asset,
        download_url(&offer.asset.url, 1800)?,
        payload.as_file_mut(),
        |n| counter.store(n, Ordering::Relaxed),
    )?;
    #[cfg(windows)]
    if let Some(work) = work {
        payload.persist(work.path().join("Rikka.msi"))?;
        return Ok(Ready::Msi(work));
    }
    let dir = super::assets().ok_or("Missing updater assets")?;
    let config = fs::read(dir.join(nsh_updater::CONFIG_ASSET))?;
    let app = Installation::current("com.rikka.app", &config)
        .filter(Installation::can_install)
        .ok_or("Not a writable installation")?;
    Ok(Ready::Package(app.stage(payload.path())?))
}

fn allowed(s: &rikka_session::Snapshot) -> bool {
    use rikka_session::FilePhase::*;
    s.ready
        && !s.beta_updates
        && !s
            .transfers
            .values()
            .any(|f| matches!(f.phase, Preparing | Sending | Receiving | Verifying))
}

fn safe() -> bool {
    crate::CLIENT.get().is_some_and(|c| allowed(&c.snapshot()))
}

// A newer stable release follows the normal update path, including its notes.
pub(super) async fn try_return(t: &'static Strings) -> Result<bool> {
    let Some(offer) = blocking(find).await?? else {
        return Ok(false);
    };
    let version = offer.asset.version.clone();
    let (label, message, confirm, blocked) = t.return_stable;
    desktop::main_window().show();
    if !safe() {
        progress::prompt(label.into(), blocked.into(), t, false).await;
        return Ok(true);
    }
    if !confirm_dialog(
        format!("{label} · {} → {version}", env!("CARGO_PKG_VERSION")),
        message.into(),
        confirm,
        Some(t.dev_cancel),
        Kind::Primary,
    )
    .await
    {
        return Ok(true);
    }
    if !safe() {
        progress::prompt(label.into(), blocked.into(), t, false).await;
        return Ok(true);
    }
    recovery::mark(&version, false)?;
    let total = offer.asset.size;
    let counter = Arc::new(AtomicU64::new(0));
    let progress = counter.clone();
    let job = blocking(move || prepare(offer, progress));
    while !job.is_finished() {
        progress::download(t, counter.load(Ordering::Relaxed), total);
        timer(Duration::from_millis(200)).await;
    }
    let ready = job.await??;
    progress::stage(t.update_verify);
    blocking(rikka_session::backup_before_stable_return).await??;
    if !safe() {
        recovery::dismiss();
        progress::prompt(label.into(), blocked.into(), t, false).await;
        return Ok(true);
    }
    recovery::mark(&version, true)?;
    progress::stage(t.update_install);
    match ready {
        Ready::Package(staged) => {
            blocking(move || staged.finish()).await??;
            blocking(crate::stop_network).await?;
            desktop::restart();
        }
        #[cfg(windows)]
        Ready::Msi(work) => {
            let (mut child, work) = blocking(move || -> Result<_> {
                Ok((
                    super::msi::launch_worker(work.path(), "return-stable")?,
                    work,
                ))
            })
            .await??;
            if !safe() {
                blocking(move || -> Result<()> {
                    child.kill()?;
                    child.wait()?;
                    Ok(())
                })
                .await??;
                recovery::dismiss();
                progress::prompt(label.into(), blocked.into(), t, false).await;
                return Ok(true);
            }
            let _ = work.keep();
            blocking(crate::service::stop_for_update).await?;
            blocking(crate::stop_network).await?;
            desktop::quit();
        }
    }
    Ok(true)
}

#[test]
fn return_requires_manual_stable_selection_and_idle_session() {
    assert!(eligible(false, false, "1.3.0-beta.2"));
    assert!(!eligible(false, false, "1.2.10-beta.2"));
    assert!(!eligible(true, false, "1.3.0-beta.2"));
    assert!(!eligible(false, true, "1.3.0-beta.2"));
    assert!(!eligible(false, false, "1.3.0"));
    let mut s = rikka_session::Snapshot::default();
    assert!(!allowed(&s));
    s.ready = true;
    assert!(allowed(&s));
    use rikka_session::FilePhase::*;
    for phase in [Preparing, Sending, Receiving, Verifying, Done] {
        s.transfers.insert(
            "peer".into(),
            rikka_session::Transfer {
                phase,
                ..Default::default()
            },
        );
        assert_eq!(allowed(&s), phase == Done);
    }
    s.beta_updates = true;
    assert!(!allowed(&s));
}
